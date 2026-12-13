//! What the app is: its screens, what the ring and click do on each, and
//! what to send to the computer (DESIGN.md, "Modes and screens"). No
//! display, ring, clock or USB of its own: the time comes in with every
//! call and what to send goes out as cues, so tests drive it whole.

use crate::hid::Job;
use crate::keys::{self, Step};
use crate::macros::{Loaded, Profile};
use crate::report;
use crate::settings::{Mode, Settings};
use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Choosing a mode; `at` is the one in the middle.
    Pick {
        at: usize,
    },
    /// The profile's macros; `at` is the one a click sends.
    Keys {
        at: usize,
    },
    /// Keys' menu: the profiles (with more than one), Reload, Change mode.
    Menu {
        at: usize,
    },
    Volume,
    Dial,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Profile(usize),
    Reload,
    ChangeMode,
}

/// Where the gadget is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Usb {
    Starting,
    Up,
    /// It could not be set up; the app stays on this until the long hold.
    Failed(String),
}

/// What just happened, shown for FLASH_MS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Flash {
    Sent(String),
    Louder,
    Quieter,
    Mute,
}

/// What the app asks its front end to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Cue {
    Sound(Sound),
    Hid(Job),
    /// Take the drive back from the computer and read it.
    Reload,
}

pub const FLASH_MS: u64 = 700;
pub const MESSAGE_MS: u64 = 5_000;
/// Keys' menu goes back to Keys after this long untouched.
pub const MENU_CLOSE_MS: u64 = 15_000;
/// Each detent is the wheel turning 6.0°: 60 to a turn, as the ring.
pub const DIAL_TENTHS: i32 = 60;

pub struct App {
    pub screen: Screen,
    pub mode: Mode,
    pub profiles: Vec<Profile>,
    pub profile: usize,
    pub usb: Usb,
    /// A computer is using the gadget.
    pub connected: bool,
    /// When the click, still down, became a hold.
    pub held_ms: Option<u64>,
    pub quit: bool,
    pub out: Vec<Cue>,
    /// Settings to keep, for the front end to take.
    pub save: Option<Settings>,
    pub flash: Option<(Flash, u64)>,
    pub message: Option<(String, u64)>,
    /// The wheel's angle as drawn, in tenths of a degree.
    pub dial_tenths: i32,
    /// The wheel's button is down at the computer.
    pub button_down: bool,
    /// The screen goes off after this long untouched; None: never.
    pub off_after_ms: Option<u64>,
    /// Profile name from the settings, until the macros arrive.
    wanted_profile: Option<String>,
    gear: ListGear,
    touched_ms: u64,
    /// The click went down on a dark screen: it only wakes it.
    waking: bool,
    pressed_on: Option<std::mem::Discriminant<Screen>>,
}

impl App {
    pub fn new(settings: Settings, off_after_ms: Option<u64>, now_ms: u64) -> App {
        App {
            screen: Screen::Pick { at: settings.mode.index() },
            mode: settings.mode,
            profiles: Vec::new(),
            profile: 0,
            usb: Usb::Starting,
            connected: false,
            held_ms: None,
            quit: false,
            out: Vec::new(),
            save: None,
            flash: None,
            message: None,
            dial_tenths: 0,
            button_down: false,
            off_after_ms,
            wanted_profile: settings.profile,
            gear: ListGear::default(),
            touched_ms: now_ms,
            waking: false,
            pressed_on: None,
        }
    }

    pub fn awake(&self, now_ms: u64) -> bool {
        self.off_after_ms.is_none_or(|off| now_ms.saturating_sub(self.touched_ms) < off)
    }

    /// Reports can go: the gadget is up and a computer is using it.
    pub fn can_send(&self) -> bool {
        self.usb == Usb::Up && self.connected
    }

    pub fn menu(&self) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if self.profiles.len() > 1 {
            items.extend((0..self.profiles.len()).map(MenuItem::Profile));
        }
        items.extend([MenuItem::Reload, MenuItem::ChangeMode]);
        items
    }

    pub fn menu_label(&self, item: &MenuItem) -> String {
        match item {
            MenuItem::Profile(i) if *i == self.profile => format!("• {}", self.profiles[*i].name),
            MenuItem::Profile(i) => self.profiles[*i].name.clone(),
            MenuItem::Reload => "Reload from drive".into(),
            MenuItem::ChangeMode => "Change mode".into(),
        }
    }

    pub fn current(&self) -> Option<&Profile> {
        self.profiles.get(self.profile)
    }

    /// New macros: the profile chosen keeps its place by name, or the
    /// first is used.
    pub fn set_macros(&mut self, loaded: Loaded) {
        let name = self.wanted_profile.take().or_else(|| self.current().map(|p| p.name.clone()));
        self.profiles = loaded.profiles;
        self.profile = name.and_then(|n| self.profiles.iter().position(|p| p.name == n)).unwrap_or(0);
        let n = self.current().map_or(0, |p| p.macros.len());
        match self.screen {
            Screen::Keys { at } if at >= n => self.screen = Screen::Keys { at: 0 },
            Screen::Menu { .. } => self.screen = Screen::Keys { at: 0 },
            _ => {}
        }
    }

    pub fn say(&mut self, text: impl Into<String>, now_ms: u64) {
        self.message = Some((text.into(), now_ms));
    }

    pub fn set_usb(&mut self, usb: Usb) {
        self.usb = usb;
    }

    pub fn set_connected(&mut self, connected: bool) {
        self.connected = connected;
        if !connected {
            // The computer forgets what was down when it goes.
            self.button_down = false;
        }
    }

    fn settings(&self) -> Settings {
        Settings { mode: self.mode, profile: self.current().map(|p| p.name.clone()) }
    }

    fn send(&mut self, job: Job) {
        if self.can_send() {
            self.out.push(Cue::Hid(job));
        }
    }

    fn dial(&mut self, tenths: i32) {
        self.send(Job::Report(report::dial(self.button_down, tenths)));
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        let awake = self.awake(now_ms);
        self.touched_ms = now_ms;
        if let Usb::Failed(_) = self.usb {
            // Only the long hold, to leave.
            match ev {
                Event::Hold => self.held_ms = Some(now_ms),
                Event::Up => self.held_ms = None,
                Event::LongHold => self.leave(),
                _ => {}
            }
            return;
        }
        match ev {
            Event::Turn(n) => {
                if awake {
                    self.turn(n, now_ms)
                }
            }
            Event::Down => {
                self.waking = !awake;
                self.pressed_on = Some(std::mem::discriminant(&self.screen));
                self.gear.clear();
                if self.screen == Screen::Dial && !self.waking && self.can_send() {
                    self.button_down = true;
                    self.dial(0);
                }
            }
            Event::Up => {
                if self.button_down {
                    self.button_down = false;
                    self.dial(0);
                }
                if self.held_ms.take().is_some() && !self.waking {
                    self.hold_released();
                }
            }
            Event::Click => {
                let same_screen = self.pressed_on == Some(std::mem::discriminant(&self.screen));
                if !self.waking && same_screen {
                    self.click(now_ms)
                }
            }
            Event::Hold => self.held_ms = Some(now_ms),
            Event::LongHold => self.leave(),
        }
    }

    /// Releases everything at the computer, and quits.
    fn leave(&mut self) {
        self.button_down = false;
        self.held_ms = None;
        self.out.push(Cue::Hid(Job::Release));
        self.quit = true;
    }

    fn sound(&mut self, s: Sound) {
        self.out.push(Cue::Sound(s));
    }

    fn turn(&mut self, n: i32, now_ms: u64) {
        match self.screen {
            Screen::Pick { at } => {
                let steps = self.gear.feed(n);
                if steps == 0 {
                    return;
                }
                let to = (at as i64 + steps as i64).clamp(0, Mode::ALL.len() as i64 - 1) as usize;
                self.sound(if to == at { Sound::End } else { Sound::Tick });
                self.screen = Screen::Pick { at: to };
            }
            Screen::Keys { at } => {
                let len = self.current().map_or(0, |p| p.macros.len());
                let steps = self.gear.feed(n);
                if steps != 0 && len > 1 {
                    self.screen = Screen::Keys { at: (at as i64 + steps as i64).rem_euclid(len as i64) as usize };
                    self.sound(Sound::Tick);
                }
            }
            Screen::Menu { at } => {
                let len = self.menu().len();
                let steps = self.gear.feed(n);
                if steps != 0 {
                    self.screen = Screen::Menu { at: (at as i64 + steps as i64).rem_euclid(len as i64) as usize };
                    self.sound(Sound::Tick);
                }
            }
            Screen::Volume => {
                if !self.can_send() {
                    return;
                }
                let step = if n > 0 { keys::VOLUME_UP } else { keys::VOLUME_DOWN };
                self.send(Job::Steps(vec![step; n.unsigned_abs() as usize]));
                self.flash = Some((if n > 0 { Flash::Louder } else { Flash::Quieter }, now_ms));
                self.sound(Sound::Tick);
            }
            Screen::Dial => {
                self.dial_tenths = (self.dial_tenths + n * DIAL_TENTHS).rem_euclid(3600);
                if self.can_send() {
                    self.dial(n * DIAL_TENTHS);
                }
            }
        }
    }

    fn click(&mut self, now_ms: u64) {
        match self.screen {
            Screen::Pick { at } => {
                self.mode = Mode::ALL[at];
                self.screen = match self.mode {
                    Mode::Keys => Screen::Keys { at: 0 },
                    Mode::Volume => Screen::Volume,
                    Mode::Dial => Screen::Dial,
                };
                self.save = Some(self.settings());
            }
            Screen::Keys { at } => {
                if !self.can_send() {
                    return;
                }
                let Some(m) = self.current().and_then(|p| p.macros.get(at)).cloned() else { return };
                self.send(Job::Steps(m.steps));
                self.flash = Some((Flash::Sent(m.name), now_ms));
            }
            Screen::Menu { at } => match self.menu().get(at) {
                Some(MenuItem::Profile(i)) => {
                    self.profile = *i;
                    self.screen = Screen::Keys { at: 0 };
                    self.save = Some(self.settings());
                }
                Some(MenuItem::Reload) => {
                    self.out.push(Cue::Reload);
                    self.say("Reading the drive", now_ms);
                    self.screen = Screen::Keys { at: 0 };
                }
                Some(MenuItem::ChangeMode) | None => self.screen = Screen::Pick { at: self.mode.index() },
            },
            Screen::Volume => {
                if self.can_send() {
                    self.send(Job::Steps(vec![keys::MUTE]));
                    self.flash = Some((Flash::Mute, now_ms));
                }
            }
            // The button went to the computer as it went down and up.
            Screen::Dial => {}
        }
    }

    fn hold_released(&mut self) {
        match self.screen {
            Screen::Keys { .. } => {
                let at = self.menu().iter().position(|i| *i == MenuItem::Profile(self.profile)).unwrap_or(0);
                self.screen = Screen::Menu { at };
            }
            Screen::Menu { .. } => self.screen = Screen::Keys { at: 0 },
            Screen::Volume => self.screen = Screen::Pick { at: self.mode.index() },
            // Windows needs the hold on the wheel; Dial is left by the
            // long hold.
            Screen::Pick { .. } | Screen::Dial => {}
        }
    }

    /// Time going by: the menu closing itself, flashes and messages ending.
    pub fn tick(&mut self, now_ms: u64) {
        if matches!(self.screen, Screen::Menu { .. }) && now_ms.saturating_sub(self.touched_ms) >= MENU_CLOSE_MS {
            self.screen = Screen::Keys { at: 0 };
        }
        if self.flash.as_ref().is_some_and(|(_, t)| now_ms.saturating_sub(*t) >= FLASH_MS) {
            self.flash = None;
        }
        if self.message.as_ref().is_some_and(|(_, t)| now_ms.saturating_sub(*t) >= MESSAGE_MS) {
            self.message = None;
        }
    }

    /// What one press sends, for a test or the screen: the macro in the
    /// middle of Keys.
    pub fn macro_at(&self, at: usize) -> Option<&[Step]> {
        self.current().and_then(|p| p.macros.get(at)).map(|m| m.steps.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::{parse, EXAMPLE};

    fn app() -> App {
        let mut a = App::new(Settings::default(), Some(60_000), 0);
        a.set_macros(parse(EXAMPLE.as_bytes()).unwrap());
        a.set_usb(Usb::Up);
        a.set_connected(true);
        a
    }

    fn click(a: &mut App, t: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, t);
        }
    }

    /// A hold let go before the long hold.
    fn hold(a: &mut App, t: u64) {
        a.handle(Event::Down, t);
        a.handle(Event::Hold, t + 700);
        a.handle(Event::Up, t + 900);
    }

    fn jobs(a: &mut App) -> Vec<Job> {
        a.out
            .drain(..)
            .filter_map(|c| match c {
                Cue::Hid(j) => Some(j),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn opens_on_pick_at_the_mode_used_last_and_sends_nothing() {
        let a = App::new(Settings { mode: Mode::Dial, profile: None }, None, 0);
        assert_eq!(a.screen, Screen::Pick { at: 2 });
        assert!(a.out.is_empty());
    }

    #[test]
    fn pick_turns_two_detents_a_step_and_stops_at_the_ends() {
        let mut a = app();
        a.handle(Event::Turn(1), 0);
        assert_eq!(a.screen, Screen::Pick { at: 0 });
        a.handle(Event::Turn(1), 0);
        assert_eq!(a.screen, Screen::Pick { at: 1 });
        a.handle(Event::Turn(6), 0);
        assert_eq!(a.screen, Screen::Pick { at: 2 });
        assert_eq!(a.out.last(), Some(&Cue::Sound(Sound::Tick)));
        a.handle(Event::Turn(2), 0);
        assert_eq!(a.out.last(), Some(&Cue::Sound(Sound::End)));
        click(&mut a, 0);
        assert_eq!((a.screen, a.mode), (Screen::Dial, Mode::Dial));
        assert_eq!(a.save, Some(Settings { mode: Mode::Dial, profile: Some("Default".into()) }));
    }

    #[test]
    fn keys_turns_without_sending_and_a_click_sends_the_middle_one() {
        let mut a = app();
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Keys { at: 0 });
        a.out.clear();
        a.handle(Event::Turn(-2), 0);
        assert_eq!(a.screen, Screen::Keys { at: 4 }, "wraps");
        assert!(jobs(&mut a).is_empty());
        click(&mut a, 10);
        let sent = jobs(&mut a);
        assert_eq!(sent, [Job::Steps(a.macro_at(4).unwrap().to_vec())]);
        assert_eq!(a.flash, Some((Flash::Sent("Sign-off".into()), 10)));
        a.tick(10 + FLASH_MS);
        assert_eq!(a.flash, None);
    }

    #[test]
    fn keys_menu_picks_a_profile_and_remembers_it() {
        let mut a = app();
        click(&mut a, 0);
        hold(&mut a, 100);
        assert_eq!(a.screen, Screen::Menu { at: 0 });
        assert_eq!(a.menu(), [MenuItem::Profile(0), MenuItem::Profile(1), MenuItem::Reload, MenuItem::ChangeMode]);
        assert_eq!(a.menu_label(&MenuItem::Profile(0)), "• Default");
        a.handle(Event::Turn(2), 2_000);
        click(&mut a, 2_000);
        assert_eq!((a.screen, a.profile), (Screen::Keys { at: 0 }, 1));
        assert_eq!(a.save.as_ref().unwrap().profile.as_deref(), Some("Teams"));
        // Started again with those settings, the macros arriving later.
        let mut b = App::new(a.save.clone().unwrap(), None, 0);
        b.set_macros(parse(EXAMPLE.as_bytes()).unwrap());
        assert_eq!(b.current().unwrap().name, "Teams");
    }

    #[test]
    fn a_profile_no_longer_there_means_the_first() {
        let mut a = App::new(Settings { mode: Mode::Keys, profile: Some("Gone".into()) }, None, 0);
        a.set_macros(parse(EXAMPLE.as_bytes()).unwrap());
        assert_eq!(a.profile, 0);
    }

    #[test]
    fn the_menu_reloads_changes_mode_and_closes_itself() {
        let mut a = app();
        click(&mut a, 0);
        hold(&mut a, 0);
        a.handle(Event::Turn(4), 1_000);
        click(&mut a, 1_000);
        assert!(a.out.contains(&Cue::Reload));
        assert_eq!(a.screen, Screen::Keys { at: 0 });
        hold(&mut a, 2_000);
        a.handle(Event::Turn(6), 3_000);
        click(&mut a, 3_000);
        assert_eq!(a.screen, Screen::Pick { at: 0 });
        click(&mut a, 4_000);
        hold(&mut a, 4_000);
        hold(&mut a, 5_000);
        assert_eq!(a.screen, Screen::Keys { at: 0 }, "a hold goes back");
        hold(&mut a, 6_000);
        a.tick(6_900 + MENU_CLOSE_MS);
        assert_eq!(a.screen, Screen::Keys { at: 0 });
    }

    #[test]
    fn with_one_profile_the_menu_has_only_reload_and_change_mode() {
        let mut a = app();
        a.set_macros(parse(br#"{"macros": [{"name": "A", "keys": "a"}]}"#).unwrap());
        assert_eq!(a.menu(), [MenuItem::Reload, MenuItem::ChangeMode]);
    }

    #[test]
    fn volume_steps_per_detent_and_a_click_mutes() {
        let mut a = app();
        a.handle(Event::Turn(2), 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Volume);
        a.out.clear();
        a.handle(Event::Turn(3), 100);
        a.handle(Event::Turn(-1), 200);
        click(&mut a, 300);
        assert_eq!(
            jobs(&mut a),
            [Job::Steps(vec![keys::VOLUME_UP; 3]), Job::Steps(vec![keys::VOLUME_DOWN]), Job::Steps(vec![keys::MUTE])]
        );
        assert_eq!(a.flash, Some((Flash::Mute, 300)));
        hold(&mut a, 400);
        assert_eq!(a.screen, Screen::Pick { at: 1 });
    }

    #[test]
    fn dial_passes_the_button_through_and_turns_six_degrees_a_detent() {
        let mut a = app();
        a.handle(Event::Turn(4), 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Dial);
        a.out.clear();
        a.handle(Event::Turn(2), 100);
        a.handle(Event::Down, 200);
        a.handle(Event::Turn(-1), 300);
        a.handle(Event::Hold, 900);
        a.handle(Event::Up, 1_500);
        assert_eq!(
            jobs(&mut a),
            [
                Job::Report(report::dial(false, 120)),
                Job::Report(report::dial(true, 0)),
                Job::Report(report::dial(true, -60)),
                Job::Report(report::dial(false, 0)),
            ]
        );
        assert_eq!(a.screen, Screen::Dial, "no hold-for-pick");
        assert_eq!(a.dial_tenths, 60);
    }

    #[test]
    fn the_long_hold_leaves_every_screen_and_releases_everything() {
        let screens: [&dyn Fn(&mut App); 5] = [
            &|_| {},
            &|a| click(a, 0),
            &|a| {
                click(a, 0);
                hold(a, 0);
            },
            &|a| {
                a.handle(Event::Turn(2), 0);
                click(a, 0);
            },
            &|a| {
                a.handle(Event::Turn(4), 0);
                click(a, 0);
            },
        ];
        for (i, to) in screens.iter().enumerate() {
            let mut a = app();
            to(&mut a);
            a.out.clear();
            a.handle(Event::Down, 2_000);
            a.handle(Event::Hold, 2_700);
            assert!(a.held_ms.is_some(), "screen {i}: the exit arc shows");
            a.handle(Event::LongHold, 5_000);
            assert!(a.quit, "screen {i}");
            assert_eq!(jobs(&mut a).last(), Some(&Job::Release), "screen {i}");
            assert!(!a.button_down);
        }
        let mut failed = app();
        failed.set_usb(Usb::Failed("x".into()));
        failed.handle(Event::Down, 0);
        failed.handle(Event::Hold, 700);
        failed.handle(Event::LongHold, 3_000);
        assert!(failed.quit);
    }

    #[test]
    fn not_connected_nothing_is_queued() {
        let mut a = app();
        a.set_connected(false);
        click(&mut a, 0);
        click(&mut a, 0);
        assert!(jobs(&mut a).is_empty());
        a.set_usb(Usb::Starting);
        a.set_connected(true);
        click(&mut a, 0);
        assert!(jobs(&mut a).is_empty(), "not while the gadget is still being set up");
    }

    #[test]
    fn a_waking_input_only_wakes() {
        let mut a = app();
        a.handle(Event::Turn(4), 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Dial);
        a.out.clear();
        assert!(!a.awake(61_000));
        a.handle(Event::Turn(3), 61_000);
        assert!(jobs(&mut a).is_empty());
        assert!(a.awake(61_000));
        let mut b = app();
        b.handle(Event::Turn(4), 0);
        click(&mut b, 0);
        b.out.clear();
        click(&mut b, 70_000);
        assert!(jobs(&mut b).is_empty(), "neither down nor up sent");
        click(&mut b, 70_500);
        assert_eq!(jobs(&mut b).len(), 2);
    }

    #[test]
    fn new_macros_keep_the_profile_by_name() {
        let mut a = app();
        a.profile = 1;
        a.set_macros(
            parse(
                br#"{"profiles": [{"name": "New", "macros": [{"name": "A", "keys": "a"}]},
                {"name": "Teams", "macros": [{"name": "B", "keys": "b"}]}]}"#,
            )
            .unwrap(),
        );
        assert_eq!(a.current().unwrap().name, "Teams");
    }
}

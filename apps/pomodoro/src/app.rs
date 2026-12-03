//! What the app is: its screens, what the ring and click do on each, the
//! rounds, and what to play. No display, ring or clock of its own: the
//! time comes in with every call, so tests drive it through whole phases.

use crate::timer::{Countdown, Phase, Preset, MINUTE_MS};
use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Choosing a preset; `at` is the one in the middle.
    Pick { at: usize },
    /// A phase counting down, or paused.
    Running,
    /// The menu over a phase, which runs on behind it unless paused.
    Menu { at: usize },
    /// A phase is over; the next waits for a click.
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Resume,
    Skip,
    Restart,
    ChangePreset,
}

impl MenuItem {
    pub fn label(self, phase: Phase) -> &'static str {
        match (self, phase) {
            (MenuItem::Resume, _) => "Resume",
            (MenuItem::Skip, Phase::Focus) => "Skip to break",
            (MenuItem::Skip, Phase::Break) => "Skip break",
            (MenuItem::Restart, _) => "Restart",
            (MenuItem::ChangePreset, _) => "Change preset",
        }
    }
}

/// How bright the screen should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Off,
    /// Low, but readable at a glance.
    Dim,
    /// The level the launcher left.
    Normal,
}

/// A running timer dims after this long untouched; so does Over, after
/// its last chime.
pub const DIM_AFTER_MS: u64 = 15_000;
/// Pick, or a paused timer, goes dark after this long untouched.
pub const OFF_AFTER_MS: u64 = 60_000;
/// The menu goes back to the timer after this long untouched.
pub const MENU_CLOSE_MS: u64 = 15_000;
/// Over chimes this often, CHIMES times in all.
pub const CHIME_EVERY_MS: u64 = 60_000;
pub const CHIMES: u64 = 5;

/// What the app asks its front end to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Sound(Sound),
    /// A phase is over.
    Chime,
}

pub struct App {
    pub screen: Screen,
    /// The preset in use, or last used.
    pub preset: Preset,
    /// The phase running, or (on Over) the one that comes next.
    pub phase: Phase,
    /// The phase's time, while one runs or is paused.
    pub countdown: Option<Countdown>,
    /// Focus blocks that ran to zero since the app started.
    pub rounds_done: u32,
    /// When the click, still down, became a hold.
    pub held_ms: Option<u64>,
    pub quit: bool,
    /// Sounds and chimes to play, for the front end to take.
    pub out: Vec<Cue>,
    /// A preset to keep in settings.json, for the front end to take.
    pub save: Option<Preset>,
    /// How long a minute is (shorter in the simulator's `--fast`).
    pub minute_ms: u64,
    gear: ListGear,
    /// The last input of any kind.
    touched_ms: u64,
    /// The click went down on a dim or dark screen: it wakes the screen,
    /// and its click does nothing (its holds do as usual).
    waking: bool,
    /// The screen the click went down on: its click acts only there.
    pressed_on: Option<std::mem::Discriminant<Screen>>,
    /// When the phase ended, on Over.
    over_ms: Option<u64>,
    /// How many chimes Over has asked for.
    chimed: u64,
}

impl App {
    pub const MENU: [MenuItem; 4] = [MenuItem::Resume, MenuItem::Skip, MenuItem::Restart, MenuItem::ChangePreset];

    pub fn new(preset: Preset, now_ms: u64) -> App {
        App {
            screen: Screen::Pick { at: preset.index() },
            preset,
            phase: Phase::Focus,
            countdown: None,
            rounds_done: 0,
            held_ms: None,
            quit: false,
            out: Vec::new(),
            save: None,
            minute_ms: MINUTE_MS,
            gear: ListGear::default(),
            touched_ms: now_ms,
            waking: false,
            pressed_on: None,
            over_ms: None,
            chimed: 0,
        }
    }

    /// The round shown: the one running, counting from 1.
    pub fn round(&self) -> u32 {
        self.rounds_done + 1
    }

    /// How bright the screen should be at `now_ms`.
    pub fn light(&self, now_ms: u64) -> Light {
        let touched_within = |ms: u64| now_ms.saturating_sub(self.touched_ms) < ms;
        let ticking = self.countdown.is_some_and(|c| !c.is_paused());
        match self.screen {
            Screen::Over => {
                let bright_until = self.over_ms.unwrap_or(0) + (CHIMES - 1) * CHIME_EVERY_MS + DIM_AFTER_MS;
                if now_ms < bright_until || touched_within(DIM_AFTER_MS) {
                    Light::Normal
                } else {
                    Light::Dim
                }
            }
            Screen::Running | Screen::Menu { .. } if ticking => {
                if touched_within(DIM_AFTER_MS) {
                    Light::Normal
                } else {
                    Light::Dim
                }
            }
            _ if touched_within(OFF_AFTER_MS) => Light::Normal,
            _ => Light::Off,
        }
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        let awake = self.light(now_ms) == Light::Normal;
        self.touched_ms = now_ms;
        // Seen: the chime has done its job.
        if self.screen == Screen::Over {
            self.chimed = CHIMES;
        }
        match ev {
            Event::Turn(n) => {
                if awake {
                    self.turn(n)
                }
            }
            Event::Click => {
                let same_screen = self.pressed_on == Some(std::mem::discriminant(&self.screen));
                if !self.waking && same_screen {
                    self.click(now_ms)
                }
            }
            Event::Hold => self.held_ms = Some(now_ms),
            Event::Up => {
                if self.held_ms.take().is_some() {
                    self.hold_released();
                }
            }
            Event::LongHold => self.quit = true,
            Event::Down => {
                self.waking = !awake;
                self.pressed_on = Some(std::mem::discriminant(&self.screen));
                self.gear.clear();
            }
        }
    }

    /// Time going by: a phase reaching zero, the menu closing itself, and
    /// Over's chimes.
    pub fn tick(&mut self, now_ms: u64) {
        if matches!(self.screen, Screen::Menu { .. }) && now_ms.saturating_sub(self.touched_ms) >= MENU_CLOSE_MS {
            self.screen = Screen::Running;
        }
        let running = matches!(self.screen, Screen::Running | Screen::Menu { .. });
        if running && self.countdown.is_some_and(|c| c.is_done(now_ms)) {
            if self.phase == Phase::Focus {
                self.rounds_done += 1;
            }
            self.phase = self.phase.next();
            self.countdown = None;
            self.screen = Screen::Over;
            self.over_ms = Some(now_ms);
            self.chimed = 0;
        }
        if let (Screen::Over, Some(over)) = (self.screen, self.over_ms) {
            let due = (now_ms.saturating_sub(over) / CHIME_EVERY_MS + 1).min(CHIMES);
            if due > self.chimed {
                self.chimed = due;
                self.out.push(Cue::Chime);
            }
        }
    }

    fn turn(&mut self, detents: i32) {
        let (at, n) = match self.screen {
            Screen::Pick { at } => (at, Preset::ALL.len()),
            Screen::Menu { at } => (at, App::MENU.len()),
            Screen::Running | Screen::Over => return,
        };
        let steps = self.gear.feed(detents);
        if steps == 0 {
            return;
        }
        let to = (at as i64 + steps as i64).clamp(0, n as i64 - 1) as usize;
        self.out.push(Cue::Sound(if to == at { Sound::End } else { Sound::Tick }));
        self.screen = match self.screen {
            Screen::Pick { .. } => Screen::Pick { at: to },
            _ => Screen::Menu { at: to },
        };
    }

    fn click(&mut self, now_ms: u64) {
        match self.screen {
            Screen::Pick { at } => {
                let preset = Preset::ALL[at];
                if preset != self.preset {
                    self.save = Some(preset);
                }
                self.preset = preset;
                self.start(Phase::Focus, now_ms);
            }
            Screen::Running => {
                if let Some(c) = &mut self.countdown {
                    if c.is_paused() {
                        c.resume(now_ms);
                    } else {
                        c.pause(now_ms);
                    }
                }
            }
            Screen::Menu { at } => self.choose(App::MENU[at], now_ms),
            Screen::Over => self.start(self.phase, now_ms),
        }
    }

    fn hold_released(&mut self) {
        self.screen = match self.screen {
            Screen::Running => {
                self.gear.clear();
                Screen::Menu { at: 0 }
            }
            Screen::Menu { .. } => Screen::Running,
            other => other,
        };
    }

    fn choose(&mut self, item: MenuItem, now_ms: u64) {
        match item {
            MenuItem::Resume => {
                if let Some(c) = &mut self.countdown {
                    c.resume(now_ms);
                }
                self.screen = Screen::Running;
            }
            MenuItem::Skip => self.start(self.phase.next(), now_ms),
            MenuItem::Restart => self.start(self.phase, now_ms),
            MenuItem::ChangePreset => {
                self.countdown = None;
                self.phase = Phase::Focus;
                self.screen = Screen::Pick { at: self.preset.index() };
            }
        }
    }

    /// `phase` from its full length, running.
    fn start(&mut self, phase: Phase, now_ms: u64) {
        self.phase = phase;
        self.countdown = Some(Countdown::start(self.preset.minutes(phase) * self.minute_ms, now_ms));
        self.screen = Screen::Running;
        self.over_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::MINUTE_MS;

    fn click(a: &mut App, t: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, t);
        }
    }

    /// Down, a hold, and let go before the long hold.
    fn hold(a: &mut App, t: u64) {
        a.handle(Event::Down, t);
        a.handle(Event::Hold, t + 700);
        a.handle(Event::Up, t + 1_000);
    }

    fn long_hold(a: &mut App, t: u64) {
        a.handle(Event::Down, t);
        a.handle(Event::Hold, t + 700);
        a.handle(Event::LongHold, t + 3_000);
    }

    fn running(t: u64) -> App {
        let mut a = App::new(Preset::Short, t);
        click(&mut a, t);
        a
    }

    /// Opens the menu and turns to `item`.
    fn choose(a: &mut App, item: MenuItem, t: u64) {
        hold(a, t);
        let at = App::MENU.iter().position(|&m| m == item).unwrap() as i32;
        a.handle(Event::Turn(2 * at), t + 1_100);
        assert_eq!(a.screen, Screen::Menu { at: at as usize });
        click(a, t + 1_200);
    }

    #[test]
    fn picks_a_preset_and_runs_focus_then_waits_for_the_break() {
        let mut a = App::new(Preset::Short, 0);
        a.handle(Event::Turn(2), 0);
        assert_eq!(a.screen, Screen::Pick { at: 1 });
        click(&mut a, 0);
        assert_eq!(
            (a.screen, a.preset, a.phase, a.save),
            (Screen::Running, Preset::Long, Phase::Focus, Some(Preset::Long))
        );
        a.tick(50 * MINUTE_MS);
        assert_eq!((a.screen, a.phase, a.rounds_done), (Screen::Over, Phase::Break, 1));
        assert!(a.out.contains(&Cue::Chime));
        // At 51 min, still inside the bright window, so the click acts.
        a.tick(51 * MINUTE_MS);
        assert_eq!(a.screen, Screen::Over, "a break never starts by itself");
        click(&mut a, 51 * MINUTE_MS);
        assert_eq!((a.screen, a.phase), (Screen::Running, Phase::Break));
    }

    #[test]
    fn picking_the_preset_already_kept_saves_nothing() {
        let mut a = App::new(Preset::Long, 0);
        click(&mut a, 0);
        assert_eq!((a.preset, a.save), (Preset::Long, None));
    }

    #[test]
    fn turning_on_pick_ticks_and_stops_at_the_ends() {
        let mut a = App::new(Preset::Short, 0);
        a.handle(Event::Turn(-2), 0);
        assert_eq!((a.screen, a.out.as_slice()), (Screen::Pick { at: 0 }, &[Cue::Sound(Sound::End)][..]));
        a.out.clear();
        a.handle(Event::Turn(2), 0);
        assert_eq!((a.screen, a.out.as_slice()), (Screen::Pick { at: 1 }, &[Cue::Sound(Sound::Tick)][..]));
    }

    #[test]
    fn turning_does_nothing_while_running() {
        let mut a = running(0);
        a.out.clear();
        a.handle(Event::Turn(10), 1_000);
        assert_eq!(a.screen, Screen::Running);
        assert_eq!(a.countdown.unwrap().left_ms(1_000), 25 * MINUTE_MS - 1_000);
        assert!(a.out.is_empty());
    }

    #[test]
    fn click_pauses_and_resumes() {
        let mut a = running(0);
        // The screen has dimmed by 1 min: a turn wakes it first.
        a.handle(Event::Turn(1), MINUTE_MS);
        click(&mut a, MINUTE_MS);
        assert!(a.countdown.unwrap().is_paused());
        a.tick(30 * MINUTE_MS);
        assert_eq!(a.screen, Screen::Running);
        // A turn first, in case the screen went off while paused.
        a.handle(Event::Turn(1), 30 * MINUTE_MS);
        click(&mut a, 30 * MINUTE_MS);
        a.tick(53 * MINUTE_MS);
        assert_eq!(a.screen, Screen::Running);
        a.tick(54 * MINUTE_MS);
        assert_eq!(a.screen, Screen::Over);
    }

    #[test]
    fn hold_released_opens_the_menu_and_long_hold_quits() {
        let mut a = running(0);
        hold(&mut a, 1_000);
        assert_eq!((a.screen, a.quit), (Screen::Menu { at: 0 }, false));
        hold(&mut a, 3_000);
        assert_eq!(a.screen, Screen::Running, "a hold in the menu goes back");
        long_hold(&mut a, 5_000);
        assert!(a.quit);

        let mut pick = App::new(Preset::Short, 0);
        hold(&mut pick, 0);
        assert_eq!(pick.screen, Screen::Pick { at: 0 }, "a hold on Pick does nothing");
        long_hold(&mut pick, 2_000);
        assert!(pick.quit);

        let mut menu = running(0);
        hold(&mut menu, 1_000);
        long_hold(&mut menu, 2_000);
        assert!(menu.quit);

        let mut over = running(0);
        over.tick(25 * MINUTE_MS);
        hold(&mut over, 25 * MINUTE_MS);
        assert_eq!(over.screen, Screen::Over, "a hold on Over does nothing");
        long_hold(&mut over, 25 * MINUTE_MS + 2_000);
        assert!(over.quit);
    }

    #[test]
    fn skip_does_not_count_a_round() {
        let mut a = running(0);
        choose(&mut a, MenuItem::Skip, MINUTE_MS);
        assert_eq!((a.screen, a.phase, a.rounds_done), (Screen::Running, Phase::Break, 0));
        assert!(!a.countdown.unwrap().is_paused());
        assert_eq!(MenuItem::Skip.label(Phase::Focus), "Skip to break");
        assert_eq!(MenuItem::Skip.label(Phase::Break), "Skip break");
    }

    #[test]
    fn restart_and_change_preset() {
        let mut a = running(0);
        choose(&mut a, MenuItem::Restart, 10 * MINUTE_MS);
        let t = 10 * MINUTE_MS + 1_200;
        assert_eq!((a.screen, a.countdown.unwrap().left_ms(t)), (Screen::Running, 25 * MINUTE_MS));
        choose(&mut a, MenuItem::ChangePreset, 11 * MINUTE_MS);
        assert_eq!((a.screen, a.countdown), (Screen::Pick { at: 0 }, None));
    }

    #[test]
    fn resume_unpauses() {
        let mut a = running(0);
        click(&mut a, 1_000);
        choose(&mut a, MenuItem::Resume, 2_000);
        assert_eq!(a.screen, Screen::Running);
        assert!(!a.countdown.unwrap().is_paused());
    }

    #[test]
    fn phase_end_closes_the_menu() {
        let mut a = running(0);
        let t = 25 * MINUTE_MS - 10_000;
        hold(&mut a, t);
        a.handle(Event::Turn(2), t + 5_000);
        assert_eq!(a.screen, Screen::Menu { at: 1 });
        a.out.clear();
        a.tick(25 * MINUTE_MS);
        assert_eq!(a.screen, Screen::Over);
        assert!(a.out.contains(&Cue::Chime));
    }

    #[test]
    fn rounds_count_on_through_breaks() {
        let mut a = running(0);
        assert_eq!(a.round(), 1);
        a.tick(25 * MINUTE_MS);
        click(&mut a, 25 * MINUTE_MS);
        a.tick(30 * MINUTE_MS);
        click(&mut a, 30 * MINUTE_MS);
        assert_eq!((a.phase, a.round()), (Phase::Focus, 2));
    }

    #[test]
    fn dims_while_running_and_goes_off_when_idle() {
        let mut a = App::new(Preset::Short, 0);
        assert_eq!(a.light(59_000), Light::Normal);
        assert_eq!(a.light(60_000), Light::Off);
        click(&mut a, 60_000); // only wakes
        assert_eq!(a.screen, Screen::Pick { at: 0 });
        click(&mut a, 61_000);
        assert_eq!(a.screen, Screen::Running);
        assert_eq!(a.light(61_000 + 14_999), Light::Normal);
        assert_eq!(a.light(61_000 + 15_000), Light::Dim);
    }

    #[test]
    fn paused_goes_off_after_a_minute() {
        let mut a = running(0);
        click(&mut a, 1_000);
        assert_eq!(a.light(60_999), Light::Normal);
        assert_eq!(a.light(61_000), Light::Off);
    }

    #[test]
    fn first_click_on_a_dim_timer_only_wakes() {
        let mut a = running(0);
        assert_eq!(a.light(15_000), Light::Dim);
        click(&mut a, 15_000);
        assert!(!a.countdown.unwrap().is_paused());
        click(&mut a, 16_000);
        assert!(a.countdown.unwrap().is_paused());
    }

    #[test]
    fn first_turn_on_a_dark_pick_only_wakes() {
        let mut a = App::new(Preset::Short, 0);
        a.handle(Event::Turn(2), 60_000);
        assert_eq!(a.screen, Screen::Pick { at: 0 });
        assert!(a.out.is_empty());
    }

    #[test]
    fn waking_press_still_holds() {
        let mut a = running(0);
        hold(&mut a, 20_000);
        assert_eq!(a.screen, Screen::Menu { at: 0 }, "a hold from a dim screen opens the menu");
        hold(&mut a, 21_100);
        assert_eq!(a.screen, Screen::Running);
        assert_eq!(a.light(50_000), Light::Dim);
        long_hold(&mut a, 50_000);
        assert!(a.quit);
    }

    #[test]
    fn menu_closes_after_15_s_untouched() {
        let mut a = running(0);
        hold(&mut a, 1_000);
        let t = 2_000; // the hold's last event, its Up, was at 2 s
        a.tick(t + 14_999);
        assert_eq!(a.screen, Screen::Menu { at: 0 });
        a.tick(t + 15_000);
        assert_eq!(a.screen, Screen::Running);
    }

    #[test]
    fn chimes_five_times_then_dims() {
        let mut a = running(0);
        let end = 25 * MINUTE_MS;
        let mut chimes = Vec::new();
        let mut t = end;
        while t <= end + 60 * MINUTE_MS {
            a.tick(t);
            for cue in a.out.drain(..) {
                if cue == Cue::Chime {
                    chimes.push(t);
                }
            }
            t += 1_000;
        }
        let want: Vec<u64> = (0..5).map(|k| end + k * MINUTE_MS).collect();
        assert_eq!(chimes, want);
        let last = end + 4 * MINUTE_MS;
        assert_eq!(a.light(last + 14_999), Light::Normal);
        assert_eq!(a.light(last + 15_000), Light::Dim);
        assert_eq!(a.screen, Screen::Over);
    }

    #[test]
    fn chimes_stop_once_the_next_phase_starts() {
        let mut a = running(0);
        a.tick(25 * MINUTE_MS);
        click(&mut a, 25 * MINUTE_MS + 1_000);
        a.out.clear();
        a.tick(26 * MINUTE_MS);
        assert!(!a.out.contains(&Cue::Chime));
    }

    #[test]
    fn touching_phase_over_stops_the_chime() {
        let mut a = running(0);
        let end = 25 * MINUTE_MS;
        a.tick(end);
        a.out.clear();
        a.handle(Event::Turn(1), end + 30_000);
        let mut t = end + 30_000;
        while t <= end + 10 * MINUTE_MS {
            a.tick(t);
            t += 1_000;
        }
        assert!(!a.out.contains(&Cue::Chime));
        assert_eq!(a.screen, Screen::Over);
    }

    #[test]
    fn a_press_across_the_end_of_a_phase_does_not_start_the_next() {
        let mut a = running(0);
        let end = 25 * MINUTE_MS;
        a.handle(Event::Turn(1), end - 1_000); // wake
        a.handle(Event::Down, end - 500);
        a.tick(end);
        assert_eq!(a.screen, Screen::Over);
        a.handle(Event::Up, end + 100);
        a.handle(Event::Click, end + 100);
        assert_eq!(a.screen, Screen::Over, "the click was meant for the timer");
        click(&mut a, end + 2_000);
        assert_eq!(a.screen, Screen::Running);
    }
}

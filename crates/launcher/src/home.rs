//! The launcher's screen as state: what is shown and what the ring and
//! click do, with no drawing and no devices, so that it can be tested.
//!
//! The list holds the installed apps, then Settings and Info. The ring
//! moves through it, a click opens what is in the middle: an app is
//! started (handle returns [`Action::Launch`]; the front end runs it and
//! calls [`Home::returned`] when it ends). The list does not wrap; a turn
//! past an end bumps. Settings holds the launcher's brightness, how soon
//! its screen goes off and the time zone; a hold leaves Settings or Info for the list.
//! With no input for the Settings' time, the screen goes off; the next
//! input only wakes it.

use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

use crate::catalog::Catalog;
use crate::state::{clamp_brightness, ScreenOff, State, BRIGHTNESS_STEP};
use crate::time::Found;
use crate::zones;

/// How long a bump at the end of the list lasts, in milliseconds.
pub const BUMP_MS: u64 = 220;
/// How long a notice (an app that failed) stays up without a click.
pub const NOTICE_MS: u64 = 6_000;

/// An entry of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// An app, by its place in the catalog.
    App(usize),
    Settings,
    Info,
}

/// A row of the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Brightness,
    ScreenOff,
    TimeZone,
    Back,
}

pub const ROWS: [Row; 4] = [Row::Brightness, Row::ScreenOff, Row::TimeZone, Row::Back];

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    List,
    Settings {
        row: usize,
        editing: bool,
    },
    Info,
    /// A message over the list (an app that failed), until a click or
    /// `until_ms`.
    Notice {
        title: String,
        detail: String,
        until_ms: u64,
    },
}

/// What the front end is to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Start the app at this place in the catalog.
    Launch(usize),
}

/// How an app ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Quit by a long hold (exit status 0).
    Quit,
    /// Anything else, and how (an exit status, a signal, failing to start).
    Failed(String),
}

pub struct Home {
    pub catalog: Catalog,
    pub state: State,
    /// The entry in the middle of the list.
    pub focus: usize,
    pub mode: Mode,
    /// What the Info page shows below the apps' problems, a label and a
    /// value a row (filled in by the front end: address, Wi-Fi, versions).
    pub info: Vec<(String, String)>,
    /// The screen is off for want of input.
    pub asleep: bool,
    /// A turn against an end: which way, and when.
    pub bump: Option<(i32, u64)>,
    last_input_ms: u64,
    /// A press woke the screen: its click or hold does nothing more.
    waking_press: bool,
    gear: ListGear,
    sounds: Vec<Sound>,
    /// The state changed and wants saving.
    save: bool,
}

impl Home {
    pub fn new(catalog: Catalog, state: State, now_ms: u64) -> Home {
        let focus = state.last.as_deref().and_then(|id| catalog.index_of(id)).unwrap_or(0);
        Home {
            catalog,
            state,
            focus,
            mode: Mode::List,
            info: Vec::new(),
            asleep: false,
            bump: None,
            last_input_ms: now_ms,
            waking_press: false,
            gear: ListGear::default(),
            sounds: Vec::new(),
            save: false,
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut e: Vec<Entry> = (0..self.catalog.apps.len()).map(Entry::App).collect();
        e.extend([Entry::Settings, Entry::Info]);
        e
    }

    pub fn focused(&self) -> Entry {
        let e = self.entries();
        e[self.focus.min(e.len() - 1)]
    }

    /// What the backlight should be, as a part of full: off while asleep.
    pub fn backlight(&self) -> f32 {
        if self.asleep {
            0.0
        } else {
            self.state.brightness as f32 / 100.0
        }
    }

    /// The sounds left since last taken.
    pub fn take_sounds(&mut self) -> Vec<Sound> {
        std::mem::take(&mut self.sounds)
    }

    /// Whether the state changed since last asked, and wants saving.
    pub fn take_save(&mut self) -> bool {
        std::mem::take(&mut self.save)
    }

    /// The app at `index` is starting.
    pub fn starting(&mut self, index: usize) {
        self.focus = index;
        if let Some(app) = self.catalog.apps.get(index) {
            let id = app.id.clone();
            self.state.started(&id);
            self.save = true;
        }
    }

    /// The app at `index` ended after `ran_ms`: back to the list on it,
    /// awake, saying so if it failed.
    pub fn returned(&mut self, index: usize, ran_ms: u64, outcome: Outcome, now_ms: u64) {
        self.state.ended(ran_ms, outcome == Outcome::Quit);
        self.save = true;
        self.focus = index;
        self.wake(now_ms);
        self.waking_press = false;
        self.gear.clear();
        self.mode = match outcome {
            Outcome::Quit => Mode::List,
            Outcome::Failed(how) => {
                let name = self.catalog.apps.get(index).map_or("The app", |a| a.name.as_str());
                Mode::Notice { title: format!("{name} stopped"), detail: how, until_ms: now_ms + NOTICE_MS }
            }
        };
    }

    /// The apps changed: the list is `catalog` now. The focus stays on the
    /// same app if it is still there, else on the same place, held to the
    /// list; Settings and Info keep theirs. A page or notice that is open
    /// stays.
    pub fn reload(&mut self, catalog: Catalog) {
        let new = catalog.apps.len();
        self.focus = match self.focused() {
            Entry::App(i) => {
                let same = self.catalog.apps.get(i).and_then(|a| catalog.index_of(&a.id));
                same.unwrap_or_else(|| i.min(new.saturating_sub(1)))
            }
            Entry::Settings => new,
            Entry::Info => new + 1,
        };
        self.catalog = catalog;
    }

    fn wake(&mut self, now_ms: u64) {
        self.asleep = false;
        self.last_input_ms = now_ms;
    }

    /// Acts on an event from the ring or click.
    pub fn handle(&mut self, ev: Event, now_ms: u64) -> Option<Action> {
        if self.asleep {
            self.wake(now_ms);
            self.waking_press = ev == Event::Down;
            self.gear.clear();
            return None;
        }
        self.last_input_ms = now_ms;
        match ev {
            Event::Down => {
                self.waking_press = false;
                self.gear.clear();
                return None;
            }
            Event::Up => return None,
            Event::Click | Event::Hold | Event::LongHold if self.waking_press => return None,
            _ => {}
        }
        match self.mode.clone() {
            Mode::List => self.on_list(ev, now_ms),
            Mode::Settings { row, editing } => {
                self.on_settings(ev, row, editing);
                None
            }
            Mode::Info => {
                if matches!(ev, Event::Click | Event::Hold) {
                    self.back_to_list(Entry::Info);
                }
                None
            }
            Mode::Notice { .. } => {
                if matches!(ev, Event::Click | Event::Hold) {
                    self.mode = Mode::List;
                }
                None
            }
        }
    }

    fn back_to_list(&mut self, on: Entry) {
        self.mode = Mode::List;
        if let Some(i) = self.entries().iter().position(|&e| e == on) {
            self.focus = i;
        }
    }

    fn on_list(&mut self, ev: Event, now_ms: u64) -> Option<Action> {
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return None;
                }
                let last = self.entries().len() as i64 - 1;
                let to = (self.focus as i64 + steps as i64).clamp(0, last) as usize;
                if to == self.focus {
                    self.bump = Some((steps.signum(), now_ms));
                    self.sounds.push(Sound::End);
                } else {
                    self.focus = to;
                    self.sounds.push(Sound::Tick);
                }
                None
            }
            Event::Click => {
                self.sounds.push(Sound::Click);
                match self.focused() {
                    Entry::App(i) => {
                        let app = &self.catalog.apps[i];
                        if let Some(problem) = &app.problem {
                            let title = format!("Can't start {}", app.name);
                            self.mode = Mode::Notice { title, detail: problem.clone(), until_ms: now_ms + NOTICE_MS };
                            return None;
                        }
                        Some(Action::Launch(i))
                    }
                    Entry::Settings => {
                        self.mode = Mode::Settings { row: 0, editing: false };
                        None
                    }
                    Entry::Info => {
                        self.mode = Mode::Info;
                        None
                    }
                }
            }
            _ => None,
        }
    }

    fn on_settings(&mut self, ev: Event, row: usize, editing: bool) {
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return;
                }
                if editing {
                    let moved = self.adjust(ROWS[row], steps);
                    self.sounds.push(if moved { Sound::Tick } else { Sound::End });
                } else {
                    let to = (row as i64 + steps as i64).clamp(0, ROWS.len() as i64 - 1) as usize;
                    self.sounds.push(if to == row { Sound::End } else { Sound::Tick });
                    self.mode = Mode::Settings { row: to, editing: false };
                }
            }
            Event::Click => {
                self.sounds.push(Sound::Click);
                match ROWS[row] {
                    Row::Back => self.back_to_list(Entry::Settings),
                    _ => self.mode = Mode::Settings { row, editing: !editing },
                }
            }
            Event::Hold => self.back_to_list(Entry::Settings),
            _ => {}
        }
    }

    /// Moves a setting `steps` choices; whether it moved.
    fn adjust(&mut self, row: Row, steps: i32) -> bool {
        match row {
            Row::Brightness => {
                let to = clamp_brightness(self.state.brightness as i64 + steps as i64 * BRIGHTNESS_STEP as i64);
                let moved = to != self.state.brightness;
                self.state.brightness = to;
                self.save |= moved;
                moved
            }
            Row::ScreenOff => {
                let choices = ScreenOff::CHOICES;
                let at = choices.iter().position(|&c| c == self.state.screen_off).unwrap_or(1) as i64;
                let to = (at + steps as i64).clamp(0, choices.len() as i64 - 1) as usize;
                let moved = choices[to] != self.state.screen_off;
                self.state.screen_off = choices[to];
                self.save |= moved;
                moved
            }
            Row::TimeZone => {
                // Automatic, then the short list.
                let at = self.state.tz.as_deref().and_then(|tz| zones::SHORT.iter().position(|(_, n)| *n == tz));
                let at = at.map_or(0, |i| i + 1) as i64;
                let to = (at + steps as i64).clamp(0, zones::SHORT.len() as i64) as usize;
                let tz = to.checked_sub(1).map(|i| zones::SHORT[i].1.to_owned());
                let moved = tz != self.state.tz;
                self.state.tz = tz;
                self.save |= moved;
                moved
            }
            Row::Back => false,
        }
    }

    /// A zone was found on the unit or by the network.
    pub fn found(&mut self, f: Found) {
        if self.state.tz_found.as_ref() != Some(&f) {
            self.state.tz_found = Some(f);
            self.save = true;
        }
    }

    /// Time passing: bumps end, notices go, the screen goes off. Returns
    /// whether what is shown changed.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        if self.bump.is_some_and(|(_, at)| now_ms.saturating_sub(at) >= BUMP_MS) {
            self.bump = None;
            changed = true;
        }
        if let Mode::Notice { until_ms, .. } = self.mode {
            if now_ms >= until_ms {
                self.mode = Mode::List;
                changed = true;
            }
        }
        if !self.asleep && self.state.screen_off.is_off(now_ms.saturating_sub(self.last_input_ms)) {
            self.asleep = true;
            self.mode = Mode::List;
            changed = true;
        }
        changed
    }

    /// Whether something is moving on screen (a bump).
    pub fn animating(&self) -> bool {
        self.bump.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::App;
    use crate::time::{Found, From};
    use std::path::PathBuf;

    fn app(id: &str, problem: Option<&str>) -> App {
        App {
            id: id.into(),
            name: id.to_uppercase(),
            exec: PathBuf::from("/bin/true"),
            args: vec![],
            dir: PathBuf::from("/tmp"),
            problem: problem.map(str::to_owned),
            icon: None,
        }
    }

    fn home(state: State) -> Home {
        let catalog =
            Catalog { apps: vec![app("avc", None), app("qsys", None), app("gone", Some("missing"))], skipped: vec![] };
        Home::new(catalog, state, 0)
    }

    /// A turn of `steps` list steps.
    fn turn(steps: i32) -> Event {
        Event::Turn(steps * nest_ui::input::LIST_DETENTS)
    }

    #[test]
    fn the_list_is_the_apps_then_settings_and_info_starting_on_the_last_app() {
        let h = home(State { last: Some("qsys".into()), ..State::default() });
        assert_eq!(h.entries(), [Entry::App(0), Entry::App(1), Entry::App(2), Entry::Settings, Entry::Info]);
        assert_eq!(h.focused(), Entry::App(1));
        assert_eq!(home(State::default()).focused(), Entry::App(0));
    }

    #[test]
    fn turning_moves_through_the_list_and_bumps_at_its_ends() {
        let mut h = home(State::default());
        h.handle(turn(-1), 10);
        assert_eq!((h.focus, h.bump), (0, Some((-1, 10))));
        assert_eq!(h.take_sounds(), [Sound::End]);
        h.handle(turn(2), 20);
        assert_eq!(h.focus, 2);
        h.handle(turn(9), 30);
        assert_eq!(h.focused(), Entry::Info);
        // Half a step waits for the other half.
        h.handle(Event::Turn(-1), 40);
        assert_eq!(h.focused(), Entry::Info);
        h.handle(Event::Turn(-1), 50);
        assert_eq!(h.focused(), Entry::Settings);
        assert!(h.tick(30 + BUMP_MS));
        assert_eq!(h.bump, None);
    }

    #[test]
    fn a_click_starts_an_app_and_its_end_comes_back_to_it() {
        let mut h = home(State::default());
        h.handle(turn(1), 0);
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Launch(1)));
        h.starting(1);
        assert_eq!(h.state.last.as_deref(), Some("qsys"));
        assert!(h.take_save());
        h.focus = 0;
        h.returned(1, 60_000, Outcome::Quit, 100);
        assert_eq!((h.focus, &h.mode), (1, &Mode::List));
        assert_eq!(h.state.quick_fails, 0);
    }

    #[test]
    fn an_app_that_fails_says_so_until_a_click_or_a_while() {
        let mut h = home(State::default());
        h.starting(0);
        h.returned(0, 1_000, Outcome::Failed("exit status 3".into()), 100);
        assert_eq!(h.state.quick_fails, 1);
        let Mode::Notice { title, detail, .. } = &h.mode else { panic!("{:?}", h.mode) };
        assert_eq!((title.as_str(), detail.as_str()), ("AVC stopped", "exit status 3"));
        assert_eq!(h.handle(Event::Click, 200), None);
        assert_eq!(h.mode, Mode::List);
        h.returned(0, 1_000, Outcome::Failed("killed".into()), 300);
        assert!(!h.tick(300 + NOTICE_MS - 1));
        assert!(h.tick(300 + NOTICE_MS));
        assert_eq!(h.mode, Mode::List);
    }

    #[test]
    fn an_app_that_is_not_installed_is_not_started() {
        let mut h = home(State::default());
        h.handle(turn(2), 0);
        assert_eq!(h.handle(Event::Click, 0), None);
        assert!(
            matches!(&h.mode, Mode::Notice { title, detail, .. } if title == "Can't start GONE" && detail == "missing")
        );
    }

    #[test]
    fn settings_change_brightness_and_screen_off_and_save_them() {
        let mut h = home(State { brightness: 90, ..State::default() });
        h.handle(turn(3), 0);
        assert_eq!(h.focused(), Entry::Settings);
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Settings { row: 0, editing: false });
        h.handle(Event::Click, 0);
        h.handle(turn(1), 0);
        h.handle(turn(1), 0);
        assert_eq!(h.state.brightness, 100, "stops at full");
        assert_eq!(h.take_sounds().last(), Some(&Sound::End));
        h.handle(turn(-3), 0);
        assert_eq!(h.state.brightness, 70);
        assert!((h.backlight() - 0.7).abs() < 1e-6);
        h.handle(Event::Click, 0);
        h.handle(turn(1), 0);
        h.handle(Event::Click, 0);
        h.handle(turn(2), 0);
        assert_eq!(h.state.screen_off, ScreenOff::Never);
        assert!(h.take_save());
        h.handle(Event::Click, 0);
        h.handle(turn(2), 0);
        assert_eq!(h.mode, Mode::Settings { row: 3, editing: false });
        h.handle(Event::Click, 0);
        assert_eq!((h.mode.clone(), h.focused()), (Mode::List, Entry::Settings));
    }

    #[test]
    fn time_zone_row_picks_automatic_or_a_zone() {
        let mut h = home(State::default());
        h.mode = Mode::Settings { row: 2, editing: false };
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Settings { row: 2, editing: true });
        h.handle(turn(-1), 0);
        assert_eq!(h.state.tz, None);
        assert_eq!(h.take_sounds().last(), Some(&Sound::End));
        h.handle(turn(2), 0);
        assert_eq!(h.state.tz.as_deref(), Some("America/Chicago"));
        assert!(h.take_save());
        h.handle(turn(100), 0);
        assert_eq!(h.state.tz.as_deref(), Some("Pacific/Auckland"));
        h.handle(turn(1), 0);
        assert_eq!(h.take_sounds().last(), Some(&Sound::End), "stops at the end");
        h.handle(turn(-100), 0);
        assert_eq!(h.state.tz, None, "Automatic clears it");
    }

    #[test]
    fn a_zone_found_is_kept_and_saved_once() {
        let mut h = home(State::default());
        let f = Found { name: None, rule: "JST-9".into(), from: From::Unit };
        h.found(f.clone());
        assert_eq!(h.state.tz_found, Some(f.clone()));
        assert!(h.take_save());
        h.found(f);
        assert!(!h.take_save(), "the same zone again saves nothing");
    }

    #[test]
    fn a_hold_leaves_settings_and_info_for_the_list() {
        let mut h = home(State::default());
        h.mode = Mode::Settings { row: 1, editing: true };
        h.handle(Event::Hold, 0);
        assert_eq!((h.mode.clone(), h.focused()), (Mode::List, Entry::Settings));
        h.mode = Mode::Info;
        h.handle(Event::Hold, 0);
        assert_eq!((h.mode.clone(), h.focused()), (Mode::List, Entry::Info));
    }

    #[test]
    fn the_screen_goes_off_without_input_and_the_next_press_only_wakes_it() {
        let mut h = home(State { screen_off: ScreenOff::After(30), ..State::default() });
        h.mode = Mode::Info;
        assert!(!h.tick(29_999));
        assert!(h.tick(30_000));
        assert!(h.asleep);
        assert_eq!((h.backlight(), &h.mode), (0.0, &Mode::List));
        assert_eq!(h.handle(Event::Down, 40_000), None);
        assert!(!h.asleep);
        h.handle(Event::Up, 40_100);
        assert_eq!(h.handle(Event::Click, 40_100), None, "the waking click starts nothing");
        assert_eq!(h.handle(Event::Down, 41_000), None);
        h.handle(Event::Up, 41_100);
        assert_eq!(h.handle(Event::Click, 41_100), Some(Action::Launch(0)));
        // Never: stays on.
        h.state.screen_off = ScreenOff::Never;
        assert!(!h.tick(u64::MAX / 2));
    }

    #[test]
    fn reloading_keeps_the_focus_on_the_same_app() {
        let mut h = home(State::default());
        h.focus = 2;
        h.reload(Catalog { apps: vec![app("avc", None), app("gone", Some("missing"))], skipped: vec![] });
        assert_eq!(h.focus, 1);
        assert_eq!(h.focused(), Entry::App(1));
        h.focus = 3;
        h.reload(Catalog { apps: vec![app("avc", None)], skipped: vec![] });
        assert_eq!(h.focused(), Entry::Info);
        h.focus = 1;
        h.reload(Catalog { apps: vec![app("avc", None), app("b", None)], skipped: vec![] });
        assert_eq!(h.focused(), Entry::Settings);
    }

    #[test]
    fn reloading_without_the_focused_app_stays_in_place() {
        let mut h = home(State::default());
        h.focus = 1;
        h.mode = Mode::Info;
        h.reload(Catalog { apps: vec![app("avc", None), app("gone", None)], skipped: vec![] });
        assert_eq!((h.focused(), &h.mode), (Entry::App(1), &Mode::Info));
        h.reload(Catalog { apps: vec![app("avc", None)], skipped: vec![] });
        assert_eq!(h.focused(), Entry::App(0));
        h.reload(Catalog::default());
        assert_eq!(h.focused(), Entry::Settings);
    }

    #[test]
    fn a_removed_last_app_is_not_started_at_boot() {
        let state = State { last: Some("gone".into()), ..State::default() };
        assert_eq!(state.boot_app(["a"]), None);
    }
}

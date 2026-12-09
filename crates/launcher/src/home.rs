//! The launcher's screen as state: what is shown and what the ring and
//! click do, with no drawing and no devices, so that it can be tested.
//!
//! The list holds the installed apps, then Get apps, Settings and Info. The
//! ring moves through it, a click opens what is in the middle: an app is
//! started (handle returns [`Action::Launch`]; the front end runs it and
//! calls [`Home::returned`] when it ends). The list does not wrap; a turn
//! past an end bumps. Get apps lists the catalog's apps ([`Shelf`]); a click
//! opens one, and a click on its page installs, updates or removes it
//! ([`Action::Work`], for the front end's worker). Settings holds the
//! launcher's brightness, how soon its screen goes off, the time zone and
//! Wi-Fi, whose page lists the networks nearby and joins one, a password
//! typed on the ring keyboard ([`Action::Wifi`], for the Wi-Fi worker); a
//! hold leaves a page for the one before. With no input for the Settings' time,
//! the screen goes off, unless Get apps is at work; the next input only
//! wakes it.

use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

use crate::catalog::Catalog;
use crate::getapps::Command;
use crate::keyboard::{Keyboard, Typed};
use crate::shelf::{Can, Shelf};
use crate::state::{clamp_brightness, ScreenOff, State, BRIGHTNESS_STEP};
use crate::time::Found;
use crate::wifi::{self, Current, JoinError, Network, Saved, Secret, Security};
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
    GetApps,
    Settings,
    Info,
}

/// A row of the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Brightness,
    ScreenOff,
    TimeZone,
    Sounds,
    Beta,
    Wifi,
    Back,
}

pub const ROWS: [Row; 7] =
    [Row::Brightness, Row::ScreenOff, Row::TimeZone, Row::Sounds, Row::Beta, Row::Wifi, Row::Back];

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    List,
    Settings {
        row: usize,
        editing: bool,
    },
    Info,
    /// Get apps' list: its rows ([`Shelf::rows`]), then Back.
    GetApps {
        row: usize,
    },
    /// One app of Get apps, by id: its action, then Back. `confirm`: Remove
    /// was clicked once. `back`: Back is chosen, not the action.
    GetApp {
        id: String,
        confirm: bool,
        back: bool,
    },
    /// The Wi-Fi page: the networks nearby, then Saved networks, then Back.
    Wifi {
        row: usize,
    },
    /// The saved networks, then Back. `confirm`: clicks so far towards
    /// forgetting the one chosen (one is needed, two for the network the
    /// unit is on).
    SavedList {
        row: usize,
        confirm: u8,
    },
    /// Typing `network`'s password.
    Keyboard {
        network: Network,
        keyboard: Keyboard,
    },
    /// Joining `network`, with the password typed, if one was.
    Joining {
        network: Network,
        password: Option<Secret>,
    },
    /// How a join ended. `again`: Try again is chosen, not Back.
    Joined {
        network: Network,
        result: Result<Current, JoinError>,
        password: Option<Secret>,
        again: bool,
    },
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
    /// Give this to the Get apps worker.
    Work(Command),
    /// Give this to the Wi-Fi worker.
    Wifi(wifi::Command),
}

/// What the Wi-Fi page knows, from the Wi-Fi worker's reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiView {
    pub current: Option<Current>,
    pub nearby: Vec<Network>,
    /// Ours, then Nest's.
    pub saved: Vec<Saved>,
    /// A scan is under way.
    pub scanning: bool,
    /// A join is under way.
    pub joining: bool,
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
    pub shelf: Shelf,
    pub wifi: WifiView,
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
        let shelf = Shelf { beta: state.beta, ..Shelf::default() };
        Home {
            catalog,
            state,
            shelf,
            wifi: WifiView::default(),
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
        e.extend([Entry::GetApps, Entry::Settings, Entry::Info]);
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
            Entry::GetApps => new,
            Entry::Settings => new + 1,
            Entry::Info => new + 2,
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
            Mode::Settings { row, editing } => self.on_settings(ev, row, editing),
            Mode::Wifi { row } => self.on_wifi(ev, row),
            Mode::SavedList { row, confirm } => self.on_saved_list(ev, row, confirm),
            Mode::Keyboard { network, keyboard } => self.on_keyboard(ev, network, keyboard),
            Mode::Joining { .. } => {
                // Cancelled once the worker says so.
                (ev == Event::Hold).then_some(Action::Wifi(wifi::Command::Cancel))
            }
            Mode::Joined { network, result, password, again } => self.on_joined(ev, network, result, password, again),
            Mode::Info => {
                if matches!(ev, Event::Click | Event::Hold) {
                    self.back_to_list(Entry::Info);
                }
                None
            }
            Mode::GetApps { row } => {
                self.on_get_apps(ev, row);
                None
            }
            Mode::GetApp { id, confirm, back } => self.on_get_app(ev, &id, confirm, back),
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
                    Entry::GetApps => {
                        self.mode = Mode::GetApps { row: 0 };
                        self.shelf.stale(now_ms).then_some(Action::Work(Command::Refresh))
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

    fn on_settings(&mut self, ev: Event, row: usize, editing: bool) -> Option<Action> {
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return None;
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
                    Row::Wifi => {
                        self.mode = Mode::Wifi { row: 0 };
                        self.wifi.scanning = true;
                        return Some(Action::Wifi(wifi::Command::Scan));
                    }
                    _ => self.mode = Mode::Settings { row, editing: !editing },
                }
            }
            Event::Hold => self.back_to_list(Entry::Settings),
            _ => {}
        }
        None
    }

    fn on_get_apps(&mut self, ev: Event, row: usize) {
        let rows = self.shelf.rows(&self.catalog);
        // The rows, then Back.
        let back = rows.len();
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return;
                }
                let to = (row.min(back) as i64 + steps as i64).clamp(0, back as i64) as usize;
                self.sounds.push(if to == row { Sound::End } else { Sound::Tick });
                self.mode = Mode::GetApps { row: to };
            }
            Event::Click => {
                self.sounds.push(Sound::Click);
                match rows.get(row) {
                    Some(r) => self.mode = Mode::GetApp { id: r.id.clone(), confirm: false, back: false },
                    None => self.back_to_list(Entry::GetApps),
                }
            }
            Event::Hold => self.back_to_list(Entry::GetApps),
            _ => {}
        }
    }

    /// Whether app `id`'s page has an action to choose besides Back: no
    /// work under way, and Install, Update or Remove to do.
    pub fn get_app_has_action(&self, id: &str) -> bool {
        self.shelf.job.is_none()
            && self.shelf.rows(&self.catalog).iter().find(|r| r.id == id).is_some_and(|r| match r.can {
                Can::Install | Can::Update => r.entry.is_some(),
                Can::Remove => true,
                _ => false,
            })
    }

    fn on_get_app(&mut self, ev: Event, id: &str, confirm: bool, back: bool) -> Option<Action> {
        let rows = self.shelf.rows(&self.catalog);
        let at = rows.iter().position(|r| r.id == id);
        let on_back = back || !self.get_app_has_action(id);
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return None;
                }
                // The action is above Back: turning on goes down to Back.
                let to_back = if self.get_app_has_action(id) { steps > 0 } else { true };
                self.sounds.push(if to_back == on_back { Sound::End } else { Sound::Tick });
                self.mode = Mode::GetApp { id: id.to_owned(), confirm: false, back: to_back };
            }
            Event::Click if on_back => {
                self.sounds.push(Sound::Click);
                self.mode = Mode::GetApps { row: at.unwrap_or(0) };
            }
            Event::Click => {
                let Some(row) = at.map(|i| &rows[i]) else {
                    self.sounds.push(Sound::End);
                    return None;
                };
                let command = match (&row.can, &row.entry) {
                    (Can::Install | Can::Update, Some(entry)) => Command::Get(Box::new(entry.clone())),
                    (Can::Remove, _) if confirm => Command::Remove(row.id.clone()),
                    (Can::Remove, _) => {
                        self.sounds.push(Sound::Click);
                        self.mode = Mode::GetApp { id: id.to_owned(), confirm: true, back: false };
                        return None;
                    }
                    _ => {
                        self.sounds.push(Sound::End);
                        return None;
                    }
                };
                self.sounds.push(Sound::Click);
                self.shelf.start(row, matches!(command, Command::Remove(_)));
                // Back stays chosen once the work is done, so a stray click
                // after it never starts another.
                self.mode = Mode::GetApp { id: id.to_owned(), confirm: false, back: true };
                return Some(Action::Work(command));
            }
            _ => {}
        }
        None
    }

    /// Back to Settings, on the Wi-Fi row.
    fn back_to_settings(&mut self) {
        let row = ROWS.iter().position(|&r| r == Row::Wifi).unwrap_or(0);
        self.mode = Mode::Settings { row, editing: false };
    }

    /// The Wi-Fi page on `network`'s row, or the first.
    fn back_to_wifi(&mut self, network: &Network) {
        let row = self.wifi.nearby.iter().position(|n| n.ssid == network.ssid && n.security == network.security);
        self.mode = Mode::Wifi { row: row.unwrap_or(0) };
    }

    /// A list's row after `steps`, held to `0..=last`, with its sound.
    fn step_row(&mut self, row: usize, steps: i32, last: usize) -> usize {
        let to = (row.min(last) as i64 + steps as i64).clamp(0, last as i64) as usize;
        self.sounds.push(if to == row { Sound::End } else { Sound::Tick });
        to
    }

    /// The saved network `network` is, if it is one.
    fn saved_as(&self, network: &Network) -> Option<&Saved> {
        self.wifi.saved.iter().find(|s| s.ssid == network.ssid && s.security == network.security)
    }

    /// Starts joining `network` as `saved`.
    fn join(&mut self, network: Network, saved: Saved, new: bool, password: Option<Secret>) -> Option<Action> {
        self.wifi.joining = true;
        self.mode = Mode::Joining { network, password };
        Some(Action::Wifi(wifi::Command::Join { network: saved, new }))
    }

    fn on_wifi(&mut self, ev: Event, row: usize) -> Option<Action> {
        let n = self.wifi.nearby.len();
        // The networks, then Saved networks, then Back.
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    let to = self.step_row(row, steps, n + 1);
                    self.mode = Mode::Wifi { row: to };
                }
                None
            }
            Event::Click => {
                let Some(network) = self.wifi.nearby.get(row).cloned() else {
                    self.sounds.push(Sound::Click);
                    if row == n {
                        self.mode = Mode::SavedList { row: 0, confirm: 0 };
                    } else {
                        self.back_to_settings();
                    }
                    return None;
                };
                if network.connected {
                    self.sounds.push(Sound::End);
                    return None;
                }
                self.sounds.push(Sound::Click);
                if let Some(saved) = self.saved_as(&network).cloned() {
                    return self.join(network, saved, false, None);
                }
                if network.security == Security::Open {
                    let saved = Saved {
                        ssid: network.ssid.clone(),
                        security: Security::Open,
                        passphrase: None,
                        from_nest: false,
                    };
                    return self.join(network, saved, true, None);
                }
                let keyboard = Keyboard::new(network.security.min_password(), String::new());
                self.mode = Mode::Keyboard { network, keyboard };
                None
            }
            Event::Hold => {
                self.back_to_settings();
                None
            }
            _ => None,
        }
    }

    fn on_saved_list(&mut self, ev: Event, row: usize, confirm: u8) -> Option<Action> {
        let n = self.wifi.saved.len();
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    let to = self.step_row(row, steps, n);
                    self.mode = Mode::SavedList { row: to, confirm: 0 };
                }
                None
            }
            Event::Click => {
                let Some(saved) = self.wifi.saved.get(row) else {
                    self.sounds.push(Sound::Click);
                    self.mode = Mode::Wifi { row: self.wifi.nearby.len() };
                    return None;
                };
                if saved.from_nest {
                    self.sounds.push(Sound::End);
                    return None;
                }
                self.sounds.push(Sound::Click);
                let current = self.wifi.current.as_ref().is_some_and(|c| c.ssid == saved.ssid);
                let needed = if current { 2 } else { 1 };
                if confirm < needed {
                    self.mode = Mode::SavedList { row, confirm: confirm + 1 };
                    return None;
                }
                let ssid = saved.ssid.clone();
                self.mode = Mode::SavedList { row, confirm: 0 };
                Some(Action::Wifi(wifi::Command::Forget(ssid)))
            }
            Event::Hold => {
                self.mode = Mode::Wifi { row: self.wifi.nearby.len() };
                None
            }
            _ => None,
        }
    }

    fn on_keyboard(&mut self, ev: Event, network: Network, mut keyboard: Keyboard) -> Option<Action> {
        match ev {
            // One detent a key, not a list's two: typing wants the speed.
            Event::Turn(detents) => {
                keyboard.turn(detents);
                self.sounds.push(Sound::Tick);
            }
            Event::Click => match keyboard.click() {
                Typed::Refused => self.sounds.push(Sound::End),
                Typed::Done => {
                    self.sounds.push(Sound::Click);
                    let text = keyboard.text;
                    let saved = Saved {
                        ssid: network.ssid.clone(),
                        security: network.security,
                        passphrase: Some(text.clone()),
                        from_nest: false,
                    };
                    return self.join(network, saved, true, Some(Secret(text)));
                }
                _ => self.sounds.push(Sound::Click),
            },
            Event::Hold => {
                self.back_to_wifi(&network);
                return None;
            }
            _ => return None,
        }
        self.mode = Mode::Keyboard { network, keyboard };
        None
    }

    /// Whether a failed join of `network` may be tried again: not for a
    /// network Nest saved, which our file must not hold a second time.
    pub fn can_try_again(&self, network: &Network) -> bool {
        !self.saved_as(network).is_some_and(|s| s.from_nest)
    }

    fn on_joined(
        &mut self,
        ev: Event,
        network: Network,
        result: Result<Current, JoinError>,
        password: Option<Secret>,
        again: bool,
    ) -> Option<Action> {
        let can_again = result.is_err() && self.can_try_again(&network);
        match ev {
            Event::Turn(detents) => {
                let steps = self.gear.feed(detents);
                if steps == 0 {
                    return None;
                }
                // Try again is above Back.
                let to = can_again && steps < 0;
                self.sounds.push(if to == again { Sound::End } else { Sound::Tick });
                self.mode = Mode::Joined { network, result, password, again: to };
                None
            }
            Event::Click if again && can_again => {
                self.sounds.push(Sound::Click);
                if network.security == Security::Open {
                    let saved = Saved {
                        ssid: network.ssid.clone(),
                        security: Security::Open,
                        passphrase: None,
                        from_nest: false,
                    };
                    return self.join(network, saved, true, None);
                }
                let text = password.map(|p| p.0).unwrap_or_default();
                let keyboard = Keyboard::new(network.security.min_password(), text);
                self.mode = Mode::Keyboard { network, keyboard };
                None
            }
            Event::Click | Event::Hold => {
                self.sounds.push(Sound::Click);
                if result.is_ok() {
                    self.mode = Mode::Wifi { row: 0 };
                } else {
                    self.back_to_wifi(&network);
                }
                None
            }
            _ => None,
        }
    }

    /// The Wi-Fi worker said something.
    pub fn wifi_report(&mut self, report: wifi::Report) {
        match report {
            wifi::Report::Nearby(nearby) => {
                // The page stays on what it was on, as the rows move.
                if let Mode::Wifi { row } = self.mode {
                    let old = &self.wifi.nearby;
                    let row = match old.get(row) {
                        Some(n) => {
                            nearby.iter().position(|x| x.ssid == n.ssid && x.security == n.security).unwrap_or(0)
                        }
                        None => nearby.len() + row.saturating_sub(old.len()).min(1),
                    };
                    self.mode = Mode::Wifi { row };
                }
                self.wifi.nearby = nearby;
                self.wifi.scanning = false;
            }
            wifi::Report::Saved(saved) => {
                self.wifi.saved = saved;
                for n in &mut self.wifi.nearby {
                    n.saved = self.wifi.saved.iter().any(|s| s.ssid == n.ssid && s.security == n.security);
                }
            }
            wifi::Report::Current(current) => {
                for n in &mut self.wifi.nearby {
                    n.connected = current.as_ref().is_some_and(|c| c.ssid == n.ssid);
                }
                self.wifi.current = current;
            }
            wifi::Report::Joined(result) => {
                self.wifi.joining = false;
                if let Mode::Joining { network, password } = self.mode.clone() {
                    let again = result.is_err() && self.can_try_again(&network);
                    self.mode = Mode::Joined { network, result, password, again };
                }
            }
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
            Row::Sounds => {
                // Right is On, left is Off.
                let to = steps > 0;
                let moved = to != self.state.sounds;
                self.state.sounds = to;
                self.save |= moved;
                moved
            }
            Row::Beta => {
                // Right is On, left is Off.
                let to = steps > 0;
                let moved = to != self.state.beta;
                self.state.beta = to;
                self.shelf.beta = to;
                self.save |= moved;
                moved
            }
            Row::Wifi | Row::Back => false,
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
        if self.shelf.job.is_some() || self.wifi.scanning || self.wifi.joining {
            // The screen stays on while Get apps or Wi-Fi works.
            self.last_input_ms = now_ms;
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
            version: None,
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
        assert_eq!(
            h.entries(),
            [Entry::App(0), Entry::App(1), Entry::App(2), Entry::GetApps, Entry::Settings, Entry::Info]
        );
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
        h.handle(turn(4), 0);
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
        h.handle(turn(5), 0);
        assert_eq!(h.mode, Mode::Settings { row: 6, editing: false });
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
    fn beta_row_turns_beta_apps_on_and_off() {
        let mut h = home(State::default());
        assert!(!h.shelf.beta);
        h.mode = Mode::Settings { row: 4, editing: false };
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Settings { row: 4, editing: true });
        h.handle(turn(-1), 0);
        assert_eq!(h.take_sounds().last(), Some(&Sound::End), "already off");
        h.handle(turn(1), 0);
        assert!(h.state.beta && h.shelf.beta);
        assert!(h.take_save());
        h.handle(turn(3), 0);
        assert_eq!(h.take_sounds().last(), Some(&Sound::End), "already on");
        h.handle(turn(-2), 0);
        assert!(!h.state.beta && !h.shelf.beta);
        let h = home(State { beta: true, ..State::default() });
        assert!(h.shelf.beta, "from the saved state");
    }

    #[test]
    fn sounds_row_turns_the_sounds_on_and_off() {
        let mut h = home(State::default());
        h.mode = Mode::Settings { row: 3, editing: false };
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Settings { row: 3, editing: true });
        h.handle(turn(1), 0);
        assert_eq!(h.take_sounds().last(), Some(&Sound::End), "already on");
        h.handle(turn(-1), 0);
        assert!(!h.state.sounds);
        assert!(h.take_save());
        h.handle(turn(2), 0);
        assert!(h.state.sounds);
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
        h.focus = 5;
        h.reload(Catalog { apps: vec![app("avc", None)], skipped: vec![] });
        assert_eq!(h.focused(), Entry::Info);
        h.focus = 2;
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
        assert_eq!(h.focused(), Entry::GetApps);
    }

    #[test]
    fn a_removed_last_app_is_not_started_at_boot() {
        let state = State { last: Some("gone".into()), ..State::default() };
        assert_eq!(state.boot_app(["a"]), None);
    }

    /// A catalog with `avc` 2.0 and `timer` 1.0, and `avc` 1.0 installed.
    fn with_catalog() -> Home {
        let entry = |id: &str, version: &str| {
            serde_json::json!({ "id": id, "channel": "stable", "name": id.to_uppercase(), "version": version, "size": 10,
                "url": format!("https://x.test/{id}.nestapp"), "sha256": "0".repeat(64) })
        };
        let json =
            serde_json::json!({ "format": 2, "serial": 1, "apps": [entry("avc", "2.0"), entry("timer", "1.0")] });
        let mut avc = app("avc", None);
        avc.version = Some("1.0".into());
        let mut h = Home::new(Catalog { apps: vec![avc], skipped: vec![] }, State::default(), 0);
        h.shelf.published = Some(crate::package::published::Published::parse(json.to_string().as_bytes()).unwrap());
        h
    }

    #[test]
    fn opening_get_apps_fetches_unless_it_did_lately() {
        let mut h = with_catalog();
        h.handle(turn(1), 0);
        assert_eq!(h.focused(), Entry::GetApps);
        assert_eq!(h.handle(Event::Click, 1_000), Some(Action::Work(Command::Refresh)));
        assert_eq!(h.mode, Mode::GetApps { row: 0 });
        h.handle(Event::Hold, 1_000);
        assert_eq!((h.mode.clone(), h.focused()), (Mode::List, Entry::GetApps));
        h.shelf.report(crate::getapps::Report::Catalog(Err("Can't reach the server".into())));
        assert_eq!(h.handle(Event::Click, 2_000), None, "tried a moment ago");
    }

    #[test]
    fn an_app_is_installed_from_its_page_and_the_screen_stays_on_meanwhile() {
        let mut h = with_catalog();
        h.state.screen_off = ScreenOff::After(30);
        h.mode = Mode::GetApps { row: 0 };
        h.handle(turn(1), 0);
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::GetApp { id: "timer".into(), confirm: false, back: false });
        let Some(Action::Work(Command::Get(entry))) = h.handle(Event::Click, 0) else { panic!("{:?}", h.mode) };
        assert_eq!(entry.id.as_str(), "timer");
        assert_eq!(h.shelf.job.as_ref().map(|job| job.id.as_str()), Some("timer"));
        assert_eq!(h.mode, Mode::GetApp { id: "timer".into(), confirm: false, back: true }, "Back is chosen");
        h.tick(120_000);
        assert!(!h.asleep);
        h.shelf.report(crate::getapps::Report::Done { id: "timer".into(), result: Ok("1.0".into()) });
        assert_eq!(h.handle(Event::Click, 120_000), None, "a click after the work goes back");
        assert_eq!(h.mode, Mode::GetApps { row: 1 });
    }

    #[test]
    fn an_update_is_one_click_and_a_remove_two() {
        let mut h = with_catalog();
        h.mode = Mode::GetApp { id: "avc".into(), confirm: false, back: false };
        assert!(matches!(h.handle(Event::Click, 0), Some(Action::Work(Command::Get(_)))));
        h.shelf.report(crate::getapps::Report::Done { id: "avc".into(), result: Ok("2.0".into()) });
        h.catalog.apps[0].version = Some("2.0".into());
        h.handle(turn(-1), 0);
        assert_eq!(h.mode, Mode::GetApp { id: "avc".into(), confirm: false, back: false });
        assert_eq!(h.handle(Event::Click, 0), None);
        assert_eq!(h.mode, Mode::GetApp { id: "avc".into(), confirm: true, back: false });
        h.handle(turn(1), 0);
        assert_eq!(h.mode, Mode::GetApp { id: "avc".into(), confirm: false, back: true }, "a turn takes it back");
        h.handle(turn(-1), 0);
        h.handle(Event::Click, 0);
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Work(Command::Remove("avc".into()))));
        assert!(h.shelf.job.as_ref().is_some_and(|job| job.removing));
    }

    #[test]
    fn back_on_an_apps_page_is_a_turn_and_a_click_and_a_hold_does_nothing() {
        let mut h = with_catalog();
        h.mode = Mode::GetApps { row: 1 };
        h.handle(Event::Click, 0);
        let page = h.mode.clone();
        let Mode::GetApp { id, back: false, .. } = page.clone() else { panic!("{page:?}") };
        h.handle(Event::Hold, 0);
        assert_eq!(h.mode, page, "a hold stays on the page");
        h.handle(turn(1), 0);
        assert_eq!(h.mode, Mode::GetApp { id: id.clone(), confirm: false, back: true });
        h.handle(turn(1), 0);
        assert_eq!(h.mode, Mode::GetApp { id, confirm: false, back: true }, "Back is the last");
        assert_eq!(h.handle(Event::Click, 0), None);
        assert_eq!(h.mode, Mode::GetApps { row: 1 });
    }

    #[test]
    fn a_page_with_nothing_to_do_has_back_alone() {
        let mut h = with_catalog();
        h.mode = Mode::GetApp { id: "gone".into(), confirm: false, back: false };
        assert!(!h.get_app_has_action("gone"));
        h.handle(turn(-1), 0);
        assert_eq!(h.mode, Mode::GetApp { id: "gone".into(), confirm: false, back: true });
        h.handle(Event::Click, 0);
        assert!(matches!(h.mode, Mode::GetApps { .. }));
    }

    // The Wi-Fi page.

    use crate::keyboard::{Key, Keyboard, SETS};
    use crate::wifi::{Command as Wifi, Current, JoinError, Network, Report, Saved, Secret, Security};

    fn wnet(name: &str, security: Security, saved: bool, connected: bool) -> Network {
        Network { ssid: name.into(), name: name.into(), security, strength: 50, saved, connected }
    }

    fn wsaved(name: &str, security: Security, passphrase: Option<&str>, from_nest: bool) -> Saved {
        Saved { ssid: name.into(), security, passphrase: passphrase.map(Into::into), from_nest }
    }

    fn wifi_row() -> usize {
        ROWS.iter().position(|&r| r == Row::Wifi).unwrap()
    }

    /// On the Wi-Fi page: on Home (saved here, the unit on it), with Cafe
    /// (open), Venue (a password) and NestNet (saved by Nest) nearby.
    fn wifi_home() -> Home {
        let mut h = home(State::default());
        h.wifi.nearby = vec![
            wnet("Home", Security::Psk, true, true),
            wnet("Cafe", Security::Open, false, false),
            wnet("Venue", Security::Psk, false, false),
            wnet("NestNet", Security::Psk, true, false),
        ];
        h.wifi.saved = vec![
            wsaved("Home", Security::Psk, Some("homepass"), false),
            wsaved("NestNet", Security::Psk, Some("nestpass"), true),
        ];
        h.wifi.current =
            Some(Current { ssid: b"Home".to_vec(), name: "Home".into(), address: Some("10.0.0.2".into()) });
        h.mode = Mode::Wifi { row: 0 };
        h
    }

    fn typed(h: &mut Home, text: &str) -> Option<Action> {
        let Mode::Keyboard { network, .. } = h.mode.clone() else { panic!("{:?}", h.mode) };
        let at = SETS[0].iter().position(|&k| k == Key::Done).unwrap();
        let keyboard = Keyboard { set: 0, at, text: text.into(), min: network.security.min_password() };
        h.mode = Mode::Keyboard { network, keyboard };
        h.handle(Event::Click, 0)
    }

    #[test]
    fn wifi_row_opens_the_page_and_scans() {
        let mut h = home(State::default());
        assert_eq!(ROWS[wifi_row() + 1], Row::Back);
        h.mode = Mode::Settings { row: wifi_row(), editing: false };
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Wifi(Wifi::Scan)));
        assert_eq!(h.mode, Mode::Wifi { row: 0 });
        assert!(h.wifi.scanning);
        h.wifi_report(Report::Nearby(vec![wnet("Cafe", Security::Open, false, false)]));
        assert!(!h.wifi.scanning);
        assert_eq!(h.wifi.nearby.len(), 1);
    }

    #[test]
    fn an_open_or_saved_network_joins_at_once() {
        let mut h = wifi_home();
        h.handle(turn(1), 0);
        let cafe = wsaved("Cafe", Security::Open, None, false);
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Wifi(Wifi::Join { network: cafe, new: true })));
        assert!(matches!(&h.mode, Mode::Joining { network, password: None } if network.name == "Cafe"));
        assert!(h.wifi.joining);
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 3 };
        let nest = wsaved("NestNet", Security::Psk, Some("nestpass"), true);
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Wifi(Wifi::Join { network: nest, new: false })));
    }

    #[test]
    fn a_locked_network_opens_the_keyboard() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 2 };
        assert_eq!(h.handle(Event::Click, 0), None);
        let Mode::Keyboard { network, keyboard } = &h.mode else { panic!("{:?}", h.mode) };
        assert_eq!((network.name.as_str(), keyboard), ("Venue", &Keyboard::new(8, String::new())));
        // One detent moves one key.
        h.handle(Event::Turn(1), 0);
        assert!(matches!(&h.mode, Mode::Keyboard { keyboard, .. } if keyboard.key() == Key::Char('b')));
        h.handle(Event::Click, 0);
        assert!(matches!(&h.mode, Mode::Keyboard { keyboard, .. } if keyboard.text == "b"));
        h.handle(Event::Hold, 0);
        assert_eq!(h.mode, Mode::Wifi { row: 2 });
    }

    #[test]
    fn done_joins_with_the_typed_password() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 2 };
        h.handle(Event::Click, 0);
        assert_eq!(typed(&mut h, "short"), None, "too short for WPA");
        assert_eq!(h.take_sounds().last(), Some(&Sound::End));
        let venue = wsaved("Venue", Security::Psk, Some("letmein1"), false);
        assert_eq!(typed(&mut h, "letmein1"), Some(Action::Wifi(Wifi::Join { network: venue, new: true })));
        assert!(matches!(&h.mode, Mode::Joining { password: Some(p), .. } if p.0 == "letmein1"));
    }

    #[test]
    fn a_failed_join_offers_try_again_with_the_password_kept() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 2 };
        h.handle(Event::Click, 0);
        typed(&mut h, "letmein1");
        h.wifi_report(Report::Joined(Err(JoinError::WrongPassword)));
        assert!(!h.wifi.joining);
        assert!(matches!(&h.mode, Mode::Joined { result: Err(JoinError::WrongPassword), again: true, .. }));
        assert_eq!(h.handle(Event::Click, 0), None);
        assert!(matches!(&h.mode, Mode::Keyboard { keyboard, .. } if keyboard.text == "letmein1"));
        // Nest's own network: no Try again, as our file must not hold it.
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 3 };
        h.handle(Event::Click, 0);
        h.wifi_report(Report::Joined(Err(JoinError::OutOfRange)));
        assert!(matches!(&h.mode, Mode::Joined { again: false, .. }));
        h.handle(turn(-1), 0);
        assert!(matches!(&h.mode, Mode::Joined { again: false, .. }));
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Wifi { row: 3 });
    }

    #[test]
    fn a_join_that_works_goes_back_to_the_page() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 1 };
        h.handle(Event::Click, 0);
        let cafe = Current { ssid: b"Cafe".to_vec(), name: "Cafe".into(), address: Some("10.0.0.9".into()) };
        h.wifi_report(Report::Joined(Ok(cafe.clone())));
        assert!(matches!(&h.mode, Mode::Joined { result: Ok(c), .. } if *c == cafe));
        h.wifi_report(Report::Current(Some(cafe)));
        assert!(h.wifi.nearby.iter().any(|n| n.name == "Cafe" && n.connected));
        assert!(h.wifi.nearby.iter().all(|n| n.name == "Cafe" || !n.connected));
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Wifi { row: 0 });
    }

    #[test]
    fn a_hold_while_joining_cancels() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 1 };
        h.handle(Event::Click, 0);
        assert_eq!(h.handle(Event::Hold, 0), Some(Action::Wifi(Wifi::Cancel)));
        assert!(matches!(h.mode, Mode::Joining { .. }));
        h.wifi_report(Report::Joined(Err(JoinError::Cancelled)));
        assert!(matches!(h.mode, Mode::Joined { result: Err(JoinError::Cancelled), .. }));
    }

    #[test]
    fn forgetting_the_current_network_asks_twice() {
        let mut h = wifi_home();
        h.wifi.saved.push(wsaved("Cafe", Security::Open, None, false));
        h.mode = Mode::Wifi { row: 4 };
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::SavedList { row: 0, confirm: 0 });
        assert_eq!(h.handle(Event::Click, 0), None);
        assert_eq!(h.handle(Event::Click, 0), None);
        assert_eq!(h.mode, Mode::SavedList { row: 0, confirm: 2 });
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Wifi(Wifi::Forget(b"Home".to_vec()))));
        // Another: once is enough; turning away forgets the click.
        h.mode = Mode::SavedList { row: 2, confirm: 0 };
        h.handle(Event::Click, 0);
        h.handle(turn(-1), 0);
        h.handle(turn(1), 0);
        assert_eq!(h.mode, Mode::SavedList { row: 2, confirm: 0 });
        h.handle(Event::Click, 0);
        assert_eq!(h.handle(Event::Click, 0), Some(Action::Wifi(Wifi::Forget(b"Cafe".to_vec()))));
        h.wifi_report(Report::Saved(vec![wsaved("NestNet", Security::Psk, Some("nestpass"), true)]));
        assert!(h.wifi.nearby.iter().all(|n| n.saved == (n.name == "NestNet")));
        // Back, then out to the page on its row.
        h.mode = Mode::SavedList { row: 9, confirm: 0 };
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Wifi { row: 4 });
    }

    #[test]
    fn nest_saved_networks_cannot_be_forgotten() {
        let mut h = wifi_home();
        h.mode = Mode::SavedList { row: 1, confirm: 0 };
        for _ in 0..3 {
            assert_eq!(h.handle(Event::Click, 0), None);
        }
        assert_eq!(h.mode, Mode::SavedList { row: 1, confirm: 0 });
        assert_eq!(h.take_sounds(), [Sound::End, Sound::End, Sound::End]);
    }

    #[test]
    fn the_screen_stays_on_while_joining() {
        let mut h = wifi_home();
        h.wifi.joining = true;
        h.tick(10_000_000);
        assert!(!h.asleep);
        h.wifi.joining = false;
        h.wifi.scanning = true;
        h.tick(20_000_000);
        assert!(!h.asleep);
        h.wifi.scanning = false;
        h.tick(30_000_000);
        assert!(h.asleep);
    }

    #[test]
    fn a_hold_leaves_the_page_for_settings() {
        let mut h = wifi_home();
        h.mode = Mode::Wifi { row: 2 };
        h.handle(Event::Hold, 0);
        assert_eq!(h.mode, Mode::Settings { row: wifi_row(), editing: false });
        let mut h = wifi_home();
        h.handle(turn(9), 0);
        assert_eq!(h.mode, Mode::Wifi { row: 5 }, "Back, after the 4 networks and Saved networks");
        h.handle(Event::Click, 0);
        assert_eq!(h.mode, Mode::Settings { row: wifi_row(), editing: false });
    }

    #[test]
    fn new_scan_results_keep_the_focus_on_the_same_row() {
        let mut h = home(State::default());
        h.mode = Mode::Settings { row: wifi_row(), editing: false };
        h.handle(Event::Click, 0);
        h.handle(turn(1), 0);
        assert_eq!(h.mode, Mode::Wifi { row: 1 }, "Back, before any network is found");
        let (cafe, venue) = (wnet("Cafe", Security::Open, false, false), wnet("Venue", Security::Psk, false, false));
        h.wifi_report(Report::Nearby(vec![cafe.clone(), venue.clone()]));
        assert_eq!(h.mode, Mode::Wifi { row: 3 }, "still Back");
        h.mode = Mode::Wifi { row: 2 };
        h.wifi_report(Report::Nearby(vec![venue.clone(), cafe.clone(), wnet("New", Security::Open, false, false)]));
        assert_eq!(h.mode, Mode::Wifi { row: 3 }, "still Saved networks");
        h.mode = Mode::Wifi { row: 0 };
        h.wifi_report(Report::Nearby(vec![cafe, venue]));
        assert_eq!(h.mode, Mode::Wifi { row: 1 }, "still on Venue");
        h.wifi_report(Report::Nearby(vec![]));
        assert_eq!(h.mode, Mode::Wifi { row: 0 }, "Venue gone: the first row");
    }

    #[test]
    fn passwords_are_not_in_debug_output() {
        let mode = Mode::Joining {
            network: wnet("V", Security::Psk, false, false),
            password: Some(Secret("hunter22".into())),
        };
        let keyboard = Keyboard::new(8, "hunter22".into());
        assert!(!format!("{mode:?}{keyboard:?}").contains("hunter22"));
    }
}

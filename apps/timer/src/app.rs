//! What the app is: its screens, what the ring and click do on each, the
//! timer, the alarms and the desk clock face. No display, ring or clock of
//! its own: the time comes in with every call (`now_ms` from a monotonic
//! clock, `local` from the wall clock, None until it is set), so tests drive
//! it through whole days.

use std::collections::VecDeque;
use std::mem::Discriminant;

use nest_ui::clock::Local;
use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

use crate::settings::{Alarm, Settings, ALARMS};
use crate::timer::{step, Countdown, FIRST_MS};

/// The menu goes back to the timer after this long untouched.
pub const MENU_CLOSE_MS: u64 = 15_000;
/// An alert chimes again this often until it is dismissed.
pub const CHIME_EVERY_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The time, the next alarm, and a drum of `home_rows`.
    Home { at: usize },
    /// Choosing a timer's length.
    Set { ms: u64 },
    /// The timer, counting or paused.
    Running,
    /// The menu over the timer, which runs on behind it.
    Menu { at: usize },
    /// The alarms, then Add alarm (while there is room), then Back.
    Alarms { at: usize },
    /// One alarm: On/Off, Time, Delete, Back.
    Alarm { index: usize, at: usize },
    /// Setting an alarm's time, a new one's when `index` is None.
    AlarmTime { index: Option<usize>, field: Field, hour: u8, minute: u8, pm: bool },
}

/// The part of an alarm's time being set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Hour,
    Minute,
    AmPm,
}

/// A row of Home's drum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeRow {
    /// A recent timer, by its length in ms.
    Recent(u64),
    NewTimer,
    Alarms,
}

/// A row of the Alarms list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmRow {
    /// An alarm, by its place in the settings.
    Alarm(usize),
    Add,
    Back,
}

/// A row of one alarm's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmItem {
    OnOff,
    Time,
    Delete,
    Back,
}

impl AlarmItem {
    pub fn label(self, on: bool) -> &'static str {
        match (self, on) {
            (AlarmItem::OnOff, true) => "Turn off",
            (AlarmItem::OnOff, false) => "Turn on",
            (AlarmItem::Time, _) => "Time",
            (AlarmItem::Delete, _) => "Delete",
            (AlarmItem::Back, _) => "Back",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Resume,
    Restart,
    Cancel,
}

impl MenuItem {
    pub fn label(self) -> &'static str {
        match self {
            MenuItem::Resume => "Resume",
            MenuItem::Restart => "Restart",
            MenuItem::Cancel => "Cancel",
        }
    }
}

/// Something that wants seeing, shown over the screen until clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    TimerUp,
    /// An alarm, by its time of day in minutes.
    Alarm {
        minute: u16,
    },
}

/// How bright the screen should be. Never off: idle, the app is a desk
/// clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// Low, but readable at a glance: the clock face.
    Dim,
    /// The launcher's level.
    Normal,
}

/// What the app asks its front end to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Sound(Sound),
    /// Time is up, or an alarm rings.
    Chime,
}

pub struct App {
    pub screen: Screen,
    /// The timer, kept apart from the screens so several could come later.
    pub timer: Option<Countdown>,
    pub settings: Settings,
    /// What is due, oldest first, with when it became due; the first shows.
    pub alerts: VecDeque<(Alert, u64)>,
    /// The clock face is showing, dim.
    pub face: bool,
    /// When the click, still down, became a hold.
    pub held_ms: Option<u64>,
    pub quit: bool,
    /// Sounds and chimes to play, for the front end to take.
    pub out: Vec<Cue>,
    /// The settings changed, for the front end to keep.
    pub save: bool,
    /// How long untouched before the clock face: the launcher's screen-off.
    pub face_after_ms: u64,
    /// How long a minute of a timer is (shorter in the simulator's `--fast`).
    pub minute_ms: u64,
    gear: ListGear,
    /// The last input of any kind.
    touched_ms: u64,
    /// The click went down on the clock face: it only wakes the screen
    /// (its holds act as usual).
    waking: bool,
    /// What the click went down on: its click acts only there.
    pressed_on: Option<(bool, Discriminant<Screen>)>,
    /// When the alert showing last chimed.
    chimed_ms: u64,
    /// The local time last seen, to ring an alarm once, in its minute.
    last_local: Option<Local>,
}

impl App {
    pub const MENU: [MenuItem; 3] = [MenuItem::Resume, MenuItem::Restart, MenuItem::Cancel];
    pub const ALARM: [AlarmItem; 4] = [AlarmItem::OnOff, AlarmItem::Time, AlarmItem::Delete, AlarmItem::Back];

    pub fn new(settings: Settings, face_after_ms: u64, now_ms: u64) -> App {
        App {
            screen: Screen::Home { at: 0 },
            timer: None,
            settings,
            alerts: VecDeque::new(),
            face: false,
            held_ms: None,
            quit: false,
            out: Vec::new(),
            save: false,
            face_after_ms,
            minute_ms: 60_000,
            gear: ListGear::default(),
            touched_ms: now_ms,
            waking: false,
            pressed_on: None,
            chimed_ms: 0,
            last_local: None,
        }
    }

    pub fn home_rows(&self) -> Vec<HomeRow> {
        let mut rows: Vec<HomeRow> = self.settings.recents.iter().map(|&ms| HomeRow::Recent(ms)).collect();
        rows.extend([HomeRow::NewTimer, HomeRow::Alarms]);
        rows
    }

    /// The timer is there and not paused.
    pub fn counting(&self) -> bool {
        self.timer.is_some_and(|t| !t.is_paused())
    }

    /// Alarms' rows, then Add alarm while there is room, then Back.
    pub fn alarm_rows(&self) -> Vec<AlarmRow> {
        let mut rows: Vec<AlarmRow> = (0..self.settings.alarms.len()).map(AlarmRow::Alarm).collect();
        if self.settings.alarms.len() < ALARMS {
            rows.push(AlarmRow::Add);
        }
        rows.push(AlarmRow::Back);
        rows
    }

    /// The alarm that rings next after `local`, if one is on.
    pub fn next_alarm(&self, local: &Local) -> Option<Alarm> {
        let now = local.hour as u16 * 60 + local.minute as u16;
        let ahead = |a: &Alarm| (a.minute + 1440 - now - 1) % 1440;
        self.settings.alarms.iter().filter(|a| a.on).min_by_key(|a| ahead(a)).copied()
    }

    pub fn light(&self, _now_ms: u64) -> Light {
        if self.face {
            Light::Dim
        } else {
            Light::Normal
        }
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        self.touched_ms = now_ms;
        let woke = std::mem::take(&mut self.face);
        let showing = (!self.alerts.is_empty(), std::mem::discriminant(&self.screen));
        match ev {
            Event::Turn(n) => {
                if !woke && self.alerts.is_empty() {
                    self.turn(n);
                }
            }
            Event::Down => {
                self.waking = woke;
                self.pressed_on = Some(showing);
                self.gear.clear();
            }
            Event::Click => {
                if !self.waking && self.pressed_on == Some(showing) {
                    self.click(now_ms);
                }
            }
            Event::Hold => self.held_ms = Some(now_ms),
            Event::Up => {
                if self.held_ms.take().is_some() && self.alerts.is_empty() {
                    self.hold_released();
                }
            }
            Event::LongHold => self.quit = true,
        }
    }

    /// Time going by: the timer reaching zero, the menu closing itself,
    /// alerts chiming.
    pub fn tick(&mut self, now_ms: u64, local: Option<Local>) {
        if matches!(self.screen, Screen::Menu { .. }) && now_ms.saturating_sub(self.touched_ms) >= MENU_CLOSE_MS {
            self.screen = Screen::Running;
        }
        let up = self.timer.is_some_and(|t| t.is_done(now_ms));
        if up && !self.alerts.iter().any(|(a, _)| *a == Alert::TimerUp) {
            if matches!(self.screen, Screen::Menu { .. }) {
                self.screen = Screen::Running;
            }
            self.alert(Alert::TimerUp, now_ms);
        }
        if let (Some(was), Some(now)) = (self.last_local, local) {
            if (was.hour, was.minute) != (now.hour, now.minute) {
                let minute = now.hour as u16 * 60 + now.minute as u16;
                let due = self.settings.alarms.iter().position(|a| a.on && a.minute == minute);
                if let Some(i) = due {
                    self.settings.alarms[i].on = false;
                    self.save = true;
                    self.alert(Alert::Alarm { minute }, now_ms);
                }
            }
        }
        self.last_local = local;
        let idle = now_ms.saturating_sub(self.touched_ms) >= self.face_after_ms;
        if !self.face && idle && self.alerts.is_empty() && !self.counting() {
            self.face = true;
            self.gear.clear();
        }
        if !self.alerts.is_empty() && now_ms.saturating_sub(self.chimed_ms) >= CHIME_EVERY_MS {
            self.chimed_ms = now_ms;
            self.out.push(Cue::Chime);
        }
    }

    fn alert(&mut self, alert: Alert, now_ms: u64) {
        self.alerts.push_back((alert, now_ms));
        self.face = false;
        self.chimed_ms = now_ms;
        self.out.push(Cue::Chime);
    }

    /// Moves a list of `n` rows from `at`; the new place.
    fn list(&mut self, at: usize, n: usize, detents: i32) -> usize {
        let steps = self.gear.feed(detents);
        if steps == 0 {
            return at;
        }
        let to = (at as i64 + steps as i64).clamp(0, n as i64 - 1) as usize;
        self.out.push(Cue::Sound(if to == at { Sound::End } else { Sound::Tick }));
        to
    }

    fn turn(&mut self, detents: i32) {
        self.screen = match self.screen {
            Screen::Home { at } => Screen::Home { at: self.list(at, self.home_rows().len(), detents) },
            Screen::Set { ms } => {
                let to = step(ms, detents);
                self.out.push(Cue::Sound(if to == ms { Sound::End } else { Sound::Tick }));
                Screen::Set { ms: to }
            }
            Screen::Menu { at } => Screen::Menu { at: self.list(at, App::MENU.len(), detents) },
            Screen::Alarms { at } => Screen::Alarms { at: self.list(at, self.alarm_rows().len(), detents) },
            Screen::Alarm { index, at } => Screen::Alarm { index, at: self.list(at, App::ALARM.len(), detents) },
            Screen::AlarmTime { index, field, hour, minute, pm } => {
                let (hour, minute, pm) = match field {
                    Field::Hour => ((hour as i32 - 1 + detents).rem_euclid(12) as u8 + 1, minute, pm),
                    Field::Minute => (hour, (minute as i32 + detents).rem_euclid(60) as u8, pm),
                    Field::AmPm => (hour, minute, pm ^ (detents % 2 != 0)),
                };
                self.out.push(Cue::Sound(Sound::Tick));
                Screen::AlarmTime { index, field, hour, minute, pm }
            }
            other => other,
        };
    }

    fn click(&mut self, now_ms: u64) {
        if let Some((alert, _)) = self.alerts.pop_front() {
            if alert == Alert::TimerUp {
                self.timer = None;
                self.screen = Screen::Home { at: 0 };
            }
            self.chimed_ms = now_ms;
            return;
        }
        match self.screen {
            Screen::Home { at } => match self.home_rows()[at] {
                HomeRow::Recent(ms) => self.start(ms, now_ms),
                HomeRow::NewTimer => {
                    self.screen = Screen::Set { ms: self.settings.recents.first().copied().unwrap_or(FIRST_MS) }
                }
                HomeRow::Alarms => self.screen = Screen::Alarms { at: 0 },
            },
            Screen::Set { ms } => self.start(ms, now_ms),
            Screen::Running => {
                if let Some(t) = &mut self.timer {
                    if t.is_paused() {
                        t.resume(now_ms);
                    } else {
                        t.pause(now_ms);
                    }
                }
            }
            Screen::Menu { at } => self.choose(App::MENU[at], now_ms),
            Screen::Alarms { at } => {
                self.screen = match self.alarm_rows()[at] {
                    AlarmRow::Alarm(index) => Screen::Alarm { index, at: 0 },
                    AlarmRow::Add => {
                        Screen::AlarmTime { index: None, field: Field::Hour, hour: 7, minute: 0, pm: false }
                    }
                    AlarmRow::Back => self.home_on_alarms(),
                }
            }
            Screen::Alarm { index, at } => self.alarm_item(index, App::ALARM[at]),
            Screen::AlarmTime { index, field, hour, minute, pm } => {
                let next = match field {
                    Field::Hour => Some(Field::Minute),
                    Field::Minute => Some(Field::AmPm),
                    Field::AmPm => None,
                };
                self.screen = match next {
                    Some(field) => Screen::AlarmTime { index, field, hour, minute, pm },
                    None => self.set_alarm(index, (hour % 12 + if pm { 12 } else { 0 }) as u16 * 60 + minute as u16),
                };
            }
        }
    }

    /// Home, on its Alarms row.
    fn home_on_alarms(&self) -> Screen {
        Screen::Home { at: self.home_rows().len() - 1 }
    }

    fn alarm_item(&mut self, index: usize, item: AlarmItem) {
        let Some(alarm) = self.settings.alarms.get(index).copied() else {
            self.screen = Screen::Alarms { at: 0 };
            return;
        };
        self.screen = match item {
            AlarmItem::OnOff => {
                self.settings.alarms[index].on = !alarm.on;
                self.save = true;
                Screen::Alarm { index, at: 0 }
            }
            AlarmItem::Time => {
                let (h, minute) = ((alarm.minute / 60) as u8, (alarm.minute % 60) as u8);
                let hour = if h % 12 == 0 { 12 } else { h % 12 };
                Screen::AlarmTime { index: Some(index), field: Field::Hour, hour, minute, pm: h >= 12 }
            }
            AlarmItem::Delete => {
                self.settings.alarms.remove(index);
                self.save = true;
                Screen::Alarms { at: index.min(self.alarm_rows().len() - 1) }
            }
            AlarmItem::Back => Screen::Alarms { at: index },
        };
    }

    /// Sets alarm `index` (a new one when None) to `minute`, on: a one-off
    /// alarm that has rung is used again by giving it a time. The list on it.
    fn set_alarm(&mut self, index: Option<usize>, minute: u16) -> Screen {
        match index.and_then(|i| self.settings.alarms.get_mut(i)) {
            Some(a) => *a = Alarm { minute, on: true },
            None => self.settings.alarms.push(Alarm { minute, on: true }),
        }
        self.settings.tidy_alarms();
        self.save = true;
        let at = self.settings.alarms.iter().position(|a| a.minute == minute).unwrap_or(0);
        Screen::Alarms { at }
    }

    fn hold_released(&mut self) {
        self.gear.clear();
        self.screen = match self.screen {
            Screen::Set { .. } => Screen::Home { at: 0 },
            Screen::Running => Screen::Menu { at: 0 },
            Screen::Menu { .. } => Screen::Running,
            Screen::Alarms { .. } => self.home_on_alarms(),
            Screen::Alarm { index, .. } => Screen::Alarms { at: index },
            Screen::AlarmTime { index, field, hour, minute, pm } => match (field, index) {
                (Field::AmPm, _) => Screen::AlarmTime { index, field: Field::Minute, hour, minute, pm },
                (Field::Minute, _) => Screen::AlarmTime { index, field: Field::Hour, hour, minute, pm },
                (Field::Hour, Some(index)) => Screen::Alarm { index, at: 1 },
                (Field::Hour, None) => Screen::Alarms { at: self.settings.alarms.len() },
            },
            other => other,
        };
    }

    fn choose(&mut self, item: MenuItem, now_ms: u64) {
        match item {
            MenuItem::Resume => self.screen = Screen::Running,
            MenuItem::Restart => {
                if let Some(t) = self.timer {
                    self.timer = Some(Countdown::start(t.length_ms(), now_ms));
                }
                self.screen = Screen::Running;
            }
            MenuItem::Cancel => {
                self.timer = None;
                self.screen = Screen::Home { at: 0 };
            }
        }
    }

    /// A timer of `ms` (as Set shows it), counting.
    fn start(&mut self, ms: u64, now_ms: u64) {
        self.settings.used(ms);
        self.save = true;
        self.timer = Some(Countdown::start(ms * self.minute_ms / 60_000, now_ms));
        self.screen = Screen::Running;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::MIN_MS;

    fn app() -> App {
        App::new(Settings::default(), 60_000, 0)
    }

    fn with_recents(recents: &[u64]) -> App {
        App::new(Settings { recents: recents.to_vec(), ..Default::default() }, 60_000, 0)
    }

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

    /// `n` list steps.
    fn turn(a: &mut App, n: i32, t: u64) {
        a.handle(Event::Turn(n * nest_ui::input::LIST_DETENTS), t);
    }

    fn sounds(a: &mut App) -> Vec<Cue> {
        std::mem::take(&mut a.out)
    }

    #[test]
    fn home_opens_on_the_newest_recent_or_new_timer() {
        let a = app();
        assert_eq!(a.home_rows(), [HomeRow::NewTimer, HomeRow::Alarms]);
        assert_eq!(a.screen, Screen::Home { at: 0 });
        let a = with_recents(&[600_000, 180_000]);
        assert_eq!(a.screen, Screen::Home { at: 0 });
        assert_eq!(a.home_rows()[..2], [HomeRow::Recent(600_000), HomeRow::Recent(180_000)]);
    }

    #[test]
    fn a_recent_starts_at_once_and_moves_to_the_front() {
        let mut a = with_recents(&[600_000, 180_000]);
        turn(&mut a, 1, 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Running);
        assert_eq!(a.timer.unwrap().length_ms(), 180_000);
        assert!(a.counting());
        assert_eq!(a.settings.recents, [180_000, 600_000]);
        assert!(a.save);
    }

    #[test]
    fn set_starts_from_the_last_length() {
        let mut a = app();
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Set { ms: FIRST_MS });
        let mut a = with_recents(&[90_000]);
        turn(&mut a, 1, 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Set { ms: 90_000 });
        sounds(&mut a);
        a.handle(Event::Turn(2), 0);
        assert_eq!(a.screen, Screen::Set { ms: step(90_000, 2) }, "a step a detent");
        assert_eq!(sounds(&mut a), [Cue::Sound(Sound::Tick)]);
        click(&mut a, 0);
        assert_eq!((a.screen, a.timer.unwrap().length_ms()), (Screen::Running, 120_000));
        assert_eq!(a.settings.recents, [120_000, 90_000]);
    }

    #[test]
    fn set_stops_with_end_and_a_hold_goes_back_home() {
        let mut a = app();
        click(&mut a, 0);
        a.screen = Screen::Set { ms: MIN_MS };
        a.handle(Event::Turn(-1), 0);
        assert_eq!((a.screen, sounds(&mut a)), (Screen::Set { ms: MIN_MS }, vec![Cue::Sound(Sound::End)]));
        hold(&mut a, 0);
        assert_eq!((a.screen, a.timer), (Screen::Home { at: 0 }, None));
    }

    #[test]
    fn turning_does_nothing_while_running() {
        let mut a = with_recents(&[600_000]);
        click(&mut a, 0);
        sounds(&mut a);
        a.handle(Event::Turn(10), 1_000);
        assert_eq!(a.screen, Screen::Running);
        assert_eq!(a.timer.unwrap().left_ms(1_000), 599_000);
        assert!(a.out.is_empty());
    }

    #[test]
    fn click_pauses_and_resumes() {
        let mut a = with_recents(&[600_000]);
        click(&mut a, 0);
        click(&mut a, 10_000);
        assert!(a.timer.unwrap().is_paused() && !a.counting());
        click(&mut a, 20_000);
        assert!(a.counting());
        assert_eq!(a.timer.unwrap().left_ms(20_000), 590_000);
    }

    #[test]
    fn menu_resume_restart_and_cancel() {
        let mut a = with_recents(&[600_000]);
        click(&mut a, 0);
        hold(&mut a, 10_000);
        assert_eq!(a.screen, Screen::Menu { at: 0 });
        click(&mut a, 12_000);
        assert_eq!(a.screen, Screen::Running, "Resume");
        hold(&mut a, 20_000);
        turn(&mut a, 1, 21_100);
        click(&mut a, 21_200);
        assert_eq!((a.screen, a.timer.unwrap().left_ms(21_200)), (Screen::Running, 600_000), "Restart");
        hold(&mut a, 30_000);
        turn(&mut a, 2, 31_100);
        click(&mut a, 31_200);
        assert_eq!((a.screen, a.timer), (Screen::Home { at: 0 }, None), "Cancel");
        hold(&mut a, 40_000);
        assert_eq!(a.screen, Screen::Home { at: 0 }, "a hold on Home does nothing");
    }

    #[test]
    fn menu_goes_back_on_a_hold_and_closes_itself_after_15_s() {
        let mut a = with_recents(&[600_000]);
        click(&mut a, 0);
        hold(&mut a, 1_000);
        hold(&mut a, 3_000);
        assert_eq!(a.screen, Screen::Running);
        hold(&mut a, 5_000);
        a.tick(5_000 + MENU_CLOSE_MS - 1, None);
        assert_eq!(a.screen, Screen::Menu { at: 0 });
        a.tick(6_000 + MENU_CLOSE_MS, None);
        assert_eq!(a.screen, Screen::Running);
    }

    #[test]
    fn timer_up_alerts_and_chimes_every_minute_until_dismissed() {
        let mut a = with_recents(&[5_000]);
        click(&mut a, 0);
        sounds(&mut a);
        a.tick(4_999, None);
        assert!(a.alerts.is_empty());
        a.tick(5_000, None);
        assert_eq!(a.alerts.front(), Some(&(Alert::TimerUp, 5_000)));
        assert_eq!(sounds(&mut a), [Cue::Chime]);
        a.tick(64_999, None);
        assert!(a.out.is_empty());
        a.tick(65_000, None);
        a.tick(125_000, None);
        assert_eq!(sounds(&mut a), [Cue::Chime, Cue::Chime]);
        assert_eq!(a.timer.unwrap().over_ms(125_000), 120_000);
        a.handle(Event::Turn(4), 130_000);
        assert_eq!(a.alerts.len(), 1, "a turn does not dismiss");
        click(&mut a, 130_000);
        assert!(a.alerts.is_empty());
        assert_eq!((a.screen, a.timer), (Screen::Home { at: 0 }, None));
        a.tick(300_000, None);
        assert!(a.out.is_empty(), "no chime once dismissed");
    }

    #[test]
    fn timer_up_closes_the_menu() {
        let mut a = with_recents(&[5_000]);
        click(&mut a, 0);
        hold(&mut a, 1_000);
        a.tick(5_000, None);
        assert_eq!((a.screen, a.alerts.len()), (Screen::Running, 1));
    }

    #[test]
    fn a_click_begun_before_an_alert_does_not_dismiss_it() {
        let mut a = with_recents(&[5_000]);
        click(&mut a, 0);
        a.handle(Event::Down, 4_900);
        a.tick(5_000, None);
        a.handle(Event::Up, 5_050);
        a.handle(Event::Click, 5_050);
        assert_eq!(a.alerts.len(), 1);
    }

    #[test]
    fn fast_minutes_shorten_timers_only() {
        let mut a = with_recents(&[600_000]);
        a.minute_ms = 1_000;
        click(&mut a, 0);
        assert_eq!(a.timer.unwrap().length_ms(), 10_000);
        assert_eq!(a.settings.recents, [600_000]);
    }

    fn at(h: u8, m: u8) -> Option<Local> {
        Some(Local { year: 2026, month: 12, day: 7, weekday: 1, hour: h, minute: m, second: 0 })
    }

    fn with_alarms(alarms: &[(u16, bool)]) -> App {
        let alarms = alarms.iter().map(|&(minute, on)| Alarm { minute, on }).collect();
        App::new(Settings { alarms, ..Default::default() }, 60_000, 0)
    }

    const HALF_TWELVE: u16 = 12 * 60 + 30;

    #[test]
    fn an_alarm_rings_in_its_minute_and_turns_off() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        a.tick(1_000, at(12, 29));
        assert!(a.alerts.is_empty());
        a.tick(2_000, at(12, 30));
        assert_eq!(a.alerts.front(), Some(&(Alert::Alarm { minute: HALF_TWELVE }, 2_000)));
        assert!(!a.settings.alarms[0].on && a.save);
        assert_eq!(sounds(&mut a), [Cue::Chime]);
        a.tick(3_000, at(12, 30));
        assert_eq!(a.alerts.len(), 1, "once");
    }

    #[test]
    fn nothing_rings_until_the_clock_is_set() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        for t in 0..5 {
            a.tick(t * 1_000, None);
        }
        a.tick(6_000, at(12, 30));
        assert!(a.alerts.is_empty(), "the first time known only starts the count");
        a.tick(70_000, at(12, 31));
        assert!(a.alerts.is_empty());
        assert!(a.settings.alarms[0].on, "it waits for tomorrow");
    }

    #[test]
    fn alerts_queue_one_after_another() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        a.settings.recents = vec![60_000];
        a.tick(0, at(12, 29));
        click(&mut a, 0);
        a.tick(60_000, at(12, 30));
        assert_eq!(a.alerts.len(), 2, "{:?}", a.alerts);
        click(&mut a, 61_000);
        assert_eq!(a.alerts.len(), 1);
        click(&mut a, 62_000);
        assert!(a.alerts.is_empty());
        assert_eq!((a.screen, a.timer), (Screen::Home { at: 0 }, None));
    }

    #[test]
    fn an_alarm_over_a_running_timer_goes_back_to_it() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        a.settings.recents = vec![600_000];
        a.tick(0, at(12, 29));
        click(&mut a, 0);
        a.tick(30_000, at(12, 30));
        click(&mut a, 31_000);
        assert_eq!(a.screen, Screen::Running);
        assert!(a.counting(), "the timer ran on behind it");
    }

    #[test]
    fn alarms_across_daylight_saving() {
        let mut a = with_alarms(&[(2 * 60 + 30, true), (60 + 30, true)]);
        // Spring forward: 1:59 then 3:00.
        a.tick(0, at(1, 59));
        a.tick(60_000, at(3, 0));
        assert!(a.alerts.is_empty());
        assert!(a.settings.alarms.iter().all(|x| x.on));
        // Fall back: 1:29, 1:30 rings; 1:59, back to 1:00, 1:30 again does not.
        a.tick(120_000, at(1, 29));
        a.tick(180_000, at(1, 30));
        assert_eq!(a.alerts.len(), 1);
        click(&mut a, 181_000);
        a.tick(240_000, at(1, 59));
        a.tick(300_000, at(1, 0));
        a.tick(360_000, at(1, 30));
        assert!(a.alerts.is_empty());
    }

    #[test]
    fn alarm_list_add_edit_delete() {
        let mut a = app();
        turn(&mut a, 1, 0);
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Alarms { at: 0 }, "Add alarm first when there are none");
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::AlarmTime { index: None, field: Field::Hour, hour: 7, minute: 0, pm: false });
        a.handle(Event::Turn(5), 0);
        click(&mut a, 0);
        a.handle(Event::Turn(30), 0);
        click(&mut a, 0);
        a.handle(Event::Turn(1), 0);
        assert!(matches!(a.screen, Screen::AlarmTime { field: Field::AmPm, hour: 12, minute: 30, pm: true, .. }));
        click(&mut a, 0);
        assert_eq!(a.settings.alarms, [Alarm { minute: HALF_TWELVE, on: true }]);
        assert!(a.save);
        assert_eq!(a.screen, Screen::Alarms { at: 0 });
        // Off, then a new time turns it on again, then delete.
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Alarm { index: 0, at: 0 });
        click(&mut a, 0);
        assert!(!a.settings.alarms[0].on);
        turn(&mut a, 1, 0);
        click(&mut a, 0);
        assert!(matches!(a.screen, Screen::AlarmTime { index: Some(0), hour: 12, minute: 30, pm: true, .. }));
        a.handle(Event::Turn(-5), 0);
        for t in 0..3 {
            click(&mut a, t);
        }
        assert_eq!(a.settings.alarms, [Alarm { minute: 19 * 60 + 30, on: true }], "12 PM back five hours is 7 PM, on");
        click(&mut a, 0);
        turn(&mut a, 2, 0);
        click(&mut a, 0);
        assert!(a.settings.alarms.is_empty());
        assert_eq!(a.screen, Screen::Alarms { at: 0 });
    }

    #[test]
    fn the_add_row_goes_at_six_alarms() {
        let mut a = with_alarms(&[(60, true), (120, true), (180, true), (240, true), (300, true), (360, true)]);
        a.screen = Screen::Alarms { at: 0 };
        turn(&mut a, 10, 0);
        assert_eq!(a.screen, Screen::Alarms { at: 6 }, "six alarms then Back");
        click(&mut a, 0);
        assert_eq!(a.screen, Screen::Home { at: 1 }, "back to the Alarms row");
    }

    #[test]
    fn holds_back_out_of_the_alarm_screens() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        a.screen = Screen::AlarmTime { index: Some(0), field: Field::Minute, hour: 12, minute: 30, pm: true };
        hold(&mut a, 0);
        assert!(matches!(a.screen, Screen::AlarmTime { field: Field::Hour, .. }));
        hold(&mut a, 2_000);
        assert_eq!(a.screen, Screen::Alarm { index: 0, at: 1 });
        hold(&mut a, 4_000);
        assert_eq!(a.screen, Screen::Alarms { at: 0 });
        hold(&mut a, 6_000);
        assert_eq!(a.screen, Screen::Home { at: 1 });
        assert_eq!(a.settings.alarms[0].minute, HALF_TWELVE, "nothing changed");
    }

    #[test]
    fn the_face_comes_after_screen_off_and_not_while_counting() {
        let mut a = App::new(Settings { recents: vec![600_000], ..Default::default() }, 30_000, 0);
        a.tick(29_999, None);
        assert_eq!((a.face, a.light(29_999)), (false, Light::Normal));
        a.tick(30_000, None);
        assert_eq!((a.face, a.light(30_000)), (true, Light::Dim));
        a.handle(Event::Turn(1), 40_000);
        click(&mut a, 40_000);
        assert!(a.counting());
        a.tick(500_000, None);
        assert!(!a.face, "never while counting");
        click(&mut a, 500_000);
        a.tick(529_999, None);
        assert!(!a.face);
        a.tick(530_000, None);
        assert!(a.face, "paused, it goes to the face");
        a.tick(1_000_000, None);
        assert!(a.face && a.alerts.is_empty());
    }

    #[test]
    fn an_alert_lights_the_face_up() {
        let mut a = with_alarms(&[(HALF_TWELVE, true)]);
        a.tick(0, at(12, 29));
        a.tick(60_000, at(12, 29));
        assert!(a.face);
        a.tick(70_000, at(12, 30));
        assert_eq!((a.face, a.light(70_000)), (false, Light::Normal));
        a.tick(1_000_000, at(12, 45));
        assert!(!a.face, "not while an alert shows");
    }

    #[test]
    fn the_first_input_on_the_face_only_wakes() {
        let mut a = with_recents(&[600_000]);
        a.tick(60_000, None);
        assert!(a.face);
        sounds(&mut a);
        turn(&mut a, 1, 61_000);
        assert_eq!((a.face, a.screen), (false, Screen::Home { at: 0 }));
        assert!(a.out.is_empty());
        a.tick(200_000, None);
        click(&mut a, 200_000);
        assert_eq!((a.face, a.screen, a.timer), (false, Screen::Home { at: 0 }, None));
        a.tick(400_000, None);
        long_hold(&mut a, 400_000);
        assert!(a.quit, "a hold still builds from the face");
    }

    #[test]
    fn the_next_alarm_is_the_soonest_on_wrapping_past_midnight() {
        let a = with_alarms(&[(7 * 60, true), (HALF_TWELVE, true), (22 * 60, false)]);
        assert_eq!(a.next_alarm(&at(8, 0).unwrap()).map(|x| x.minute), Some(HALF_TWELVE));
        assert_eq!(a.next_alarm(&at(12, 30).unwrap()).map(|x| x.minute), Some(7 * 60), "its own minute is past");
        assert_eq!(a.next_alarm(&at(23, 0).unwrap()).map(|x| x.minute), Some(7 * 60));
        assert_eq!(app().next_alarm(&at(8, 0).unwrap()), None);
    }

    #[test]
    fn long_hold_quits_from_every_screen() {
        let screens = [
            Screen::Home { at: 0 },
            Screen::Set { ms: FIRST_MS },
            Screen::Running,
            Screen::Menu { at: 1 },
            Screen::Alarms { at: 0 },
        ];
        for s in screens {
            let mut a = with_recents(&[600_000]);
            click(&mut a, 0);
            a.screen = s;
            long_hold(&mut a, 1_000);
            assert!(a.quit, "{s:?}");
        }
        let mut a = with_recents(&[5_000]);
        click(&mut a, 0);
        a.tick(5_000, None);
        long_hold(&mut a, 6_000);
        assert!(a.quit, "from an alert");
    }
}

//! What the screen shows and how the ring and click move through it, apart
//! from Q-SYS and the display so it can be tested on its own.
//!
//! One component per screen, of two layouts:
//!
//! - **Volume**, for a gain component: the ring sets the gain as it turns,
//!   one percent of its range a detent, shown as 0-100% (while muted, it
//!   first unmutes), a click toggles its mute, and a hold
//!   opens the list of components. Its bypass and invert are not shown.
//! - **Selector**, for a component whose one control is a combo box: the
//!   ring scrolls its choices at once, a click sends the one shown, and
//!   EDIT_TIMEOUT_MS without input goes back to the current one; a hold
//!   opens the list of components.
//! - **Controls**, for any other. A toggle named "Mute" beside a dial (the
//!   one named "Level" if there are several) folds into it: the dial shows
//!   as a level in percent, red when muted, and once a click has opened it
//!   the ring sets the level (first unmuting), a click toggles the mute, and
//!   a hold or EDIT_TIMEOUT_MS closes it. Otherwise: the ring moves between its controls and,
//!   after the last, a "Components" stop (wrapping); a click acts on the
//!   control (a toggle flips, a button fires, a dial, number or picker opens
//!   for editing) or, on the stop, opens the list of components; a hold also
//!   opens the list, except on a momentary button.
//!
//! While editing, the ring changes the value (a dial's is sent as it turns;
//! a picker's when the click picks it) and a click or hold closes it, as
//! does EDIT_TIMEOUT_MS without input (a picker's choice is then dropped).
//! A momentary button is on while the click is down, and its release is
//! always sent. The list of components ("Controls" on screen): the ring
//! moves and a click opens one. A trigger flashes for FLASH_MS when fired.
//!
//! The list of components ends with **Settings**: a list of its own (the
//! ring moves, a click acts) with the helper text switch, the idle delay,
//! the clock's format, the Network page and a way back to the list; a hold
//! there also goes back to the list.
//!
//! After the idle delay without input the screen goes **idle**, showing the
//! time; the first input after that only wakes it, back where it was.
//!
//! Controls the Core reports Invisible or Disabled are not shown, and a
//! component whose `bypass` is on is left out altogether, for as long as
//! that lasts.

use crate::qrc::{pick_for, Change, Component, Control, Discovered, Kind, Widget};
use serde_json::{json, Value};

use crate::input::Event;

/// Editing ends after this long without a turn or a click, so the next
/// person to turn the ring does not change a value unawares.
pub const EDIT_TIMEOUT_MS: u64 = 5000;
/// How long the Controls list's bounce at an end lasts.
pub const BUMP_MS: u64 = 260;

/// How long a fired trigger shows as pressed.
pub const FLASH_MS: u64 = 400;

/// The component type Q-SYS gives a Gain.
pub const GAIN: &str = "gain";

pub struct Item {
    pub control: Control,
    pub widget: Widget,
    /// The design's Legend when it gives one, else the control's name
    /// made readable (pretty_name).
    pub label: String,
    pub invisible: bool,
    pub disabled: bool,
    /// For a dial: the item index of the Mute folded into it.
    pub mute: Option<usize>,
    /// A Mute folded into a dial: followed, but not a stop of its own.
    pub folded: bool,
}

impl Item {
    fn new(control: Control, widget: Widget) -> Item {
        Item {
            label: control.name.clone(),
            control,
            widget,
            invisible: false,
            disabled: false,
            mute: None,
            folded: false,
        }
    }

    fn named(mut self, siblings: &[&str]) -> Item {
        self.label = pretty_name(&self.control.name, siblings);
        self
    }

    pub fn shown(&self) -> bool {
        !self.invisible && !self.disabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    Controls,
    /// Indexes into the screen's items.
    Volume {
        gain: usize,
        mute: Option<usize>,
    },
    /// The index of the one item, a picker.
    Selector {
        item: usize,
    },
}

pub struct Screen {
    pub component: Component,
    pub title: String,
    pub items: Vec<Item>,
    pub layout: Layout,
    /// Whether the component has a `bypass` control (followed, not shown).
    pub has_bypass: bool,
    pub bypassed: bool,
}

impl Screen {
    pub fn shown(&self) -> bool {
        !self.bypassed
            && match self.layout {
                Layout::Volume { gain, .. } => self.items[gain].shown(),
                Layout::Selector { item } => self.items[item].shown(),
                Layout::Controls => self.items.iter().any(|i| i.shown() && !i.folded),
            }
    }

    /// Whether the dial at `item` has a Mute folded in, and it is on.
    pub fn level_muted(&self, item: usize) -> bool {
        self.items.get(item).and_then(|i| i.mute).is_some_and(|m| self.items[m].control.is_on())
    }

    /// Where the ring stops on a Controls screen: each shown control's
    /// index, then items.len() for the Components stop. A Selector's one
    /// stop is its item.
    pub fn stops(&self) -> Vec<usize> {
        if let Layout::Selector { item } = self.layout {
            return vec![item];
        }
        let mut stops: Vec<usize> =
            (0..self.items.len()).filter(|&i| self.items[i].shown() && !self.items[i].folded).collect();
        stops.push(self.items.len());
        stops
    }

    pub fn muted(&self) -> bool {
        match self.layout {
            Layout::Volume { mute: Some(m), .. } => self.items[m].control.is_on(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Browse,
    /// Editing the focused control; for a picker, `choice` is the one shown.
    Edit {
        choice: usize,
    },
    /// The list of components, with the one shown (SETTINGS for the
    /// Settings entry at its end).
    Menu {
        focus: usize,
    },
    /// The Settings list, with the row shown (an index into settings_rows).
    Settings {
        focus: usize,
    },
    /// The network information page.
    Network,
}

pub use nest_ui::Sound;

/// The Settings entry's place in Mode::Menu.
pub const SETTINGS: usize = usize::MAX;

/// The rows of the Settings list, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsRow {
    Hints,
    Idle,
    ScreenOff,
    Brightness,
    Sounds,
    Clock,
    Core,
    Network,
    Back,
}

pub const SETTINGS_ROWS: [SettingsRow; 9] = [
    SettingsRow::Hints,
    SettingsRow::Idle,
    SettingsRow::ScreenOff,
    SettingsRow::Brightness,
    SettingsRow::Sounds,
    SettingsRow::Clock,
    SettingsRow::Core,
    SettingsRow::Network,
    SettingsRow::Back,
];

/// The idle delays a click on the Idle row steps through, in seconds; None
/// is never.
pub const IDLE_CHOICES: [Option<u64>; 4] = [Some(30), Some(60), Some(300), None];
/// The delays before the backlight goes off a click on the Screen off row
/// steps through, in seconds; None is never.
pub const SCREEN_OFF_CHOICES: [Option<u64>; 4] = [Some(60), Some(300), Some(900), None];
/// The brightnesses a click on the Brightness row steps through, in percent.
pub const BRIGHTNESS_CHOICES: [u32; 4] = [25, 50, 75, 100];
/// The home screen's backlight, as a part of the chosen brightness.
pub const HOME_DIM: f32 = 1.0 / 3.0;

/// What the user chose in Settings, kept by the caller between runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Whether the small "Click to ..." hints are shown.
    pub hints: bool,
    /// Seconds without input before the home screen; None for never.
    pub idle_s: Option<u64>,
    /// A 24-hour clock rather than 12-hour.
    pub clock24: bool,
    /// Seconds without input before the backlight goes off; None for never.
    pub screen_off_s: Option<u64>,
    /// The backlight in use, in percent of its full brightness.
    pub brightness: u32,
    /// Ticks for the ring and click (Sound).
    pub sounds: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hints: true,
            idle_s: Some(60),
            clock24: false,
            screen_off_s: Some(300),
            brightness: 100,
            sounds: true,
        }
    }
}

impl Settings {
    /// From the JSON `to_json` wrote; missing or odd fields keep their
    /// defaults.
    pub fn from_json(v: &Value) -> Settings {
        let mut s = Settings::default();
        if let Some(h) = v.get("hints").and_then(Value::as_bool) {
            s.hints = h;
        }
        match v.get("idle_s") {
            Some(Value::Null) => s.idle_s = None,
            Some(n) => s.idle_s = n.as_u64().filter(|&n| n > 0).or(s.idle_s),
            None => {}
        }
        if let Some(c) = v.get("clock24").and_then(Value::as_bool) {
            s.clock24 = c;
        }
        match v.get("screen_off_s") {
            Some(Value::Null) => s.screen_off_s = None,
            Some(n) => s.screen_off_s = n.as_u64().filter(|&n| n > 0).or(s.screen_off_s),
            None => {}
        }
        if let Some(b) = v.get("brightness").and_then(Value::as_u64).filter(|b| (1..=100).contains(b)) {
            s.brightness = b as u32;
        }
        if let Some(on) = v.get("sounds").and_then(Value::as_bool) {
            s.sounds = on;
        }
        s
    }

    pub fn to_json(&self) -> Value {
        json!({"hints": self.hints, "idle_s": self.idle_s, "clock24": self.clock24,
               "screen_off_s": self.screen_off_s, "brightness": self.brightness,
               "sounds": self.sounds})
    }

    /// The idle delay after this one, round IDLE_CHOICES.
    fn next_idle(&self) -> Option<u64> {
        let at = IDLE_CHOICES.iter().position(|&c| c == self.idle_s).unwrap_or(0);
        IDLE_CHOICES[(at + 1) % IDLE_CHOICES.len()]
    }

    /// The screen-off delay after this one, round SCREEN_OFF_CHOICES.
    fn next_screen_off(&self) -> Option<u64> {
        let at = SCREEN_OFF_CHOICES.iter().position(|&c| c == self.screen_off_s).unwrap_or(0);
        SCREEN_OFF_CHOICES[(at + 1) % SCREEN_OFF_CHOICES.len()]
    }

    /// The brightness after this one, round BRIGHTNESS_CHOICES.
    fn next_brightness(&self) -> u32 {
        let at = BRIGHTNESS_CHOICES.iter().position(|&c| c == self.brightness).unwrap_or(BRIGHTNESS_CHOICES.len() - 1);
        BRIGHTNESS_CHOICES[(at + 1) % BRIGHTNESS_CHOICES.len()]
    }

    /// Whether the backlight is off after `quiet_ms` without input.
    pub fn screen_off(&self, quiet_ms: u64) -> bool {
        self.screen_off_s.is_some_and(|s| quiet_ms >= s * 1000)
    }
}

/// The time to show when idle, from the caller's clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clock {
    pub hour: u32,
    pub minute: u32,
    /// The date, written out ("Thursday 13 November").
    pub date: String,
}

/// A control's name for the screen when the design gives no Legend:
/// words split at dots and underscores, capitalised ("LED" for led), and
/// an index dropped when no other control in the component shares the
/// name before it ("toggle.1" is "Toggle", unless there is a "toggle.2").
pub fn pretty_name(name: &str, siblings: &[&str]) -> String {
    let base = match name.rsplit_once('.') {
        Some((b, i)) if !i.is_empty() && i.bytes().all(|c| c.is_ascii_digit()) => Some((b, i)),
        _ => None,
    };
    let (stem, index) = match base {
        Some((b, i)) => {
            let shared = siblings.iter().filter(|s| s.rsplit_once('.').is_some_and(|(sb, _)| sb == b)).count() > 1;
            (b, shared.then_some(i))
        }
        None => (name, None),
    };
    let mut words: Vec<String> = stem
        .split(['.', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| match w.to_ascii_lowercase().as_str() {
            "led" => "LED".to_owned(),
            "text" if stem.contains("display") => String::new(),
            _ => {
                let mut c = w.chars();
                c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
            }
        })
        .filter(|w| !w.is_empty())
        .collect();
    if let Some(i) = index {
        words.push(i.to_owned());
    }
    if words.is_empty() {
        name.to_owned()
    } else {
        words.join(" ")
    }
}

/// A value to send to the Core.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub component: String,
    pub control: String,
    pub value: Value,
}

pub struct App {
    pub screens: Vec<Screen>,
    pub screen: usize,
    /// An index into the screen's items, or items.len() for the Components
    /// stop (Controls screens only).
    pub focus: usize,
    pub mode: Mode,
    /// The momentary button the click holds on: (component, control).
    pub pressed: Option<(String, String)>,
    /// When the last input came, in the caller's milliseconds.
    pub last_input_ms: u64,
    /// A trigger just fired: (component, control, until when).
    pub flash: Option<(String, String, u64)>,
    pub settings: Settings,
    /// What the Network page shows, as (label, value), from the caller.
    pub network: Vec<(String, String)>,
    /// The Core's name, when it was found rather than configured: Settings
    /// then has a row to choose another.
    pub core: Option<String>,
    /// That row was clicked: the runner opens the list.
    pub choose_core: bool,
    /// Showing the home screen after the idle delay.
    pub idle: bool,
    /// Idle because the screen went off, with no home screen before it: what
    /// was shown stays, as the backlight takes a while to fade.
    pub dark: bool,
    /// While a hold that began on the Controls list goes on: when it began
    /// counting (its Hold), and how far it is to leaving (0 to 1).
    pub exit_hold: Option<(u64, f32)>,
    /// A long hold on the Controls list asked to leave the surface.
    pub quit: bool,
    /// Whether the front end drives the backlight. Not while nlclient runs
    /// behind the surface (its hand-over relights it): Brightness and Screen
    /// off are then hidden, and the screen never counts as off.
    pub owns_backlight: bool,
    /// Sounds for the front end to play, taken with take_sounds.
    sounds: Vec<Sound>,
    /// A turn past an end of the Controls list: its direction (-1 left, 1
    /// right) and when, for the list's bounce.
    pub bump: Option<(i32, u64)>,
    /// The time, kept current by the caller.
    pub clock: Clock,
    /// The click that woke the screen, still to be let go: its release and
    /// click are not acted on.
    waking: bool,
}

/// The title of a component's screen: its Code Name without the prefix,
/// underscores as spaces.
pub fn title(name: &str, prefix: &str) -> String {
    let rest = if crate::qrc::has_prefix(name, prefix) { &name[prefix.len()..] } else { name };
    let t = rest.replace('_', " ").trim().to_owned();
    if t.is_empty() {
        name.to_owned()
    } else {
        t
    }
}

/// A round step near a hundredth of the range: 1, 2 or 5 times a power of ten.
fn nice_step(span: f64) -> f64 {
    let raw = span / 100.0;
    if raw.is_nan() || raw <= 0.0 || raw.is_infinite() {
        return 1.0;
    }
    let e = 10f64.powf(raw.log10().floor());
    let m = raw / e;
    let n = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    n * e
}

/// How far one detent moves a number.
pub fn step(c: &Control) -> f64 {
    let integer = c.type_name.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("integer"));
    let s = c.range().map_or(1.0, |(lo, hi)| nice_step(hi - lo));
    if integer {
        s.max(1.0).round()
    } else {
        s
    }
}

fn wrap(i: usize, by: i32, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (i as i64 + by as i64).rem_euclid(n as i64) as usize
}

/// Turns a number n detents, on its steps and inside its range; returns
/// the value to send.
fn turn_number(c: &mut Control, n: i32) -> Value {
    let s = step(c);
    let now = c.value.as_f64().unwrap_or(0.0);
    let mut v = ((now + n as f64 * s) / s).round() * s;
    if let Some((lo, hi)) = c.range() {
        v = v.clamp(lo, hi);
    }
    // Clean off float noise from the rounding (0.30000000000000004).
    let v = json!((v * 1e6).round() / 1e6);
    c.value = v.clone();
    c.string = None;
    v
}

/// A gain's level as a whole percentage of its range (what Q-SYS calls
/// its Position, which for a gain runs evenly in dB).
pub fn percent(c: &Control) -> Option<i64> {
    let (lo, hi) = c.range()?;
    let v = c.value.as_f64()?;
    Some((((v - lo) / (hi - lo)) * 100.0).round().clamp(0.0, 100.0) as i64)
}

/// Turns a gain n percent of its range, on whole percents; returns the
/// value to send.
fn turn_percent(c: &mut Control, n: i32) -> Value {
    let Some((lo, hi)) = c.range() else { return turn_number(c, n) };
    let pct = (percent(c).unwrap_or(0) + n as i64).clamp(0, 100);
    let v = json!(((lo + (hi - lo) * pct as f64 / 100.0) * 1e6).round() / 1e6);
    c.value = v.clone();
    c.string = None;
    v
}

fn is_bypass(c: &Control) -> bool {
    c.name == "bypass" && c.kind == Kind::Boolean
}

fn screen_of(d: Discovered, prefix: &str) -> Option<Screen> {
    let title = title(&d.component.name, prefix);
    let bypass = d.controls.iter().find(|c| is_bypass(c));
    let (has_bypass, bypassed) = (bypass.is_some(), bypass.is_some_and(Control::is_on));
    let mut gain = None;
    let mut mute = None;
    let mut items = Vec::new();
    let names: Vec<String> = d.controls.iter().map(|c| c.name.clone()).collect();
    let siblings: Vec<&str> = names.iter().map(String::as_str).collect();
    for control in d.controls.into_iter().filter(|c| !is_bypass(c)) {
        let (widget, _) = pick_for(&d.component, &control);
        if widget == Widget::Hidden {
            continue;
        }
        match (control.name.as_str(), &widget) {
            ("gain", Widget::Dial { .. }) => gain = Some(items.len()),
            ("mute", Widget::Toggle) => mute = Some(items.len()),
            _ => {}
        }
        items.push(Item::new(control, widget).named(&siblings));
    }
    let layout = match (d.component.kind.as_deref(), gain) {
        (Some(GAIN), Some(gain)) => {
            // Only the gain and its mute: the volume knob.
            let keep = |i: usize| i == gain || Some(i) == mute;
            let mut kept = Vec::new();
            let (mut g, mut m) = (0, None);
            for (i, item) in items.into_iter().enumerate().filter(|(i, _)| keep(*i)) {
                if i == gain {
                    g = kept.len();
                } else {
                    m = Some(kept.len());
                }
                kept.push(item);
            }
            items = kept;
            Layout::Volume { gain: g, mute: m }
        }
        _ if items.len() == 1 && matches!(items[0].widget, Widget::Picker { .. }) => Layout::Selector { item: 0 },
        _ => {
            fold_mute(&mut items);
            Layout::Controls
        }
    };
    (!items.is_empty()).then_some(Screen { component: d.component, title, items, layout, has_bypass, bypassed })
}

/// Folds a toggle named "Mute" into a dial beside it: the one named
/// "Level" if there is one, else the first.
fn fold_mute(items: &mut [Item]) {
    let named = |i: &Item, n: &str| i.control.name.eq_ignore_ascii_case(n);
    let Some(m) = items.iter().position(|i| named(i, "mute") && i.widget == Widget::Toggle) else { return };
    let dials: Vec<usize> = (0..items.len()).filter(|&i| matches!(items[i].widget, Widget::Dial { .. })).collect();
    let Some(&d) = dials.iter().find(|&&i| named(&items[i], "level")).or(dials.first()) else { return };
    items[d].mute = Some(m);
    items[m].folded = true;
}

impl App {
    pub fn new(found: Vec<Discovered>, prefix: &str) -> App {
        let screens = found.into_iter().filter_map(|d| screen_of(d, prefix)).collect();
        let mut app = App {
            screens,
            screen: 0,
            focus: 0,
            mode: Mode::Browse,
            pressed: None,
            last_input_ms: 0,
            flash: None,
            settings: Settings::default(),
            network: Vec::new(),
            core: None,
            choose_core: false,
            idle: false,
            dark: false,
            exit_hold: None,
            quit: false,
            owns_backlight: true,
            sounds: Vec::new(),
            bump: None,
            clock: Clock::default(),
            waking: false,
        };
        app.settle();
        app
    }

    /// Whether the press going on only wakes the screen.
    pub fn set_waking(&mut self, waking: bool) {
        self.waking = waking;
    }

    /// The screen shown, if any component is shown.
    pub fn current(&self) -> Option<&Screen> {
        self.screens.get(self.screen).filter(|s| s.shown())
    }

    /// The focused control; None on the Components stop or a Volume screen.
    pub fn focused(&self) -> Option<&Item> {
        let s = self.current()?;
        match s.layout {
            Layout::Controls => s.items.get(self.focus).filter(|i| i.shown()),
            Layout::Selector { item } => s.items.get(item),
            Layout::Volume { .. } => None,
        }
    }

    /// Whether the focus is on the stop after the last control that opens
    /// the list of components.
    pub fn on_components_stop(&self) -> bool {
        self.mode == Mode::Browse
            && self.current().is_some_and(|s| s.layout == Layout::Controls && self.focus == s.items.len())
    }

    /// The entries of the list of components: the shown screens' indices,
    /// then SETTINGS.
    pub fn menu_entries(&self) -> Vec<usize> {
        let mut entries = self.shown_screens();
        entries.push(SETTINGS);
        entries
    }

    /// The screens that are shown, by index.
    pub fn shown_screens(&self) -> Vec<usize> {
        (0..self.screens.len()).filter(|&i| self.screens[i].shown()).collect()
    }

    /// The controls to follow, by component: every one shown or that can
    /// come to be, and each component's bypass.
    pub fn watched(&self) -> Vec<(String, Vec<String>)> {
        self.screens
            .iter()
            .map(|s| {
                let mut names: Vec<String> = s.items.iter().map(|i| i.control.name.clone()).collect();
                if s.has_bypass {
                    names.push("bypass".into());
                }
                (s.component.name.clone(), names)
            })
            .collect()
    }

    /// Time passing: ends editing after EDIT_TIMEOUT_MS without input.
    /// Returns whether anything changed on screen.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let quiet = now_ms.saturating_sub(self.last_input_ms);
        // The screen going off counts as going home, so that the first
        // input after only wakes it.
        let home = self.settings.idle_s.is_some_and(|s| quiet >= s * 1000) || self.screen_off(quiet);
        if !self.idle && self.pressed.is_none() && home {
            self.idle = true;
            self.dark = self.screen_off(quiet);
            if matches!(self.mode, Mode::Edit { .. }) {
                self.mode = Mode::Browse;
            }
            return true;
        }
        if let Some((_, at)) = self.bump {
            if now_ms.saturating_sub(at) >= BUMP_MS {
                self.bump = None;
            }
            return true;
        }
        if let Some((at, progress)) = &mut self.exit_hold {
            *progress = nest_ui::look::exit_progress(*at, now_ms);
            return true;
        }
        if self.flash.as_ref().is_some_and(|f| now_ms >= f.2) {
            self.flash = None;
            return true;
        }
        if matches!(self.mode, Mode::Edit { .. }) && now_ms.saturating_sub(self.last_input_ms) >= EDIT_TIMEOUT_MS {
            self.mode = Mode::Browse;
            return true;
        }
        false
    }

    /// Whether the backlight is off after `quiet_ms` without input: never
    /// when it is not ours to turn off.
    fn screen_off(&self, quiet_ms: u64) -> bool {
        self.owns_backlight && self.settings.screen_off(quiet_ms)
    }

    /// The Settings rows shown: Brightness and Screen off only when the
    /// backlight is ours.
    pub fn settings_rows(&self) -> Vec<SettingsRow> {
        SETTINGS_ROWS
            .into_iter()
            .filter(|r| self.owns_backlight || !matches!(r, SettingsRow::Brightness | SettingsRow::ScreenOff))
            .filter(|r| self.core.is_some() || *r != SettingsRow::Core)
            .collect()
    }

    /// The backlight at now_ms, as a part of its full brightness: the chosen
    /// brightness in use, HOME_DIM of it on the home screen, 0 once the
    /// screen-off delay has passed.
    pub fn backlight(&self, now_ms: u64) -> f32 {
        let full = self.settings.brightness as f32 / 100.0;
        if !self.idle {
            full
        } else if self.screen_off(now_ms.saturating_sub(self.last_input_ms)) {
            0.0
        } else {
            full * HOME_DIM
        }
    }

    /// Puts the screen, focus and mode back on something shown, after the
    /// Core hid or bypassed what they were on.
    fn settle(&mut self) {
        let shown = self.shown_screens();
        if let Mode::Menu { focus } = self.mode {
            if focus != SETTINGS && !shown.contains(&focus) {
                self.mode = Mode::Menu { focus: shown.first().copied().unwrap_or(SETTINGS) };
            }
        }
        let Some(&first) = shown.first() else {
            if matches!(self.mode, Mode::Edit { .. }) {
                self.mode = Mode::Browse;
            }
            return;
        };
        if !shown.contains(&self.screen) {
            self.screen = first;
            self.focus = 0;
            if matches!(self.mode, Mode::Edit { .. }) {
                self.mode = Mode::Browse;
            }
        }
        let s = &self.screens[self.screen];
        if let Layout::Selector { item } = s.layout {
            self.focus = item;
        }
        if s.layout == Layout::Controls {
            let stops = s.stops();
            if !stops.contains(&self.focus) {
                // The next stop after the one hidden.
                self.focus = stops.iter().copied().find(|&i| i > self.focus).unwrap_or(stops[0]);
                if matches!(self.mode, Mode::Edit { .. }) {
                    self.mode = Mode::Browse;
                }
            }
        }
    }

    /// Whether a turn now moves through a list (the Controls list, Settings,
    /// a screen's controls, a combo box's choices) rather than a level or a
    /// number: lists take LIST_DETENTS detents a step (input::ListGear).
    pub fn turns_scroll_a_list(&self) -> bool {
        if self.idle {
            return false;
        }
        match self.mode {
            Mode::Menu { .. } | Mode::Settings { .. } | Mode::Network => true,
            Mode::Edit { .. } => self
                .screens
                .get(self.screen)
                .and_then(|s| s.items.get(self.focus))
                .is_some_and(|i| i.mute.is_none() && matches!(i.widget, Widget::Picker { .. })),
            Mode::Browse => match self.screens.get(self.screen).map(|s| &s.layout) {
                Some(Layout::Volume { .. }) => false,
                Some(Layout::Selector { .. } | Layout::Controls) | None => true,
            },
        }
    }

    /// An input at now_ms (the clock tick() is given). A turn that moved
    /// something, or met an end, and a click acted on, also leave a Sound.
    pub fn handle(&mut self, ev: Event, now_ms: u64) -> Vec<Set> {
        // An input that only wakes the screen (handle_input says which)
        // makes no sound.
        let only_wakes = self.idle || (self.waking && matches!(ev, Event::Up | Event::Click | Event::Hold));
        let before = self.feel();
        let sets = self.handle_input(ev, now_ms);
        if self.settings.sounds && !only_wakes {
            match ev {
                Event::Turn(_) => self.sounds.push(if self.feel() != before { Sound::Tick } else { Sound::End }),
                Event::Click => self.sounds.push(Sound::Click),
                _ => {}
            }
        }
        sets
    }

    /// The sounds left since last taken.
    pub fn take_sounds(&mut self) -> Vec<Sound> {
        std::mem::take(&mut self.sounds)
    }

    /// What a turn can move, to tell a step from an end: the mode, the
    /// screen and focus, and the current screen's values.
    fn feel(&self) -> String {
        let values = self.current().map(|s| s.items.iter().map(|i| i.control.value.to_string()).collect::<Vec<_>>());
        format!("{:?} {} {} {:?}", self.mode, self.screen, self.focus, values)
    }

    fn handle_input(&mut self, ev: Event, now_ms: u64) -> Vec<Set> {
        self.last_input_ms = now_ms;
        // Letting go ends a hold towards leaving, wherever it began.
        if ev == Event::Up {
            self.exit_hold = None;
        }
        // Idle, the first input only wakes the screen; a click that woke
        // it is not acted on when let go.
        if self.idle {
            self.idle = false;
            self.dark = false;
            self.waking = ev == Event::Down;
            return Vec::new();
        }
        if self.waking {
            match ev {
                Event::Up => return Vec::new(),
                Event::Click | Event::Hold => {
                    if ev == Event::Click {
                        self.waking = false;
                    }
                    return Vec::new();
                }
                _ => self.waking = false,
            }
        }
        // A momentary button goes off when the click lets go, wherever the
        // screen has got to; while it is held, a hold means nothing.
        if let Some((component, control)) = self.pressed.clone() {
            match ev {
                Event::Up => {
                    self.pressed = None;
                    self.set_local(&component, &control, json!(false));
                    return vec![Set { component, control, value: json!(false) }];
                }
                Event::Hold => return Vec::new(),
                _ => {}
            }
        }
        match self.mode {
            Mode::Menu { focus } => {
                let entries = self.menu_entries();
                match ev {
                    // The list stops at its ends, Settings last, and bounces
                    // when turned past one.
                    Event::Turn(n) => {
                        let at = entries.iter().position(|&i| i == focus).unwrap_or(0) as i64;
                        let to = (at + n as i64).clamp(0, entries.len() as i64 - 1);
                        if to == at {
                            self.bump = Some((n.signum(), now_ms));
                        }
                        self.mode = Mode::Menu { focus: entries[to as usize] };
                    }
                    // A hold that begins here, held on to a long hold,
                    // leaves the surface (input::LONG_HOLD_MS); a hold that
                    // opened this list does not count.
                    Event::Hold => self.exit_hold = Some((now_ms, 0.0)),
                    Event::LongHold if self.exit_hold.is_some() => self.quit = true,
                    Event::Click if focus == SETTINGS => self.mode = Mode::Settings { focus: 0 },
                    Event::Click => {
                        self.screen = focus;
                        self.focus = self.screens[focus].stops()[0];
                        self.mode = Mode::Browse;
                    }
                    _ => {}
                }
                return Vec::new();
            }
            Mode::Settings { focus } => {
                match ev {
                    Event::Turn(n) => self.mode = Mode::Settings { focus: wrap(focus, n, self.settings_rows().len()) },
                    Event::Click => match self.settings_rows().get(focus).copied().unwrap_or(SettingsRow::Back) {
                        SettingsRow::Hints => self.settings.hints = !self.settings.hints,
                        SettingsRow::Idle => self.settings.idle_s = self.settings.next_idle(),
                        SettingsRow::ScreenOff => self.settings.screen_off_s = self.settings.next_screen_off(),
                        SettingsRow::Brightness => self.settings.brightness = self.settings.next_brightness(),
                        SettingsRow::Sounds => self.settings.sounds = !self.settings.sounds,
                        SettingsRow::Clock => self.settings.clock24 = !self.settings.clock24,
                        SettingsRow::Core => self.choose_core = true,
                        SettingsRow::Network => self.mode = Mode::Network,
                        SettingsRow::Back => self.mode = Mode::Menu { focus: SETTINGS },
                    },
                    Event::Hold => self.mode = Mode::Menu { focus: SETTINGS },
                    _ => {}
                }
                return Vec::new();
            }
            Mode::Network => {
                if matches!(ev, Event::Click | Event::Hold) {
                    let row = self.settings_rows().iter().position(|&r| r == SettingsRow::Network).unwrap_or(0);
                    self.mode = Mode::Settings { focus: row };
                }
                return Vec::new();
            }
            _ => {}
        }
        if self.current().is_none() {
            // Nothing to show but the list, whose Settings stay reachable.
            if ev == Event::Hold {
                self.mode = Mode::Menu { focus: SETTINGS };
            }
            return Vec::new();
        }
        match self.mode {
            Mode::Menu { .. } | Mode::Settings { .. } | Mode::Network => Vec::new(),
            Mode::Edit { choice } => self.edit(ev, choice),
            Mode::Browse => match self.screens[self.screen].layout {
                Layout::Volume { gain, mute } => self.volume(ev, gain, mute),
                Layout::Selector { item } => self.selector(ev, item),
                Layout::Controls => self.browse(ev),
            },
        }
    }

    fn volume(&mut self, ev: Event, gain: usize, mute: Option<usize>) -> Vec<Set> {
        let screen = &mut self.screens[self.screen];
        let component = screen.component.name.clone();
        match ev {
            // While muted, the first turn unmutes and leaves the level.
            Event::Turn(_) if screen.muted() => {
                let m = mute.expect("muted means a mute");
                let c = &mut screen.items[m].control;
                c.value = json!(false);
                c.string = None;
                vec![Set { component, control: c.name.clone(), value: json!(false) }]
            }
            Event::Turn(n) => {
                let c = &mut screen.items[gain].control;
                let value = turn_percent(c, n);
                vec![Set { component, control: c.name.clone(), value }]
            }
            Event::Click => {
                let Some(m) = mute.filter(|&m| screen.items[m].shown()) else { return Vec::new() };
                let c = &mut screen.items[m].control;
                let on = !c.is_on();
                c.value = json!(on);
                c.string = None;
                vec![Set { component, control: c.name.clone(), value: json!(on) }]
            }
            Event::Hold => {
                self.mode = Mode::Menu { focus: self.screen };
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// A Selector at rest: a turn starts scrolling its choices from the
    /// current one (the scrolling and picking are a picker's editing).
    fn selector(&mut self, ev: Event, item: usize) -> Vec<Set> {
        match ev {
            Event::Turn(n) => {
                let c = &self.screens[self.screen].items[item];
                let Widget::Picker { choices } = &c.widget else { return Vec::new() };
                let current = c.control.string.as_deref().unwrap_or("");
                let at = choices.iter().position(|ch| ch == current).unwrap_or(0);
                self.focus = item;
                self.mode = Mode::Edit { choice: wrap(at, n, choices.len()) };
            }
            Event::Hold => self.mode = Mode::Menu { focus: self.screen },
            _ => {}
        }
        Vec::new()
    }

    fn browse(&mut self, ev: Event) -> Vec<Set> {
        let component = self.screens[self.screen].component.name.clone();
        let stops = self.screens[self.screen].stops();
        match ev {
            Event::Turn(n) => {
                let at = stops.iter().position(|&i| i == self.focus).unwrap_or(0);
                self.focus = stops[wrap(at, n, stops.len())];
                return Vec::new();
            }
            Event::Hold => {
                self.mode = Mode::Menu { focus: self.screen };
                return Vec::new();
            }
            _ => {}
        }
        let Some(item) = self.screens[self.screen].items.get_mut(self.focus) else {
            if ev == Event::Click {
                self.mode = Mode::Menu { focus: self.screen };
            }
            return Vec::new();
        };
        let set = |item: &Item, value: Value| {
            vec![Set { component: component.clone(), control: item.control.name.clone(), value }]
        };
        match (ev, &item.widget) {
            (Event::Down, Widget::Momentary) => {
                item.control.value = json!(true);
                item.control.string = None;
                self.pressed = Some((component.clone(), item.control.name.clone()));
                set(item, json!(true))
            }
            (Event::Click, Widget::Toggle) => {
                let on = !item.control.is_on();
                item.control.value = json!(on);
                item.control.string = None;
                set(item, json!(on))
            }
            // Any value fires a trigger.
            (Event::Click, Widget::Button) => {
                self.flash = Some((component.clone(), item.control.name.clone(), self.last_input_ms + FLASH_MS));
                set(item, json!(1))
            }
            (Event::Click, Widget::Dial { .. } | Widget::NumberEntry) => {
                self.mode = Mode::Edit { choice: 0 };
                Vec::new()
            }
            (Event::Click, Widget::Picker { choices }) => {
                let current = item.control.string.as_deref().unwrap_or("");
                let choice = choices.iter().position(|c| c == current).unwrap_or(0);
                self.mode = Mode::Edit { choice };
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn edit(&mut self, ev: Event, choice: usize) -> Vec<Set> {
        let component = self.screens[self.screen].component.name.clone();
        // A level (a dial with its Mute): turns set it, first unmuting; a
        // click toggles the mute; a hold closes it.
        if let Some(m) = self.screens[self.screen].items.get(self.focus).and_then(|i| i.mute) {
            let muted = self.screens[self.screen].level_muted(self.focus);
            let items = &mut self.screens[self.screen].items;
            let mute_set = |items: &mut [Item], on: bool| {
                let c = &mut items[m].control;
                c.value = json!(on);
                c.string = None;
                vec![Set { component: component.clone(), control: c.name.clone(), value: json!(on) }]
            };
            return match ev {
                Event::Turn(_) if muted => mute_set(items, false),
                Event::Turn(n) => {
                    let c = &mut items[self.focus].control;
                    let value = turn_percent(c, n);
                    vec![Set { component, control: c.name.clone(), value }]
                }
                Event::Click => mute_set(items, !muted),
                Event::Hold => {
                    self.mode = Mode::Browse;
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        let Some(item) = self.screens[self.screen].items.get_mut(self.focus) else {
            self.mode = Mode::Browse;
            return Vec::new();
        };
        match (ev, item.widget.clone()) {
            (Event::Click | Event::Hold, Widget::Picker { choices }) => {
                self.mode = Mode::Browse;
                if ev == Event::Hold {
                    // A Selector's hold drops the choice and opens the list.
                    if matches!(self.screens[self.screen].layout, Layout::Selector { .. }) {
                        self.mode = Mode::Menu { focus: self.screen };
                    }
                    return Vec::new();
                }
                let Some(pick) = choices.get(choice) else { return Vec::new() };
                item.control.string = Some(pick.clone());
                item.control.value = json!(pick);
                vec![Set { component, control: item.control.name.clone(), value: json!(pick) }]
            }
            (Event::Click | Event::Hold, _) => {
                self.mode = Mode::Browse;
                Vec::new()
            }
            (Event::Turn(n), Widget::Picker { choices }) => {
                self.mode = Mode::Edit { choice: wrap(choice, n, choices.len()) };
                Vec::new()
            }
            (Event::Turn(n), Widget::Dial { .. } | Widget::NumberEntry) => {
                let value = turn_number(&mut item.control, n);
                vec![Set { component, control: item.control.name.clone(), value }]
            }
            _ => Vec::new(),
        }
    }

    fn set_local(&mut self, component: &str, control: &str, value: Value) {
        for screen in self.screens.iter_mut().filter(|s| s.component.name == component) {
            for item in screen.items.iter_mut().filter(|i| i.control.name == control) {
                item.control.value = value.clone();
                item.control.string = None;
            }
        }
    }

    /// A change the Core reported.
    pub fn apply(&mut self, ch: &Change) {
        let Some(component) = ch.component.as_deref() else { return };
        for screen in self.screens.iter_mut().filter(|s| s.component.name == component) {
            if screen.has_bypass && ch.name == "bypass" {
                screen.bypassed = ch.is_on();
            }
            for item in screen.items.iter_mut().filter(|i| i.control.name == ch.name) {
                item.invisible = ch.invisible;
                item.disabled = ch.disabled;
                let c = &mut item.control;
                c.string = ch.string.clone();
                c.value = match (&c.kind, &ch.string) {
                    // Get and Poll give Text a meaningless 0.0 Value.
                    (Kind::Text, Some(s)) => json!(s),
                    _ => ch.value.clone(),
                };
                if let Some(choices) = ch.choices.as_ref().filter(|c| !c.is_empty()) {
                    if c.choices.as_ref() != Some(choices) {
                        c.choices = Some(choices.clone());
                        item.widget = pick_for(&screen.component, c).0;
                    }
                }
                if let Some(legend) = &ch.legend {
                    item.label = legend.clone();
                }
            }
        }
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_by_a_round_hundredth() {
        assert_eq!(nice_step(120.0), 1.0);
        assert_eq!(nice_step(140.0), 1.0);
        assert_eq!(nice_step(1.0), 0.01);
        assert_eq!(nice_step(300.0), 2.0);
        assert_eq!(nice_step(0.0), 1.0);
    }

    #[test]
    fn titles_without_the_prefix() {
        assert_eq!(title("NEST_Zone1", "NEST_"), "Zone1");
        assert_eq!(title("Nest_Combo", "NEST_"), "Combo");
        assert_eq!(title("NEST_Lobby_Music", "NEST_"), "Lobby Music");
        assert_eq!(title("NEST_", "NEST_"), "NEST_");
    }
}

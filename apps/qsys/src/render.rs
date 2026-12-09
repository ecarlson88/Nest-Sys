//! Draws the app on the round face, in the look the apps share
//! (nest_ui::look): wheels (the Controls list, a combo box's choices) as a
//! drum, levels as an edge arc. A [`Renderer`] keeps where they have got to
//! between frames; [`render`] draws one still frame.

use crate::qrc::{Control, Widget};
use serde_json::Value;

use std::cell::Cell;

pub use nest_ui::look::status;
use nest_ui::look::{dots, drum, edge, exit_arc, Motion, ACCENT, BG, C, DIM, DIM2, EDIT, FG, RED, TRACK};

use crate::link::{Row, View, DELETE, DONE};

use crate::app::{App, Item, Layout, Mode, Screen, SettingsRow, SETTINGS};
use crate::canvas::{mix, Canvas, Weight};

/// The value as shown: the Core's String, else the value itself.
fn shown(c: &Control) -> String {
    if let Some(s) = c.string.as_deref().filter(|s| !s.is_empty()) {
        return s.to_owned();
    }
    match &c.value {
        Value::Bool(b) => if *b { "On" } else { "Off" }.into(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            let s = format!("{f:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// Draws frames that follow on from each other, for animation.
pub struct Renderer {
    anim: Motion,
}

impl Default for Renderer {
    fn default() -> Self {
        Renderer::new()
    }
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer { anim: Motion::new() }
    }

    /// Draws the app as at now_ms; returns whether something is still
    /// moving (so another frame is wanted soon).
    pub fn frame(&mut self, app: &App, canvas: &mut Canvas, now_ms: u64) -> bool {
        self.anim.start(now_ms);
        draw(app, canvas, &mut self.anim);
        self.anim.moving
    }

    /// Draws a page of looking for the Core and connecting to it
    /// (crate::link), `trouble` being what went wrong last, if anything.
    pub fn link(&mut self, view: &View, trouble: &str, canvas: &mut Canvas, now_ms: u64) {
        self.anim.start(now_ms);
        canvas.clear(BG);
        match view {
            View::Looking => status(canvas, "Looking…", "for a Q-SYS Core on this network"),
            View::Waiting(name) => {
                let why = if trouble.is_empty() { String::new() } else { format!(" — {trouble}") };
                status(canvas, "Waiting…", &format!("for {name}{why}. Click to choose another."));
            }
            View::Connecting(name) => status(canvas, "Connecting…", name),
            View::List { rows, .. } if rows.is_empty() => status(canvas, "Looking…", "for Q-SYS Cores on this network"),
            View::List { rows, at } => cores(rows, *at, canvas),
            View::Name { text, keys, at, .. } => keyboard(canvas, "User name", text, keys, *at, false),
            View::Pin { len, shown, keys, at, refused, .. } => {
                let dots = "•".repeat(len.saturating_sub(usize::from(shown.is_some())));
                let text = format!("{dots}{}", shown.map(String::from).unwrap_or_default());
                keyboard(canvas, "PIN", &text, keys, *at, *refused);
            }
        }
        canvas.mask_round();
    }
}

/// One still frame, every drum at rest.
pub fn render(app: &App, canvas: &mut Canvas) {
    Renderer::new().frame(app, canvas, 0);
}

fn draw(app: &App, canvas: &mut Canvas, anim: &mut Motion) {
    HINTS.with(|h| h.set(app.settings.hints));
    canvas.clear(BG);
    if app.idle && !app.dark {
        home(app, canvas);
        canvas.mask_round();
        return;
    }
    match (app.current(), app.mode) {
        (_, Mode::Menu { focus }) => menu(app, focus, canvas, anim),
        (_, Mode::Settings { focus }) => settings(app, focus, canvas, anim),
        (_, Mode::Network) => network(app, canvas),
        (None, _) => {
            status(canvas, "No controls", "Give components a NEST_ Code Name and Script Access External");
            hint(canvas, 360.0, "Hold for Settings");
        }
        (Some(screen), _) if matches!(screen.layout, Layout::Volume { .. }) => volume(screen, canvas, anim),
        (Some(screen), mode) if matches!(screen.layout, Layout::Selector { .. }) => {
            selector(screen, mode, canvas, anim)
        }
        (Some(screen), mode) => {
            match app.focused() {
                Some(item) => control(app, screen, item, mode, canvas, anim),
                None => controls_stop(screen, canvas),
            }
            // A picker's wheel of choices has the bottom to itself.
            if !matches!((mode, app.focused().map(|i| &i.widget)), (Mode::Edit { .. }, Some(Widget::Picker { .. }))) {
                let stops = screen.stops();
                dots(stops.iter().position(|&i| i == app.focus).unwrap_or(0), stops.len(), canvas);
            }
        }
    }
    canvas.mask_round();
}

fn header(canvas: &mut Canvas, title: &str, label: &str) {
    canvas.text_centred(C, 80.0, title, 22.0, Weight::Regular, 260.0, DIM);
    canvas.text_centred(C, 128.0, label, 38.0, Weight::Bold, 360.0, FG);
}

thread_local! {
    /// Whether this frame shows hints: the app's Settings, set as each frame
    /// starts, so every drawing function need not carry them.
    static HINTS: Cell<bool> = const { Cell::new(true) };
}

/// A small "Click to ..." hint, unless Settings turned them off.
fn hint(canvas: &mut Canvas, y: f32, text: &str) {
    hint_sized(canvas, y, text, 19.0);
}

fn hint_sized(canvas: &mut Canvas, y: f32, text: &str, size: f32) {
    if HINTS.with(Cell::get) {
        canvas.text_centred(C, y, text, size, Weight::Regular, 300.0, DIM);
    }
}

/// The list of components, as a wheel of names around the one shown.
/// What the Controls list shows for an entry: a picture of its kind.
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    /// A gain: a knob.
    Volume,
    /// A combo box alone: a list.
    Selector,
    /// Any other component: sliders.
    Controls,
    Settings,
}

/// How far apart the Controls list's icons sit, centre to centre.
const CAROUSEL_STEP: f32 = 160.0;
/// The middle icon's size, as a part of an icon's drawing (`icon`).
const ICON_SCALE: f32 = 1.15;

/// The Controls list, as a row of icons that slides left and right: the
/// entry in the middle large with its title, its neighbours smaller and
/// fainter. It stops at its ends, bouncing when turned past one.
fn menu(app: &App, focus: usize, canvas: &mut Canvas, anim: &mut Motion) {
    canvas.text_centred(C, 58.0, "Controls", 20.0, Weight::Regular, 200.0, DIM);
    let entries = app.menu_entries();
    let at = entries.iter().position(|&i| i == focus).unwrap_or(0);
    let pos = anim.slide("menu", entries.len(), at);
    // The bounce: a push the way it was turned, and back.
    let push = app.bump.map_or(0.0, |(dir, t)| {
        let f = (anim.now_ms.saturating_sub(t) as f32 / crate::app::BUMP_MS as f32).clamp(0.0, 1.0);
        anim.moving = true;
        -(dir as f32) * 22.0 * (f * std::f32::consts::PI).sin()
    });
    for (k, &i) in entries.iter().enumerate() {
        let o = k as f32 - pos;
        if o.abs() > 1.6 {
            continue;
        }
        let x = C + o * CAROUSEL_STEP + push;
        let near = (1.0 - o.abs()).clamp(0.0, 1.0);
        let scale = ICON_SCALE * (0.55 + 0.45 * near);
        let fade = ((1.6 - o.abs()) / 0.6).clamp(0.0, 1.0);
        let rgb = mix(BG, mix(DIM2, FG, near), fade);
        let accent = mix(BG, mix(DIM2, ACCENT, near), fade);
        let kind = if i == SETTINGS {
            Icon::Settings
        } else {
            match app.screens[i].layout {
                Layout::Volume { .. } => Icon::Volume,
                Layout::Selector { .. } => Icon::Selector,
                Layout::Controls => Icon::Controls,
            }
        };
        icon(canvas, kind, x, 214.0, scale, rgb, accent);
    }
    let title = match entries.get(at) {
        Some(&i) if i == SETTINGS => "Settings".to_owned(),
        Some(&i) => app.screens[i].title.clone(),
        None => String::new(),
    };
    canvas.text_centred(C, 328.0, &title, 32.0, Weight::Bold, 330.0, FG);
    dots(at, entries.len(), canvas);
    // A hold here on its way to leaving: the edge fills as it goes on.
    if let Some((_, progress)) = app.exit_hold {
        exit_arc(canvas, progress, "Keep holding to exit");
    }
}

/// An icon of `kind` centred on (cx, cy), `scale` of its full size (about
/// 120 across), drawn in rgb with its lively part in accent.
fn icon(canvas: &mut Canvas, kind: Icon, cx: f32, cy: f32, scale: f32, rgb: u32, accent: u32) {
    let s = scale;
    match kind {
        Icon::Volume => {
            // A knob: its track, the level around most of it, its pointer.
            canvas.arc(cx, cy, 46.0 * s, 9.0 * s, 135.0, 270.0, mix(BG, rgb, 0.35));
            canvas.arc(cx, cy, 46.0 * s, 9.0 * s, 135.0, 180.0, accent);
            let a = (135.0f32 + 180.0).to_radians();
            canvas.line(cx, cy, cx + 26.0 * s * a.cos(), cy + 26.0 * s * a.sin(), 8.0 * s, rgb);
            canvas.disc(cx, cy, 7.0 * s, rgb);
        }
        Icon::Selector => {
            // A list, its middle row picked.
            for (k, dy) in [-30.0f32, 0.0, 30.0].iter().enumerate() {
                let y = cy + dy * s;
                let picked = k == 1;
                canvas.disc(cx - 40.0 * s, y, 6.0 * s, if picked { accent } else { rgb });
                canvas.line(cx - 22.0 * s, y, cx + 44.0 * s, y, 10.0 * s, if picked { accent } else { rgb });
            }
        }
        Icon::Controls => {
            // Three sliders at different levels.
            for (dx, level) in [(-34.0f32, 0.35f32), (0.0, -0.25), (34.0, 0.1)] {
                let x = cx + dx * s;
                canvas.line(x, cy - 44.0 * s, x, cy + 44.0 * s, 6.0 * s, mix(BG, rgb, 0.45));
                canvas.disc(x, cy + level * 80.0 * s, 11.0 * s, if dx == 0.0 { accent } else { rgb });
            }
        }
        Icon::Settings => {
            // A gear: eight teeth around a ring.
            for t in 0..8 {
                let a = (t as f32 * 45.0).to_radians();
                let (c, sn) = (a.cos(), a.sin());
                canvas.line(
                    cx + 34.0 * s * c,
                    cy + 34.0 * s * sn,
                    cx + 48.0 * s * c,
                    cy + 48.0 * s * sn,
                    16.0 * s,
                    rgb,
                );
            }
            canvas.ring(cx, cy, 28.0 * s, 16.0 * s, rgb);
            canvas.disc(cx, cy, 9.0 * s, accent);
        }
    }
}

/// The Settings list, as a drum of its rows.
fn settings(app: &App, focus: usize, canvas: &mut Canvas, anim: &mut Motion) {
    canvas.text_centred(C, 58.0, "Settings", 20.0, Weight::Regular, 200.0, DIM);
    let rows: Vec<String> = app.settings_rows().iter().map(|r| settings_row(app, *r)).collect();
    let pos = anim.drum("settings", rows.len(), focus);
    drum(canvas, &rows, pos, TRACK, FG);
    dots(focus, rows.len(), canvas);
}

fn settings_row(app: &App, row: SettingsRow) -> String {
    let s = &app.settings;
    match row {
        SettingsRow::Hints => format!("Helper text: {}", if s.hints { "On" } else { "Off" }),
        SettingsRow::Idle => format!(
            "Home screen: {}",
            match s.idle_s {
                None => "Never".to_owned(),
                Some(n) if n.is_multiple_of(60) => format!("{} min", n / 60),
                Some(n) => format!("{n} s"),
            }
        ),
        SettingsRow::ScreenOff => format!(
            "Screen off: {}",
            match s.screen_off_s {
                None => "Never".to_owned(),
                Some(n) => format!("{} min", n / 60),
            }
        ),
        SettingsRow::Brightness => format!("Brightness: {}%", s.brightness),
        SettingsRow::Sounds => format!("Sounds: {}", if s.sounds { "On" } else { "Off" }),
        SettingsRow::Clock => format!("Clock: {}", if s.clock24 { "24-hour" } else { "12-hour" }),
        SettingsRow::Core => format!("Core: {}", app.core.as_deref().unwrap_or_default()),
        SettingsRow::Network => "Network".into(),
        SettingsRow::Back => "Back to Controls".into(),
    }
}

/// The Cores to choose from: the one the ring is on, its neighbours fainter.
fn cores(rows: &[Row], at: usize, canvas: &mut Canvas) {
    canvas.text_centred(C, 66.0, "Choose a Core", 22.0, Weight::Regular, 260.0, DIM);
    let name = |i: Option<usize>| i.and_then(|i| rows.get(i)).map_or("", |r| r.name.as_str());
    canvas.text_centred(C, 132.0, name(at.checked_sub(1)), 26.0, Weight::Regular, 330.0, DIM2);
    canvas.line(70.0, 226.0, 410.0, 226.0, 96.0, TRACK);
    if let Some(r) = rows.get(at) {
        canvas.text_centred(C, 214.0, &r.name, 34.0, Weight::Bold, 360.0, FG);
        canvas.text_centred(C, 252.0, &r.note, 20.0, Weight::Regular, 350.0, DIM);
    }
    canvas.text_centred(C, 320.0, name(at.checked_add(1)), 26.0, Weight::Regular, 330.0, DIM2);
    dots(at, rows.len(), canvas);
}

/// A wheel of keys to enter text with: the one the ring is on in the middle.
fn keyboard(canvas: &mut Canvas, title: &str, text: &str, keys: &str, at: usize, refused: bool) {
    canvas.text_centred(C, 66.0, title, 22.0, Weight::Regular, 260.0, DIM);
    // The end of it, if it is long: what is being entered.
    let mut tail = text;
    while canvas.fonts.width(tail, 38.0, Weight::Bold) > 330.0 {
        let mut chars = tail.chars();
        chars.next();
        tail = chars.as_str();
    }
    canvas.text_centred(C, 134.0, tail, 38.0, Weight::Bold, 340.0, FG);
    canvas.line(120.0, 168.0, 360.0, 168.0, 2.0, TRACK);
    if refused {
        canvas.text_centred(C, 190.0, "Not accepted: try again", 20.0, Weight::Regular, 320.0, RED);
    }
    let keys: Vec<char> = keys.chars().collect();
    let n = keys.len() as i64;
    canvas.disc(C, 270.0, 56.0, TRACK);
    for o in [-2i64, -1, 0, 1, 2] {
        let label = match keys[(at as i64 + o).rem_euclid(n) as usize] {
            DONE => "done".to_owned(),
            DELETE => "delete".to_owned(),
            c => c.to_string(),
        };
        let word = label.len() > 1;
        let (size, w, rgb) = match o.abs() {
            0 => (if word { 30.0 } else { 60.0 }, Weight::Bold, FG),
            1 => (if word { 20.0 } else { 36.0 }, Weight::Regular, DIM),
            _ => (if word { 16.0 } else { 26.0 }, Weight::Regular, DIM2),
        };
        let x = C + [0.0, 102.0, 176.0][o.unsigned_abs() as usize] * o.signum() as f32;
        canvas.text_centred(x, 270.0, &label, size, w, 110.0, rgb);
    }
}

/// The idle home screen: the time, large, and the date.
fn home(app: &App, canvas: &mut Canvas) {
    let c = &app.clock;
    let (time, suffix) = if app.settings.clock24 {
        (format!("{:02}:{:02}", c.hour, c.minute), "")
    } else {
        let h = if c.hour.is_multiple_of(12) { 12 } else { c.hour % 12 };
        (format!("{h}:{:02}", c.minute), if c.hour < 12 { "AM" } else { "PM" })
    };
    let (big, small) = (124.0, 30.0);
    let w_time = canvas.fonts.width(&time, big, Weight::Light);
    let w_suffix = if suffix.is_empty() { 0.0 } else { 10.0 + canvas.fonts.width(suffix, small, Weight::Regular) };
    let left = C - (w_time + w_suffix) / 2.0;
    let baseline = 226.0 + big * 0.727 / 2.0;
    canvas.text(left, baseline, &time, big, Weight::Light, FG);
    if !suffix.is_empty() {
        canvas.text(left + w_time + 10.0, baseline, suffix, small, Weight::Regular, DIM);
    }
    canvas.text_centred(C, 318.0, &c.date, 24.0, Weight::Regular, 340.0, DIM);
}

/// What the caller knows of the network, a label above each value.
fn network(app: &App, canvas: &mut Canvas) {
    canvas.text_centred(C, 70.0, "Network", 30.0, Weight::Bold, 300.0, FG);
    let rows = &app.network;
    if rows.is_empty() {
        canvas.text_centred(C, 240.0, "Nothing known yet", 24.0, Weight::Regular, 320.0, DIM);
    }
    let n = rows.len().min(5) as f32;
    let top = 240.0 - 31.0 * (n - 1.0);
    for (i, (label, value)) in rows.iter().take(5).enumerate() {
        let y = top + 62.0 * i as f32;
        canvas.text_centred(C, y - 12.0, label, 16.0, Weight::Regular, 300.0, DIM);
        canvas.text_centred(C, y + 12.0, value, 24.0, Weight::Bold, 340.0, FG);
    }
    hint(canvas, 430.0, "Click to go back");
}

fn range_labels(canvas: &mut Canvas, c: &Control, min: f64, max: f64) {
    let lo = c.string_min.clone().unwrap_or_else(|| min.to_string());
    let hi = c.string_max.clone().unwrap_or_else(|| max.to_string());
    canvas.text_centred(C - 92.0, 420.0, &lo, 18.0, Weight::Regular, 110.0, DIM);
    canvas.text_centred(C + 92.0, 420.0, &hi, 18.0, Weight::Regular, 110.0, DIM);
}

fn fraction(c: &Control, min: f64, max: f64) -> f32 {
    ((c.value.as_f64().unwrap_or(min) - min) / (max - min)) as f32
}

/// A gain component: its level around the edge, its mute by a click.
fn volume(screen: &Screen, canvas: &mut Canvas, anim: &mut Motion) {
    let Layout::Volume { gain, mute } = screen.layout else { return };
    let c = &screen.items[gain].control;
    let muted = screen.muted();
    let (min, max) = c.range().unwrap_or((0.0, 1.0));
    let f = anim.edge(&format!("{}.{}", screen.component.name, c.name), fraction(c, min, max));
    edge(canvas, f, if muted { RED } else { ACCENT }, !muted);
    canvas.text_centred(C, 150.0, &screen.title, 34.0, Weight::Bold, 300.0, FG);
    let level = crate::app::percent(c).map_or_else(|| shown(c), |p| format!("{p}%"));
    canvas.text_centred(C, 246.0, &level, 96.0, Weight::Light, 320.0, if muted { DIM } else { FG });
    if muted {
        canvas.text_centred(C, 326.0, "Muted", 30.0, Weight::Bold, 200.0, RED);
        hint(canvas, 368.0, "Turn to unmute");
    } else if mute.is_some_and(|m| screen.items[m].shown()) {
        hint(canvas, 340.0, "Click to mute");
    }
}

fn control(app: &App, screen: &Screen, item: &Item, mode: Mode, canvas: &mut Canvas, anim: &mut Motion) {
    let c = &item.control;
    let editing = matches!(mode, Mode::Edit { .. });
    match &item.widget {
        // A level: a dial with a Mute folded in, shown as a gain is.
        Widget::Dial { min, max } if item.mute.is_some() => {
            let muted = screen.level_muted(app.focus);
            let rgb = if muted {
                RED
            } else if editing {
                EDIT
            } else {
                ACCENT
            };
            let f = anim.edge(&format!("{}.{}", screen.component.name, c.name), fraction(c, *min, *max));
            edge(canvas, f, rgb, !muted);
            canvas.text_centred(C, 108.0, &screen.title, 20.0, Weight::Regular, 220.0, DIM);
            canvas.text_centred(C, 150.0, &item.label, 32.0, Weight::Bold, 300.0, FG);
            let level = crate::app::percent(c).map_or_else(|| shown(c), |p| format!("{p}%"));
            canvas.text_centred(C, 246.0, &level, 96.0, Weight::Light, 320.0, if muted { DIM } else { FG });
            if muted {
                canvas.text_centred(C, 326.0, "Muted", 30.0, Weight::Bold, 200.0, RED);
            }
            let what = match (editing, muted) {
                (false, _) => "Click to adjust",
                (true, true) => "Turn to unmute · hold when done",
                (true, false) => "Turn for level · click to mute",
            };
            hint(canvas, if muted { 368.0 } else { 340.0 }, what);
        }
        Widget::Dial { min, max } | Widget::Meter { min, max } => {
            let meter = matches!(item.widget, Widget::Meter { .. });
            let rgb = if meter {
                FG
            } else if editing {
                EDIT
            } else {
                ACCENT
            };
            let f = anim.edge(&format!("{}.{}", screen.component.name, c.name), fraction(c, *min, *max));
            edge(canvas, f, rgb, !meter);
            canvas.text_centred(C, 108.0, &screen.title, 20.0, Weight::Regular, 220.0, DIM);
            canvas.text_centred(C, 150.0, &item.label, 32.0, Weight::Bold, 300.0, FG);
            canvas.text_centred(C, 250.0, &shown(c), 80.0, Weight::Light, 320.0, if editing { EDIT } else { FG });
            if !meter {
                hint(canvas, 336.0, if editing { "Turn to adjust · click when done" } else { "Click to adjust" });
            }
            range_labels(canvas, c, *min, *max);
        }
        Widget::NumberEntry => {
            header(canvas, &screen.title, &item.label);
            canvas.text_centred(C, 262.0, &shown(c), 80.0, Weight::Light, 360.0, if editing { EDIT } else { FG });
            hint(canvas, 400.0, if editing { "Turn to change · click when done" } else { "Click to change" });
        }
        Widget::Toggle => {
            header(canvas, &screen.title, &item.label);
            let on = c.is_on();
            let (x0, x1) = (C - 38.0, C + 38.0);
            canvas.line(x0, 262.0, x1, 262.0, 76.0, if on { ACCENT } else { TRACK });
            canvas.disc(if on { x1 } else { x0 }, 262.0, 30.0, if on { FG } else { DIM });
            // The switch alone shows the state: no On/Off or true/false.
            hint(canvas, 360.0, "Click to switch");
        }
        Widget::Indicator => {
            header(canvas, &screen.title, &item.label);
            if c.is_on() {
                canvas.ring(C, 262.0, 62.0, 10.0, mix(BG, ACCENT, 0.35));
                canvas.disc(C, 262.0, 48.0, ACCENT);
            } else {
                canvas.disc(C, 262.0, 48.0, 0x161616);
                canvas.ring(C, 262.0, 48.0, 4.0, TRACK);
            }
            // The light alone shows the state, as a toggle's switch does.
        }
        Widget::Momentary | Widget::Button => {
            header(canvas, &screen.title, &item.label);
            let momentary = item.widget == Widget::Momentary;
            let lit = if momentary {
                c.is_on()
            } else {
                app.flash.as_ref().is_some_and(|(comp, name, _)| *comp == screen.component.name && *name == c.name)
            };
            if lit {
                canvas.disc(C, 266.0, 80.0, ACCENT);
            } else {
                canvas.ring(C, 266.0, 77.0, 6.0, ACCENT);
            }
            let word = if momentary { "Hold" } else { "Press" };
            canvas.text_centred(C, 266.0, word, 30.0, Weight::Bold, 140.0, FG);
            hint(canvas, 392.0, if momentary { "On while held" } else { "Click to fire" });
        }
        Widget::Picker { choices } => match mode {
            Mode::Edit { choice } if !choices.is_empty() => {
                let key = format!("pick:{}:{}", screen.component.name, c.name);
                wheel(canvas, anim, &key, &item.label, choices, choice, EDIT);
                hint_sized(canvas, 430.0, "Click picks · hold cancels", 17.0);
            }
            _ => {
                header(canvas, &screen.title, &item.label);
                canvas.text_centred(C, 256.0, &shown(c), 44.0, Weight::Bold, 360.0, FG);
                let at = choices.iter().position(|ch| Some(ch.as_str()) == c.string.as_deref());
                if let Some(at) = at {
                    let pos = format!("{} of {}", at + 1, choices.len());
                    canvas.text_centred(C, 306.0, &pos, 20.0, Weight::Regular, 200.0, DIM);
                }
                hint(canvas, 392.0, "Click to choose");
            }
        },
        Widget::TextEntry | Widget::Label | Widget::Hidden => {
            header(canvas, &screen.title, &item.label);
            let text = shown(c);
            if text.is_empty() {
                canvas.text_centred(C, 262.0, "Empty", 28.0, Weight::Regular, 300.0, DIM2);
            } else {
                let lines = canvas.fonts.wrap(&text, 34.0, Weight::Regular, 340.0, 3);
                let top = 262.0 - 22.0 * (lines.len() as f32 - 1.0);
                for (i, line) in lines.iter().enumerate() {
                    canvas.text_centred(C, top + 44.0 * i as f32, line, 34.0, Weight::Regular, 360.0, FG);
                }
            }
        }
    }
}

/// A combo box's choices as a drum, rolled to `choice`, highlighted in rgb.
#[allow(clippy::too_many_arguments)]
fn wheel(canvas: &mut Canvas, anim: &mut Motion, key: &str, label: &str, choices: &[String], choice: usize, rgb: u32) {
    canvas.text_centred(C, 70.0, label, 22.0, Weight::Regular, 260.0, DIM);
    let pos = anim.drum(key, choices.len(), choice);
    drum(canvas, choices, pos, mix(BG, rgb, 0.22), rgb);
}

/// A component whose one control is a combo box: its choices always on a
/// wheel, the current one at rest, the one a click would pick while turning.
fn selector(screen: &Screen, mode: Mode, canvas: &mut Canvas, anim: &mut Motion) {
    let Layout::Selector { item } = screen.layout else { return };
    let c = &screen.items[item].control;
    let Widget::Picker { choices } = &screen.items[item].widget else { return };
    if choices.is_empty() {
        return;
    }
    let key = format!("pick:{}:{}", screen.component.name, c.name);
    match mode {
        Mode::Edit { choice } => {
            wheel(canvas, anim, &key, &screen.title, choices, choice.min(choices.len() - 1), EDIT);
            hint_sized(canvas, 430.0, "Click to select", 18.0);
        }
        _ => {
            let current = choices.iter().position(|ch| Some(ch.as_str()) == c.string.as_deref());
            match current {
                Some(at) => wheel(canvas, anim, &key, &screen.title, choices, at, ACCENT),
                // A value not among the choices: shown on its own.
                None => {
                    canvas.text_centred(C, 70.0, &screen.title, 22.0, Weight::Regular, 260.0, DIM);
                    canvas.text_centred(C, 240.0, &shown(c), 40.0, Weight::Bold, 360.0, FG);
                }
            }
            hint_sized(canvas, 430.0, "Turn to choose", 18.0);
        }
    }
}

/// The stop after a screen's last control: back to the list.
fn controls_stop(screen: &Screen, canvas: &mut Canvas) {
    header(canvas, &screen.title, "Controls");
    canvas.ring(C, 266.0, 77.0, 6.0, ACCENT);
    // A chevron pointing left.
    canvas.line(C + 10.0, 236.0, C - 18.0, 266.0, 10.0, FG);
    canvas.line(C - 18.0, 266.0, C + 10.0, 296.0, 10.0, FG);
    hint(canvas, 392.0, "Click for all controls");
}

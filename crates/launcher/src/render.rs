//! Draws the launcher on the round face, in the apps' shared look
//! (nest_ui::look). The list is a row of icons that slides left and right,
//! as the Q-SYS surface's Controls list: the entry in the middle large with
//! its name, its neighbours smaller and fainter, dots for where it is.

use nest_ui::canvas::{mix, Canvas, Weight};
use nest_ui::look::{dots, drum, edge, status, Motion, ACCENT, BG, C, DIM, DIM2, EDIT, FG, RED, TRACK};

use crate::home::{Entry, Home, Mode, Row, BUMP_MS, ROWS};
use crate::time::From;

/// How far apart the list's icons sit, centre to centre.
const STEP: f32 = 190.0;
/// The middle icon's size, as a part of an icon's drawing (`icon`).
const ICON_SCALE: f32 = 1.76;
/// How far down the icons are centred: a little above the middle, for the
/// name below.
const ICON_Y: f32 = 223.0;
/// How far across an app's own picture is, before scaling: as the disc.
const PICTURE: f32 = 104.0;

/// Draws frames that follow on from each other, for animation.
#[derive(Default)]
pub struct Renderer {
    motion: Motion,
}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer::default()
    }

    /// Draws the launcher as at now_ms; returns whether something is still
    /// moving (so another frame is wanted soon).
    pub fn frame(&mut self, home: &Home, canvas: &mut Canvas, now_ms: u64) -> bool {
        self.motion.start(now_ms);
        draw(home, canvas, &mut self.motion);
        self.motion.moving
    }
}

fn draw(home: &Home, canvas: &mut Canvas, m: &mut Motion) {
    canvas.clear(BG);
    if home.asleep {
        return;
    }
    match &home.mode {
        Mode::List => list(home, canvas, m),
        Mode::Settings { row, editing } => settings(home, *row, *editing, canvas, m),
        Mode::Info => info(home, canvas),
        Mode::Notice { title, detail, .. } => {
            status(canvas, title, detail);
            hint(canvas, 400.0, "Click to go back");
        }
    }
    canvas.mask_round();
}

fn hint(canvas: &mut Canvas, y: f32, text: &str) {
    canvas.text_centred(C, y, text, 19.0, Weight::Regular, 300.0, DIM);
}

/// An app's initials, for its icon: the first letter of up to two words.
fn initials(name: &str) -> String {
    let words: Vec<&str> =
        name.split(|c: char| c.is_whitespace() || c == '-' || c == '_').filter(|w| !w.is_empty()).collect();
    match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect::<String>(),
        [a, b, ..] => a.chars().take(1).chain(b.chars().take(1)).collect(),
    }
    .to_uppercase()
}

fn list(home: &Home, canvas: &mut Canvas, m: &mut Motion) {
    let entries = home.entries();
    let at = home.focus.min(entries.len() - 1);
    let pos = m.slide("apps", entries.len(), at);
    // The bounce: a push the way it was turned, and back.
    let push = home.bump.map_or(0.0, |(dir, t)| {
        let f = (m.now_ms.saturating_sub(t) as f32 / BUMP_MS as f32).clamp(0.0, 1.0);
        m.moving = true;
        -(dir as f32) * 22.0 * (f * std::f32::consts::PI).sin()
    });
    for (k, &e) in entries.iter().enumerate() {
        let o = k as f32 - pos;
        if o.abs() > 1.6 {
            continue;
        }
        let x = C + o * STEP + push;
        let near = (1.0 - o.abs()).clamp(0.0, 1.0);
        let scale = ICON_SCALE * (0.55 + 0.45 * near);
        let fade = ((1.6 - o.abs()) / 0.6).clamp(0.0, 1.0);
        let rgb = mix(BG, mix(DIM2, FG, near), fade);
        let accent = mix(BG, mix(DIM2, ACCENT, near), fade);
        let picture = match e {
            Entry::App(i) => home.catalog.apps[i].icon.clone(),
            _ => None,
        };
        match picture {
            Some(p) => canvas.image(&p, x, ICON_Y, PICTURE * scale, (0.4 + 0.6 * near) * fade),
            None => icon(home, canvas, e, x, ICON_Y, scale, rgb, accent),
        }
    }
    let (title, note) = match entries[at] {
        Entry::App(i) => {
            let app = &home.catalog.apps[i];
            (app.name.clone(), app.problem.as_ref().map(|_| "Not installed"))
        }
        Entry::Settings => ("Settings".into(), None),
        Entry::Info => ("Info".into(), None),
    };
    canvas.text_centred(C, 347.0, &title, 32.0, Weight::Bold, 330.0, FG);
    if let Some(note) = note {
        canvas.text_centred(C, 384.0, note, 20.0, Weight::Regular, 300.0, RED);
    }
    dots(at, entries.len(), canvas);
}

/// The icon of entry `e` centred on (cx, cy), `scale` of its full size
/// (about 120 across), in rgb with its lively part in accent.
#[allow(clippy::too_many_arguments)]
fn icon(home: &Home, canvas: &mut Canvas, e: Entry, cx: f32, cy: f32, scale: f32, rgb: u32, accent: u32) {
    let s = scale;
    match e {
        Entry::App(i) => {
            // A disc in the accent with the app's initials.
            let app = &home.catalog.apps[i];
            let fill = if app.problem.is_some() { mix(BG, rgb, 0.25) } else { mix(BG, accent, 0.85) };
            canvas.disc(cx, cy, 52.0 * s, fill);
            canvas.text_centred(cx, cy, &initials(&app.name), 40.0 * s, Weight::Bold, 90.0 * s, mix(BG, rgb, 0.95));
        }
        Entry::Settings => {
            // A gear: a ring with eight teeth around a hole.
            canvas.ring(cx, cy, 30.0 * s, 14.0 * s, rgb);
            for k in 0..8 {
                let a = (k as f32 * 45.0).to_radians();
                let (sin, cos) = a.sin_cos();
                canvas.line(
                    cx + 36.0 * s * cos,
                    cy + 36.0 * s * sin,
                    cx + 50.0 * s * cos,
                    cy + 50.0 * s * sin,
                    13.0 * s,
                    rgb,
                );
            }
            canvas.disc(cx, cy, 9.0 * s, accent);
        }
        Entry::Info => {
            // An "i" in a ring.
            canvas.ring(cx, cy, 46.0 * s, 8.0 * s, rgb);
            canvas.disc(cx, cy - 22.0 * s, 6.5 * s, accent);
            canvas.line(cx, cy - 4.0 * s, cx, cy + 26.0 * s, 11.0 * s, rgb);
        }
    }
}

fn row_text(home: &Home, row: Row) -> String {
    match row {
        Row::Brightness => format!("Brightness  {}%", home.state.brightness),
        Row::ScreenOff => format!("Screen off  {}", home.state.screen_off.label()),
        Row::TimeZone => match home.state.zone() {
            None => "Zone  Not set".into(),
            Some(z) => format!("Zone  {}", z.name.as_deref().map_or_else(|| utc_offset(&z.rule), crate::zones::label)),
        },
        Row::Back => "Back".into(),
    }
}

/// Where the zone in use came from, for the hint under Settings.
fn zone_source(home: &Home) -> &'static str {
    match home.state.zone().map(|z| z.from) {
        None => "UTC until one is found",
        Some(From::Manual) => "Picked here",
        Some(From::Unit) => "From the thermostat",
        Some(From::Network) => "From the network",
    }
}

/// A zone with no name, by its standard offset: `UTC-6`, `UTC+5:30`.
fn utc_offset(rule: &str) -> String {
    let Some(s) = nest_ui::clock::Zone::parse(rule).map(|z| z.std_offset_s()) else { return "UTC".into() };
    let (sign, s) = if s < 0 { ('-', -s) } else { ('+', s) };
    match (s / 3600, s / 60 % 60) {
        (0, 0) => "UTC".into(),
        (h, 0) => format!("UTC{sign}{h}"),
        (h, m) => format!("UTC{sign}{h}:{m:02}"),
    }
}

fn settings(home: &Home, row: usize, editing: bool, canvas: &mut Canvas, m: &mut Motion) {
    // Brightness is edited on the edge arc, which the title would sit under.
    let arc = editing && ROWS[row] == Row::Brightness;
    if arc {
        let f = m.edge("brightness", home.state.brightness as f32 / 100.0);
        edge(canvas, f, EDIT, true);
    } else {
        canvas.text_centred(C, 80.0, "Settings", 30.0, Weight::Bold, 300.0, FG);
    }
    let rows: Vec<String> = ROWS.iter().map(|&r| row_text(home, r)).collect();
    let pos = m.drum("settings", rows.len(), row);
    drum(canvas, &rows, pos, TRACK, if editing { EDIT } else { FG });
    let help = match (editing, ROWS[row]) {
        (true, _) => "Turn to change, click when done",
        (false, Row::Back) => "Click to go back",
        (false, _) => "Click to change",
    };
    // Above the arc's ends when it is shown.
    let y = if arc { 366.0 } else { 392.0 };
    if ROWS[row] == Row::TimeZone {
        hint(canvas, y - 26.0, zone_source(home));
    }
    hint(canvas, y, help);
}

fn info(home: &Home, canvas: &mut Canvas) {
    canvas.text_centred(C, 70.0, "Info", 30.0, Weight::Bold, 300.0, FG);
    let mut rows: Vec<(String, String)> =
        home.catalog.skipped.iter().map(|(id, why)| (format!("Not an app: {id}"), why.clone())).collect();
    rows.extend(home.info.iter().cloned());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{App, Catalog};
    use crate::state::State;
    use nest_ui::canvas::FACE;

    fn home() -> Home {
        let app = |id: &str, name: &str| App {
            id: id.into(),
            name: name.into(),
            exec: "/bin/true".into(),
            args: vec![],
            dir: "/tmp".into(),
            problem: None,
            icon: None,
        };
        let catalog = Catalog { apps: vec![app("qsys", "Q-SYS"), app("avc", "Open AVC")], skipped: vec![] };
        Home::new(catalog, State::default(), 0)
    }

    fn lit(c: &Canvas) -> usize {
        (0..FACE).flat_map(|y| (0..FACE).map(move |x| (x, y))).filter(|&(x, y)| c.get(x, y) != 0).count()
    }

    #[test]
    fn initials_of_one_or_more_words() {
        assert_eq!(initials("Q-SYS"), "QS");
        assert_eq!(initials("Open AVC"), "OA");
        assert_eq!(initials("crestron"), "CR");
        assert_eq!(initials(""), "?");
    }

    #[test]
    fn time_zone_row_says_where_it_came_from() {
        use crate::time::{Found, From};
        let mut h = home();
        assert_eq!((row_text(&h, Row::TimeZone), zone_source(&h)), ("Zone  Not set".into(), "UTC until one is found"));
        let chicago = "CST6CDT,M3.2.0,M11.1.0".to_owned();
        h.state.tz_found = Some(Found { name: Some("America/Chicago".into()), rule: chicago, from: From::Network });
        assert_eq!((row_text(&h, Row::TimeZone), zone_source(&h)), ("Zone  US Central".into(), "From the network"));
        h.state.tz_found = Some(Found { name: None, rule: "<+0530>-5:30".into(), from: From::Unit });
        assert_eq!((row_text(&h, Row::TimeZone), zone_source(&h)), ("Zone  UTC+5:30".into(), "From the thermostat"));
        h.state.tz_found = Some(Found { name: None, rule: "CST6CDT,M3.2.0,M11.1.0".into(), from: From::Unit });
        assert_eq!(row_text(&h, Row::TimeZone), "Zone  UTC-6");
        h.state.tz = Some("Asia/Tokyo".into());
        assert_eq!((row_text(&h, Row::TimeZone), zone_source(&h)), ("Zone  Japan".into(), "Picked here"));
    }

    #[test]
    fn every_zone_row_fits_the_drum() {
        // The drum's middle row is 320 wide and shrinks text to 70% of 40.
        let canvas = Canvas::new(FACE);
        let mut h = home();
        for (_, name) in crate::zones::SHORT {
            h.state.tz = Some((*name).into());
            let text = row_text(&h, Row::TimeZone);
            assert!(canvas.fonts.width(&text, 28.0, Weight::Bold) <= 320.0, "{text}");
        }
    }

    #[test]
    fn draws_every_page_and_nothing_asleep() {
        let mut h = home();
        let mut canvas = Canvas::new(FACE);
        let mut r = Renderer::new();
        for mode in [
            Mode::List,
            Mode::Settings { row: 0, editing: true },
            Mode::Settings { row: 2, editing: false },
            Mode::Info,
            Mode::Notice { title: "Q-SYS stopped".into(), detail: "exit status 1".into(), until_ms: 1 },
        ] {
            h.mode = mode.clone();
            r.frame(&h, &mut canvas, 0);
            assert!(lit(&canvas) > 1000, "{mode:?} drew little");
        }
        h.asleep = true;
        r.frame(&h, &mut canvas, 0);
        assert_eq!(lit(&canvas), 0);
    }
}

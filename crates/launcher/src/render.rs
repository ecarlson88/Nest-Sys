//! Draws the launcher on the round face, in the apps' shared look
//! (nest_ui::look). The list is a row of icons that slides left and right,
//! as the Q-SYS surface's Controls list: the entry in the middle large with
//! its name, its neighbours smaller and fainter, dots for where it is.

use nest_ui::canvas::{mix, Canvas, Weight};
use nest_ui::look::{dots, drum_ends, edge, status, Motion, ACCENT, BG, C, DIM, DIM2, EDIT, FG, RED, TRACK};

use crate::home::{Entry, Home, Mode, Row, BUMP_MS, ROWS};
use crate::shelf::{Can, Row as ShelfRow};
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
        Mode::GetApps { row } => get_apps(home, *row, canvas, m),
        Mode::GetApp { id, confirm, back } => get_app(home, id, *confirm, *back, canvas),
        Mode::Wifi { .. }
        | Mode::SavedList { .. }
        | Mode::Keyboard { .. }
        | Mode::Joining { .. }
        | Mode::Joined { .. } => status(canvas, "Wi-Fi", ""),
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
        let marked = match e {
            Entry::App(i) => home.shelf.has_update(&home.catalog.apps[i]),
            Entry::GetApps => home.shelf.updates(&home.catalog) > 0,
            _ => false,
        };
        if marked {
            // A dot at the top right: a newer version is in Get apps.
            let (dx, dy) = (x + 40.0 * scale, ICON_Y - 40.0 * scale);
            canvas.disc(dx, dy, 13.0 * scale, BG);
            canvas.disc(dx, dy, 9.0 * scale, accent);
        }
    }
    let (title, note): (String, Option<(String, u32)>) = match entries[at] {
        Entry::App(i) => {
            let app = &home.catalog.apps[i];
            let note = match (&app.problem, home.shelf.has_update(app)) {
                (Some(_), _) => Some(("Not installed".to_owned(), RED)),
                (None, true) => Some(("Update in Get apps".to_owned(), ACCENT)),
                (None, false) => None,
            };
            (app.name.clone(), note)
        }
        Entry::GetApps => {
            let note = match home.shelf.updates(&home.catalog) {
                0 => None,
                1 => Some(("1 update".to_owned(), ACCENT)),
                n => Some((format!("{n} updates"), ACCENT)),
            };
            ("Get apps".into(), note)
        }
        Entry::Settings => ("Settings".into(), None),
        Entry::Info => ("Info".into(), None),
    };
    canvas.text_centred(C, 347.0, &title, 32.0, Weight::Bold, 330.0, FG);
    if let Some((note, colour)) = note {
        canvas.text_centred(C, 384.0, &note, 20.0, Weight::Regular, 300.0, colour);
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
        Entry::GetApps => {
            // An arrow down into a tray.
            canvas.line(cx, cy - 44.0 * s, cx, cy + 10.0 * s, 11.0 * s, accent);
            canvas.line(cx - 22.0 * s, cy - 12.0 * s, cx, cy + 12.0 * s, 11.0 * s, accent);
            canvas.line(cx + 22.0 * s, cy - 12.0 * s, cx, cy + 12.0 * s, 11.0 * s, accent);
            canvas.line(cx - 42.0 * s, cy + 14.0 * s, cx - 42.0 * s, cy + 40.0 * s, 10.0 * s, rgb);
            canvas.line(cx - 42.0 * s, cy + 40.0 * s, cx + 42.0 * s, cy + 40.0 * s, 10.0 * s, rgb);
            canvas.line(cx + 42.0 * s, cy + 40.0 * s, cx + 42.0 * s, cy + 14.0 * s, 10.0 * s, rgb);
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
        Row::Sounds => format!("Sounds  {}", if home.state.sounds { "On" } else { "Off" }),
        Row::Beta => format!("Beta apps  {}", if home.state.beta { "On" } else { "Off" }),
        Row::Wifi => "Wi-Fi".into(),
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
    let pos = m.slide("settings", rows.len(), row);
    drum_ends(canvas, &rows, pos, TRACK, if editing { EDIT } else { FG });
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

/// The widest a row's state line is drawn: a beta's, with two four-number
/// versions, still fits where the face is narrowest under the list.
const ROW_STATE_W: f32 = 360.0;

/// A row of Get apps in a line: what is here and what the catalog has.
fn row_state(row: &ShelfRow) -> (String, u32) {
    let installed = row.installed.as_deref().unwrap_or("-");
    let available = match (&row.available, row.beta) {
        (Some(v), true) => format!("{v} beta"),
        (Some(v), false) => v.clone(),
        (None, _) => "-".into(),
    };
    match &row.can {
        Can::Install => (format!("Not installed, {available} to get"), DIM),
        Can::Update => (format!("{installed}, update to {available}"), ACCENT),
        Can::Remove if row.available.is_none() && row.beta_only => (format!("{installed}, beta only"), DIM),
        Can::Remove if row.available.is_none() => (format!("{installed}, not in the catalog"), DIM),
        Can::Remove => (format!("Installed {installed}"), DIM),
        Can::NeedsLauncher(min) => (format!("{available} needs launcher {min}"), DIM),
        Can::LauncherOverSsh => (format!("{installed}, {available} goes on over SSH"), ACCENT),
        Can::Nothing => (format!("Up to date, {installed}"), DIM),
    }
}

/// How the catalog stands, in a line.
fn catalog_state(home: &Home) -> (String, u32) {
    let shelf = &home.shelf;
    match (&shelf.error, &shelf.published) {
        _ if shelf.checking => ("Checking for apps…".into(), DIM),
        (Some(why), _) => (why.clone(), RED),
        (None, None) => ("Not checked yet".into(), DIM),
        (None, Some(_)) => ("Click an app to get or remove it".into(), DIM),
    }
}

fn get_apps(home: &Home, row: usize, canvas: &mut Canvas, m: &mut Motion) {
    canvas.text_centred(C, 80.0, "Get apps", 30.0, Weight::Bold, 300.0, FG);
    let rows = home.shelf.rows(&home.catalog);
    let mut names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    names.push("Back".into());
    let row = row.min(names.len() - 1);
    let pos = m.slide("get-apps", names.len(), row);
    drum_ends(canvas, &names, pos, TRACK, FG);
    if let Some(r) = rows.get(row) {
        let (text, colour) = row_state(r);
        canvas.text_centred(C, 384.0, &text, 20.0, Weight::Regular, ROW_STATE_W, colour);
    }
    let (text, colour) = if row == rows.len() { ("Click to go back".to_owned(), DIM) } else { catalog_state(home) };
    canvas.text_centred(C, 416.0, &text, 19.0, Weight::Regular, 300.0, colour);
}

fn get_app(home: &Home, id: &str, confirm: bool, back: bool, canvas: &mut Canvas) {
    let rows = home.shelf.rows(&home.catalog);
    let row = rows.iter().find(|r| r.id == id);
    let job = home.shelf.job.as_ref();
    let said = home.shelf.said.as_ref().filter(|(of, _)| of == id).map(|(_, result)| result);
    let name = row.map(|r| r.name.as_str()).or(job.filter(|j| j.id == id).map(|j| j.name.as_str())).unwrap_or(id);
    canvas.text_centred(C, 100.0, name, 34.0, Weight::Bold, 330.0, FG);
    if let Some(summary) = row.and_then(|r| r.summary.as_deref()) {
        for (i, line) in canvas.fonts.wrap(summary, 20.0, Weight::Regular, 320.0, 2).iter().enumerate() {
            canvas.text_centred(C, 148.0 + 27.0 * i as f32, line, 20.0, Weight::Regular, 340.0, DIM);
        }
    }
    if let Some(r) = row {
        let (text, colour) = row_state(r);
        canvas.text_centred(C, 222.0, &text, 20.0, Weight::Regular, ROW_STATE_W, colour);
    }

    // The one action, or what is under way.
    let (action, colour, pill) = match (job, row) {
        (Some(j), _) if j.id == id => {
            let text = if j.removing {
                "Removing…".to_owned()
            } else if j.installing {
                "Installing…".to_owned()
            } else {
                let fraction = if j.total == 0 { 0.0 } else { j.done as f32 / j.total as f32 };
                edge(canvas, fraction.clamp(0.0, 1.0), ACCENT, false);
                format!("Downloading {}%", (fraction * 100.0).round() as u32)
            };
            (text, FG, None)
        }
        (Some(j), _) => (format!("Busy with {}", j.name), DIM, None),
        (None, None) => ("Not in the catalog".to_owned(), DIM, None),
        (None, Some(r)) => match &r.can {
            Can::Install => ("Install".to_owned(), FG, Some(ACCENT)),
            Can::Update => ("Update".to_owned(), FG, Some(ACCENT)),
            Can::Remove if confirm => ("Click again to remove".to_owned(), FG, Some(RED)),
            Can::Remove => ("Remove".to_owned(), FG, Some(TRACK)),
            Can::NeedsLauncher(min) => (format!("Needs launcher {min}"), DIM, None),
            Can::LauncherOverSsh => ("Update it over SSH".to_owned(), DIM, None),
            Can::Nothing => ("Up to date".to_owned(), DIM, None),
        },
    };
    // The action, then Back under it; the one chosen is outlined.
    let on_back = back || !home.get_app_has_action(id);
    match pill {
        Some(fill) => pill_button(canvas, 292.0, &action, fill, !on_back),
        None => canvas.text_centred(C, 292.0, &action, 28.0, Weight::Bold, 300.0, colour),
    }
    pill_button(canvas, 360.0, "Back", TRACK, on_back);

    match said {
        Some(Ok(version)) if version.is_empty() => hint(canvas, 418.0, "Removed"),
        // The state line above says what is installed now.
        Some(Ok(_)) => {}
        Some(Err(why)) => {
            for (i, line) in canvas.fonts.wrap(why, 19.0, Weight::Regular, 280.0, 2).iter().enumerate() {
                canvas.text_centred(C, 412.0 + 24.0 * i as f32, line, 19.0, Weight::Regular, 300.0, RED);
            }
        }
        None => {}
    }
}

/// A pill with `text` centred at `y`, filled `fill`; `chosen` outlines it,
/// for the one a click would do.
fn pill_button(canvas: &mut Canvas, y: f32, text: &str, fill: u32, chosen: bool) {
    let half = (canvas.fonts.width(text, 28.0, Weight::Bold) / 2.0 + 10.0).min(150.0);
    if chosen {
        canvas.line(C - half, y, C + half, y, 66.0, FG);
    }
    canvas.line(C - half, y, C + half, y, 60.0, fill);
    canvas.text_centred(C, y, text, 28.0, Weight::Bold, 300.0, FG);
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
            version: None,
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
    fn beta_row_says_on_or_off_and_beta_rows_say_beta() {
        let mut h = home();
        assert_eq!(row_text(&h, Row::Beta), "Beta apps  Off");
        h.state.beta = true;
        assert_eq!(row_text(&h, Row::Beta), "Beta apps  On");
        let row = ShelfRow {
            id: "hello".into(),
            name: "Hello".into(),
            summary: None,
            installed: None,
            available: Some("0.2.0.417".into()),
            can: Can::Install,
            entry: None,
            beta: true,
            beta_only: false,
        };
        assert_eq!(row_state(&row).0, "Not installed, 0.2.0.417 beta to get");
        let row = ShelfRow { installed: Some("0.2.0".into()), can: Can::Update, ..row };
        assert_eq!(row_state(&row).0, "0.2.0, update to 0.2.0.417 beta");
        let row = ShelfRow { beta: false, available: Some("0.2.1".into()), ..row };
        assert_eq!(row_state(&row).0, "0.2.0, update to 0.2.1");
        let hidden = ShelfRow { available: None, can: Can::Remove, beta_only: true, ..row.clone() };
        assert_eq!(row_state(&hidden).0, "0.2.0, beta only");
        let gone = ShelfRow { beta_only: false, ..hidden };
        assert_eq!(row_state(&gone).0, "0.2.0, not in the catalog");
        let row =
            ShelfRow { installed: Some("0.2.0.417".into()), available: Some("0.2.0.418".into()), beta: true, ..row };
        let canvas = Canvas::new(FACE);
        assert!(canvas.fonts.width(&row_state(&row).0, 20.0, Weight::Regular) <= ROW_STATE_W);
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

    #[test]
    fn draws_get_apps_its_pages_and_the_update_dot() {
        use crate::package::published::Published;
        use crate::shelf::Job;
        let mut h = home();
        h.catalog.apps[0].version = Some("1.0".into());
        let json = serde_json::json!({ "format": 2, "serial": 1, "apps": [
            { "id": "qsys", "channel": "stable", "name": "Q-SYS", "version": "2.0", "size": 10, "summary": "Control a Q-SYS design",
              "url": "https://x.test/qsys.nestapp", "sha256": "0".repeat(64) },
            { "id": "timer", "channel": "stable", "name": "Timer", "version": "1.0", "size": 10,
              "url": "https://x.test/timer.nestapp", "sha256": "0".repeat(64) } ] });
        h.shelf.published = Some(Published::parse(json.to_string().as_bytes()).unwrap());
        let mut canvas = Canvas::new(FACE);
        let mut r = Renderer::new();

        // The list: the dot is drawn over Q-SYS's icon, at its top right.
        h.focus = 0;
        r.frame(&h, &mut canvas, 0);
        let marked = canvas.get(240 + 70, 223 - 70);
        h.shelf.published = None;
        r.frame(&h, &mut canvas, 0);
        assert_ne!(marked, canvas.get(240 + 70, 223 - 70), "the update dot");
        h.shelf.published = Some(Published::parse(json.to_string().as_bytes()).unwrap());

        for mode in [
            Mode::GetApps { row: 0 },
            Mode::GetApps { row: 9 },
            Mode::GetApp { id: "qsys".into(), confirm: false, back: false },
            Mode::GetApp { id: "avc".into(), confirm: true, back: false },
            Mode::GetApp { id: "gone".into(), confirm: false, back: false },
        ] {
            h.mode = mode.clone();
            r.frame(&h, &mut canvas, 0);
            assert!(lit(&canvas) > 1000, "{mode:?} drew little");
        }
        h.shelf.job = Some(Job {
            id: "qsys".into(),
            name: "Q-SYS".into(),
            removing: false,
            done: 5,
            total: 10,
            installing: false,
        });
        h.shelf.error = Some("Can't reach the server".into());
        h.mode = Mode::GetApp { id: "qsys".into(), confirm: false, back: false };
        r.frame(&h, &mut canvas, 0);
        assert!(lit(&canvas) > 1000);
    }
}

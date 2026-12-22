//! The screens: setup's QR code, the menu and its lists on a drum, the
//! keyboard round the top, the playing screen (player, artist and title on
//! top, round art with its progress ring, previous / play-pause / next
//! along the bottom, volume on the left, the menu and the player list on
//! the right), volume, the player list, and whole-face messages; the exit
//! arc over all while the click is held.

use crate::api::PlayState;
use crate::app::{player_label, App, Control, Screen};
use crate::browse::{Node, Row};
use crate::keyboard::{Key, KEYS, MAX_TEXT};
use crate::net::List;
use crate::qr::Qr;
use nest_ui::canvas::{mix, Canvas, Fonts, Weight};
use nest_ui::look::{self, ACCENT, BG, C, DIM, DIM2, FG, TRACK};

pub const TITLE: &str = "Music Assistant";
pub const PLAYER_Y: f32 = 52.0;
pub const PLAYER_SIZE: f32 = 18.0;
pub const ARTIST_Y: f32 = 82.0;
pub const ARTIST_SIZE: f32 = 22.0;
pub const TRACK_Y: f32 = 114.0;
pub const TRACK_SIZE: f32 = 28.0;
pub const ROW_MARGIN: f32 = 20.0;
pub const ART_CENTRE: (f32, f32) = (240.0, 250.0);
pub const ART_R: f32 = 96.0;
pub const RING_R: f32 = 97.0;
pub const RING_W: f32 = 10.0;
pub const ICON: f32 = 28.0;
pub const SELECT_R: f32 = 30.0;
/// How far the art fades on the volume screen.
const VOLUME_FADE: f32 = 0.15;
/// A list's title, above the drum.
const LIST_TITLE_Y: f32 = 70.0;
/// Pixels a QR module takes: a whole number, so its edges are exact.
pub const QR_MODULE_PX: usize = 4;
const QR_Y: usize = 236;
/// The keyboard: keys on an arc round the top, the text in the middle.
const KEYS_R: f32 = 186.0;
const KEY_STEP_DEG: f32 = 15.0;
const KEYS_SHOWN_DEG: f32 = 75.0;

/// The circle's chord at height y, less `margin` on each side (0 outside).
pub fn chord(y: f32, margin: f32) -> f32 {
    let dy = y - C;
    let half = (C * C - dy * dy).max(0.0).sqrt();
    (2.0 * (half - margin)).max(0.0)
}

pub fn control_at(c: Control) -> (f32, f32) {
    match c {
        Control::Volume => (62.0, ART_CENTRE.1),
        Control::Previous => (148.0, 396.0),
        Control::PlayPause => (240.0, 422.0),
        Control::Next => (332.0, 396.0),
        Control::Menu => (400.0, 330.0),
        Control::Players => (418.0, ART_CENTRE.1),
    }
}

/// `text` as it fits in `width`: whole, or cut short with an ellipsis; an
/// empty name is "Unknown".
pub fn row_text(fonts: &Fonts, text: &str, size: f32, w: Weight, width: f32) -> String {
    let text = if text.trim().is_empty() { "Unknown" } else { text };
    fonts.fit(text, size, w, width)
}

fn row(canvas: &mut Canvas, text: &str, y: f32, size: f32, w: Weight, rgb: u32) {
    let width = chord(y, ROW_MARGIN);
    let fitted = row_text(&canvas.fonts, text, size, w, width);
    canvas.text_centred(C, y, &fitted, size, w, width, rgb);
}

/// What changes the picture: draw again only when this does.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    screen: Screen,
    setup_url: Option<String>,
    title: String,
    rows: Vec<String>,
    cursor: usize,
    loading: bool,
    letter: Option<char>,
    keys: Option<(usize, String)>,
    player: Option<String>,
    track: Option<(String, String)>,
    playing: bool,
    volume: Option<u8>,
    controls: Vec<Control>,
    focus: Control,
    art: bool,
    second: Option<u64>,
    held: Option<u64>,
}

pub fn shown(app: &App, setup_url: Option<&str>, now_ms: u64) -> Shown {
    let p = app.player();
    let media = p.and_then(|p| p.media.as_ref());
    Shown {
        screen: app.screen(),
        setup_url: setup_url.map(str::to_string),
        title: list_title(app),
        rows: app.rows(),
        cursor: app.cursor(),
        loading: app.browse().top().loading(),
        letter: app.jump_letter(now_ms),
        keys: app.keyboard().map(|k| (k.at, k.text.clone())),
        player: p.map(player_label),
        track: media.map(|m| (m.title.clone(), m.artist.clone())),
        playing: p.is_some_and(|p| p.state == PlayState::Playing),
        volume: p.and_then(|p| p.volume),
        controls: app.controls(),
        focus: app.selected(),
        art: app.art().is_some(),
        second: app.progress(now_ms).map(|(at, _)| at / 1000),
        // The exit arc moves while held: every frame differs.
        held: app.held_ms().map(|_| now_ms),
    }
}

/// What the list shown is, above it.
fn list_title(app: &App) -> String {
    let top = app.browse().top();
    match &top.node {
        Node::Menu => app.player().map_or_else(|| TITLE.to_string(), |p| format!("On {}", player_label(p))),
        Node::Favorites => "Favorites".into(),
        Node::Library => "Library".into(),
        Node::List(list) => match list {
            List::Library { kind, .. } => kind.plural().into(),
            List::AlbumTracks(i) | List::PlaylistTracks(i) | List::ArtistAlbums(i) => i.name.clone(),
            List::Recent => "Recent".into(),
            List::Search(text) => format!("“{text}”"),
        },
    }
}

/// Draws the screen at `now_ms`; `setup_url` is the setup page's, while it runs.
pub fn draw(app: &App, canvas: &mut Canvas, setup_url: Option<&str>, now_ms: u64) {
    canvas.clear(BG);
    match app.screen() {
        Screen::Setup => setup(app, canvas, setup_url),
        Screen::Finding => look::status(canvas, TITLE, "Looking for Music Assistant…"),
        Screen::Problem(p) => look::status(canvas, TITLE, p.message()),
        Screen::Menu => menu(app, canvas, now_ms),
        Screen::Search => keyboard(app, canvas),
        Screen::Players => players(app, canvas),
        Screen::Playing => playing(app, canvas, now_ms, Some(app.selected()), false),
        Screen::Volume => playing(app, canvas, now_ms, None, true),
    }
    canvas.mask_round();
    if let Some(held) = app.held_ms() {
        look::exit_arc(canvas, look::exit_progress(held, now_ms), "Hold to exit");
    }
}

fn setup(app: &App, canvas: &mut Canvas, url: Option<&str>) {
    let Some(qr) = url.and_then(Qr::new) else {
        look::status(canvas, TITLE, "Starting setup…");
        return;
    };
    canvas.text_centred(C, 78.0, "Scan to sign in to", 20.0, Weight::Regular, 300.0, DIM);
    canvas.text_centred(C, 104.0, TITLE, 24.0, Weight::Bold, 320.0, FG);
    let image = qr.image(QR_MODULE_PX);
    let side = image.width();
    let left = (nest_ui::canvas::FACE - side) / 2;
    let top = QR_Y - side / 2;
    canvas.image(&image, (left + side / 2) as f32, (top + side / 2) as f32, side as f32, 1.0);
    let under = app.found_server().map_or_else(|| "Use a long-lived token".to_string(), |s| format!("Server {s}"));
    let y = (QR_Y + side / 2) as f32 + 28.0;
    row(canvas, &under, y, 18.0, Weight::Regular, DIM);
}

fn menu(app: &App, canvas: &mut Canvas, now_ms: u64) {
    let title = list_title(app);
    row(
        canvas,
        &title,
        LIST_TITLE_Y,
        22.0,
        Weight::Regular,
        if app.browse().top().node == Node::Menu { ACCENT } else { DIM },
    );
    let top = app.browse().top();
    let rows: Vec<String> = top
        .rows()
        .iter()
        .map(|r| match r {
            Row::Heading(h) => format!("— {h} —"),
            other => other.label(),
        })
        .collect();
    look::drum_ends(canvas, &rows, top.at as f32, mix(BG, ACCENT, 0.25), FG);
    if top.loading() {
        canvas.text_centred(C, 410.0, "Loading…", 20.0, Weight::Regular, 200.0, DIM);
    }
    if let Some(letter) = app.jump_letter(now_ms) {
        canvas.disc(C, C, 70.0, mix(BG, TRACK, 0.9));
        canvas.text_centred(C, C, &letter.to_string(), 96.0, Weight::Bold, 140.0, FG);
    }
}

fn players(app: &App, canvas: &mut Canvas) {
    if app.players().is_empty() {
        look::status(canvas, "Players", "Looking for players…");
        return;
    }
    canvas.text_centred(C, LIST_TITLE_Y, "Play on", 22.0, Weight::Regular, 300.0, DIM);
    look::drum_ends(canvas, &app.rows(), app.cursor() as f32, mix(BG, ACCENT, 0.25), FG);
}

fn key_label(key: Key) -> String {
    match key {
        Key::Char(' ') => "space".into(),
        Key::Char(c) => c.to_string(),
        Key::Delete => "⌫".into(),
        Key::Done => "Search".into(),
        Key::Back => "‹ Back".into(),
    }
}

fn keyboard(app: &App, canvas: &mut Canvas) {
    let Some(k) = app.keyboard() else { return };
    let n = KEYS.len() as i64;
    // The keys round the top, the one to type in the middle and largest.
    for o in -6i64..=6 {
        let deg = o as f32 * KEY_STEP_DEG;
        if deg.abs() > KEYS_SHOWN_DEG {
            continue;
        }
        let key = KEYS[(k.at as i64 + o).rem_euclid(n) as usize];
        let label = key_label(key);
        let a = (deg - 90.0).to_radians();
        let (x, y) = (C + KEYS_R * a.cos(), C + KEYS_R * a.sin());
        let near = 1.0 - deg.abs() / (KEYS_SHOWN_DEG + KEY_STEP_DEG);
        let word = label.chars().count() > 1;
        let size = if o == 0 { 34.0 } else { 22.0 } * if word { 0.7 } else { 1.0 };
        let done_off = key == Key::Done && k.text.trim().is_empty();
        let colour = match () {
            _ if done_off => DIM2,
            _ if o == 0 => ACCENT,
            _ => mix(BG, FG, near),
        };
        canvas.text_centred(x, y, &label, size, Weight::Bold, 90.0, colour);
    }
    canvas.text_centred(C, 176.0, "Search", 22.0, Weight::Regular, 300.0, DIM);
    // The end of what is typed, as much as fits, and a cursor.
    let mut shown: String = k.text.clone();
    while canvas.fonts.width(&shown, 32.0, Weight::Bold) > 300.0 {
        shown.remove(0);
    }
    canvas.line(110.0, 240.0, 370.0, 240.0, 64.0, TRACK);
    canvas.text_centred(C, 240.0, &format!("{shown}_"), 32.0, Weight::Bold, 320.0, FG);
    let help = match k.key() {
        Key::Done if k.text.trim().is_empty() => "Type something first".to_string(),
        Key::Done => "Click to search".into(),
        Key::Delete => "Click to delete".into(),
        Key::Back => "Click to go back".into(),
        Key::Char(_) => format!("{} of {MAX_TEXT}", k.text.chars().count()),
    };
    canvas.text_centred(C, 300.0, &help, 18.0, Weight::Regular, 300.0, DIM);
}

fn playing(app: &App, canvas: &mut Canvas, now_ms: u64, focus: Option<Control>, volume_mode: bool) {
    let p = app.player();
    let media = p.and_then(|p| p.media.as_ref());
    let fade = if volume_mode { VOLUME_FADE } else { 1.0 };
    row(canvas, &p.map_or_else(String::new, player_label), PLAYER_Y, PLAYER_SIZE, Weight::Bold, ACCENT);
    match media {
        Some(m) => {
            if !m.artist.is_empty() {
                row(canvas, &m.artist, ARTIST_Y, ARTIST_SIZE, Weight::Regular, DIM);
            }
            row(canvas, &m.title, TRACK_Y, TRACK_SIZE, Weight::Bold, FG);
        }
        None => row(canvas, "Nothing playing", TRACK_Y, TRACK_SIZE, Weight::Bold, DIM),
    }
    let (cx, cy) = ART_CENTRE;
    if let Some((at, of)) = app.progress(now_ms).filter(|&(_, of)| of > 0) {
        let sweep = 360.0 * (at as f32 / of as f32).min(1.0);
        canvas.arc(cx, cy, RING_R, RING_W, -90.0, sweep, mix(BG, ACCENT, fade));
    }
    match app.art() {
        Some(art) => canvas.image_round(art, cx, cy, 2.0 * ART_R, fade),
        None => {
            canvas.disc(cx, cy, ART_R, mix(BG, TRACK, fade));
            note(canvas, ART_CENTRE, mix(BG, DIM2, fade));
        }
    }
    let available = app.controls();
    let is_playing = p.is_some_and(|p| p.state == PlayState::Playing);
    // While held, the exit arc's words take the bottom.
    let all = [Control::Volume, Control::Previous, Control::PlayPause, Control::Next, Control::Menu, Control::Players];
    for c in all {
        if app.held_ms().is_some() && matches!(c, Control::Previous | Control::PlayPause | Control::Next) {
            continue;
        }
        let (x, y) = control_at(c);
        let mut rgb = if available.contains(&c) { FG } else { DIM2 };
        if focus == Some(c) {
            canvas.disc(x, y, SELECT_R, mix(BG, ACCENT, 0.25));
            canvas.ring(x, y, SELECT_R, 3.0, ACCENT);
        }
        if volume_mode && c == Control::Volume {
            canvas.disc(x, y, SELECT_R, ACCENT);
            rgb = BG;
        }
        icon(canvas, c, is_playing, x, y, rgb);
    }
    if volume_mode {
        let level = p.and_then(|p| p.volume).unwrap_or(0);
        look::edge(canvas, level as f32 / 100.0, ACCENT, false);
        level_label(canvas, level, ART_CENTRE.1);
    }
}

/// With no art: a note in the empty disc.
fn note(canvas: &mut Canvas, (x, y): (f32, f32), rgb: u32) {
    canvas.disc(x - 12.0, y + 22.0, 14.0, rgb);
    canvas.line(x + 1.0, y + 22.0, x + 1.0, y - 34.0, 5.0, rgb);
    canvas.line(x + 1.0, y - 34.0, x + 22.0, y - 22.0, 5.0, rgb);
}

fn level_label(canvas: &mut Canvas, level: u8, y: f32) {
    let number = level.to_string();
    let wn = canvas.fonts.width(&number, 64.0, Weight::Bold);
    let wp = canvas.fonts.width("%", 32.0, Weight::Bold);
    let left = C - (wn + wp) / 2.0;
    canvas.text_centred(left + wn / 2.0, y, &number, 64.0, Weight::Bold, 200.0, FG);
    let baseline = y + 64.0 * 0.727 / 2.0;
    canvas.text(left + wn + 2.0, baseline, "%", 32.0, Weight::Bold, DIM);
}

fn icon(canvas: &mut Canvas, c: Control, is_playing: bool, x: f32, y: f32, rgb: u32) {
    let h = ICON / 2.0;
    match c {
        Control::PlayPause if is_playing => {
            canvas.line(x - 6.0, y - h + 2.0, x - 6.0, y + h - 2.0, 7.0, rgb);
            canvas.line(x + 6.0, y - h + 2.0, x + 6.0, y + h - 2.0, 7.0, rgb);
        }
        Control::PlayPause => canvas.triangle((x - 9.0, y - 14.0), (x + 14.0, y), (x - 9.0, y + 14.0), rgb),
        Control::Previous => {
            canvas.line(x - 12.0, y - h + 1.0, x - 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x + 12.0, y - 13.0), (x - 9.0, y), (x + 12.0, y + 13.0), rgb);
        }
        Control::Next => {
            canvas.line(x + 12.0, y - h + 1.0, x + 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x - 12.0, y - 13.0), (x + 9.0, y), (x - 12.0, y + 13.0), rgb);
        }
        Control::Volume => {
            canvas.line(x - 13.0, y, x - 7.0, y, 10.0, rgb);
            canvas.triangle((x - 10.0, y), (x + 1.0, y - 12.0), (x + 1.0, y + 12.0), rgb);
            canvas.arc(x + 2.0, y, 9.0, 3.0, -45.0, 90.0, rgb);
        }
        Control::Menu => {
            // Three bars: the menu.
            for dy in [-9.0, 0.0, 9.0] {
                canvas.line(x - 13.0, y + dy, x + 13.0, y + dy, 4.0, rgb);
            }
        }
        Control::Players => {
            // A house, as Sonos's room control: roof and walls.
            let w = 3.5;
            let (l, r, eave, top, floor) = (x - 12.0, x + 12.0, y - 3.0, y - 15.0, y + 13.0);
            canvas.line(x - 16.0, eave + 1.0, x, top, w, rgb);
            canvas.line(x, top, x + 16.0, eave + 1.0, w, rgb);
            canvas.line(l, eave, l, floor, w, rgb);
            canvas.line(r, eave, r, floor, w, rgb);
            canvas.line(l, floor, r, floor, w, rgb);
            canvas.line(x - 3.5, floor, x - 3.5, y + 4.0, w * 0.8, rgb);
            canvas.line(x + 3.5, floor, x + 3.5, y + 4.0, w * 0.8, rgb);
            canvas.line(x - 3.5, y + 4.0, x + 3.5, y + 4.0, w * 0.8, rgb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Media, PlayState, Player};
    use crate::credentials::Credentials;
    use crate::net::{Outcome, Reply, Request};
    use crate::settings::Settings;
    use nest_ui::canvas::FACE;

    /// An app on its playing screen for `p`, its replies made up.
    fn playing(p: Player) -> App {
        let creds = Credentials { server: "10.0.0.2:8095".into(), token: "t".into() };
        let settings = Settings { server: Some(creds.server.clone()), player: Some(p.id.clone()) };
        let mut app = App::new(settings, Some(creds), None, 0);
        for t in 0..4 {
            app.tick(t);
            for s in app.take_sent() {
                let outcome = match s.request {
                    Request::Find(_) => Outcome::Found("10.0.0.2:8095".into()),
                    Request::Players => Outcome::Players(vec![p.clone()]),
                    Request::Poll(_) => Outcome::Player(Some(p.clone())),
                    _ => continue,
                };
                app.reply(Reply { id: s.id, outcome }, t);
            }
        }
        assert_eq!(app.screen(), Screen::Playing);
        app
    }

    #[test]
    fn long_and_empty_names_fit() {
        let fonts = Fonts::new();
        let long = "Ω".repeat(100) + &"W".repeat(100);
        let cut = row_text(&fonts, &long, TRACK_SIZE, Weight::Bold, 300.0);
        assert!(cut.ends_with('…'), "{cut}");
        assert!(fonts.width(&cut, TRACK_SIZE, Weight::Bold) <= 300.0);
        assert_eq!(row_text(&fonts, "", TRACK_SIZE, Weight::Bold, 300.0), "Unknown");
        assert_eq!(row_text(&fonts, "  ", TRACK_SIZE, Weight::Bold, 300.0), "Unknown");

        let media = Media {
            title: long.clone(),
            artist: String::new(),
            album: long.clone(),
            image_url: None,
            duration_ms: Some(1),
        };
        let p = Player {
            id: "p".into(),
            name: long.clone(),
            state: PlayState::Playing,
            volume: Some(40),
            group: 3,
            media: Some(media),
            elapsed_ms: Some(0),
            elapsed_at: None,
        };
        let app = playing(p);
        let mut canvas = Canvas::new(FACE);
        draw(&app, &mut canvas, None, 0);
        let r = FACE as f32 / 2.0;
        for y in 0..FACE {
            for x in 0..FACE {
                let d = ((x as f32 + 0.5 - r).powi(2) + (y as f32 + 0.5 - r).powi(2)).sqrt();
                if d > r + 0.5 {
                    assert_eq!(canvas.get(x, y), BG, "lit outside the face at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn controls_clear_the_art_and_the_edge() {
        for c in
            [Control::Volume, Control::Previous, Control::PlayPause, Control::Next, Control::Menu, Control::Players]
        {
            let (x, y) = control_at(c);
            let d = ((x - ART_CENTRE.0).powi(2) + (y - ART_CENTRE.1).powi(2)).sqrt();
            assert!(d > RING_R + RING_W / 2.0 + SELECT_R, "{c:?} overlaps the art");
            assert!(((x - C).powi(2) + (y - C).powi(2)).sqrt() + SELECT_R < C, "{c:?} off the face");
        }
    }
}

//! The screens: the playing screen (room, artist and track on top, round
//! art with its progress ring, previous / play-pause / next along the
//! bottom, volume on the left), volume mode, the room list, the menu, and
//! whole-face messages; the exit arc over all.

use crate::app::{App, Control, Screen};
use crate::sonos::Source;
use nest_ui::canvas::{mix, Canvas, Fonts, Weight};
use nest_ui::look::{self, ACCENT, BG, C, DIM, DIM2, FG, TRACK};

pub const ROOM_Y: f32 = 52.0;
pub const ROOM_SIZE: f32 = 18.0;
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
/// How far the art fades in volume mode.
const VOLUME_FADE: f32 = 0.15;

/// The circle's chord at height y, less `margin` on each side (0 outside).
pub fn chord(y: f32, margin: f32) -> f32 {
    let dy = y - C;
    let half = (C * C - dy * dy).max(0.0).sqrt();
    (2.0 * (half - margin)).max(0.0)
}

pub fn control_at(c: Control) -> (f32, f32) {
    match c {
        Control::Previous => (148.0, 396.0),
        Control::PlayPause => (240.0, 422.0),
        Control::Next => (332.0, 396.0),
        Control::Volume => (62.0, ART_CENTRE.1),
    }
}

fn row(canvas: &mut Canvas, text: &str, y: f32, size: f32, w: Weight, rgb: u32) {
    let width = chord(y, ROW_MARGIN);
    let fitted = canvas.fonts.fit(text, size, w, width);
    canvas.text_centred(C, y, &fitted, size, w, width, rgb);
}

/// What changes the picture: draw again only when this does.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    screen: Screen,
    room: Option<String>,
    rows: Vec<String>,
    track: Option<String>,
    playing: bool,
    volume: Option<u8>,
    controls: Vec<Control>,
    art: bool,
    second: Option<u64>,
    held: bool,
}

pub fn shown(app: &App, now_ms: u64) -> Shown {
    let p = app.playback();
    Shown {
        screen: app.screen(),
        room: app.room().map(|r| r.name.clone()),
        rows: if matches!(app.screen(), Screen::Rooms { .. }) { app.room_rows() } else { Vec::new() },
        track: p.map(|p| p.key()),
        playing: p.is_some_and(|p| p.is_playing),
        volume: p.and_then(|p| p.volume),
        controls: app.ring_controls(),
        art: app.art().is_some(),
        second: app.progress(now_ms).filter(|&(_, of)| of > 0).map(|(at, _)| at / 1000),
        held: app.held_ms.is_some(),
    }
}

pub fn draw(app: &App, canvas: &mut Canvas, now_ms: u64) {
    canvas.clear(BG);
    let room = app.room().map_or("Sonos", |r| r.name.as_str()).to_string();
    match app.screen() {
        Screen::Finding => look::status(canvas, "Sonos", "Looking for speakers…"),
        Screen::Problem(p) => look::status(canvas, "Sonos", p.message()),
        Screen::Starting => look::status(canvas, &room, "Connecting…"),
        Screen::Idle => look::status(canvas, &room, "Nothing is playing. Start something in the Sonos app."),
        Screen::Rooms { at } => {
            let rows = app.room_rows();
            if rows.is_empty() {
                look::status(canvas, "Sonos", "No rooms found.");
            } else {
                canvas.text_centred(C, 70.0, "Choose a room", 22.0, Weight::Regular, 300.0, DIM);
                look::drum_ends(canvas, &rows, at as f32, mix(BG, ACCENT, 0.25), FG);
            }
        }
        Screen::Menu { at } => look::drum_ends(canvas, &app.menu_rows(), at as f32, mix(BG, ACCENT, 0.25), FG),
        Screen::Playing { focus } => playing(app, canvas, now_ms, Some(focus), false, &room),
        Screen::Volume => playing(app, canvas, now_ms, None, true, &room),
    }
    canvas.mask_round();
    if let Some(held_ms) = app.held_ms {
        look::exit_arc(canvas, look::exit_progress(held_ms, now_ms), "Hold to exit");
    }
}

fn playing(app: &App, canvas: &mut Canvas, now_ms: u64, focus: Option<Control>, volume_mode: bool, room: &str) {
    let Some(p) = app.playback() else { return };
    let fade = if volume_mode { VOLUME_FADE } else { 1.0 };
    row(canvas, room, ROOM_Y, ROOM_SIZE, Weight::Bold, ACCENT);
    row(canvas, &p.artist, ARTIST_Y, ARTIST_SIZE, Weight::Regular, DIM);
    row(canvas, &p.title, TRACK_Y, TRACK_SIZE, Weight::Bold, FG);
    let (cx, cy) = ART_CENTRE;
    if let Some((at, of)) = app.progress(now_ms).filter(|&(_, of)| of > 0) {
        let sweep = 360.0 * (at as f32 / of as f32).min(1.0);
        canvas.arc(cx, cy, RING_R, RING_W, -90.0, sweep, mix(BG, ACCENT, fade));
    }
    match app.art() {
        Some(art) => canvas.image_round(art, cx, cy, 2.0 * ART_R, fade),
        None => {
            canvas.disc(cx, cy, ART_R, mix(BG, TRACK, fade));
            source_mark(canvas, p.source, mix(BG, DIM2, fade));
        }
    }
    let available = app.ring_controls();
    let shown: &[Control] = if app.held_ms.is_some() {
        &[Control::Volume]
    } else {
        &[Control::Previous, Control::PlayPause, Control::Next, Control::Volume]
    };
    for &c in shown {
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
        icon(canvas, c, p.is_playing, x, y, rgb);
    }
    if volume_mode {
        let level = p.volume.unwrap_or(0);
        look::edge(canvas, level as f32 / 100.0, ACCENT, false);
        level_label(canvas, level);
    }
}

/// With no art: a note, a mast or a screen in the empty disc.
fn source_mark(canvas: &mut Canvas, source: Source, rgb: u32) {
    let (x, y) = ART_CENTRE;
    match source {
        Source::Music => {
            canvas.disc(x - 12.0, y + 22.0, 14.0, rgb);
            canvas.line(x + 1.0, y + 22.0, x + 1.0, y - 34.0, 5.0, rgb);
            canvas.line(x + 1.0, y - 34.0, x + 22.0, y - 22.0, 5.0, rgb);
        }
        Source::Radio => {
            canvas.disc(x, y, 7.0, rgb);
            canvas.arc(x, y, 22.0, 5.0, -135.0, 90.0, rgb);
            canvas.arc(x, y, 22.0, 5.0, 45.0, 90.0, rgb);
            canvas.arc(x, y, 38.0, 5.0, -135.0, 90.0, rgb);
            canvas.arc(x, y, 38.0, 5.0, 45.0, 90.0, rgb);
        }
        Source::Tv | Source::LineIn => {
            canvas.line(x - 36.0, y - 22.0, x + 36.0, y - 22.0, 5.0, rgb);
            canvas.line(x - 36.0, y + 18.0, x + 36.0, y + 18.0, 5.0, rgb);
            canvas.line(x - 36.0, y - 22.0, x - 36.0, y + 18.0, 5.0, rgb);
            canvas.line(x + 36.0, y - 22.0, x + 36.0, y + 18.0, 5.0, rgb);
            canvas.line(x - 14.0, y + 32.0, x + 14.0, y + 32.0, 5.0, rgb);
        }
    }
}

fn level_label(canvas: &mut Canvas, level: u8) {
    let number = level.to_string();
    let wn = canvas.fonts.width(&number, 64.0, Weight::Bold);
    let wp = canvas.fonts.width("%", 32.0, Weight::Bold);
    let left = C - (wn + wp) / 2.0;
    canvas.text_centred(left + wn / 2.0, ART_CENTRE.1, &number, 64.0, Weight::Bold, 200.0, FG);
    let baseline = ART_CENTRE.1 + 64.0 * 0.727 / 2.0;
    canvas.text(left + wn + 2.0, baseline, "%", 32.0, Weight::Bold, DIM);
}

fn icon(canvas: &mut Canvas, c: Control, is_playing: bool, x: f32, y: f32, rgb: u32) {
    let h = ICON / 2.0;
    match c {
        Control::PlayPause if is_playing => {
            canvas.line(x - 6.0, y - h + 2.0, x - 6.0, y + h - 2.0, 7.0, rgb);
            canvas.line(x + 6.0, y - h + 2.0, x + 6.0, y + h - 2.0, 7.0, rgb);
        }
        Control::PlayPause => canvas.triangle((x - 9.0, y - h), (x + 14.0, y), (x - 9.0, y + h), rgb),
        Control::Previous => {
            canvas.line(x - 12.0, y - h + 1.0, x - 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x + 12.0, y - h + 1.0), (x - 9.0, y), (x + 12.0, y + h - 1.0), rgb);
        }
        Control::Next => {
            canvas.line(x + 12.0, y - h + 1.0, x + 12.0, y + h - 1.0, 4.0, rgb);
            canvas.triangle((x - 12.0, y - h + 1.0), (x + 9.0, y), (x - 12.0, y + h - 1.0), rgb);
        }
        Control::Volume => {
            canvas.line(x - 13.0, y, x - 7.0, y, 10.0, rgb);
            canvas.triangle((x - 10.0, y), (x + 1.0, y - 12.0), (x + 1.0, y + 12.0), rgb);
            canvas.arc(x + 2.0, y, 9.0, 3.0, -45.0, 90.0, rgb);
        }
    }
}

/// Whether every row of the playing screen fits inside the circle.
pub fn rows_fit(fonts: &Fonts, text: &str) -> bool {
    [(ROOM_Y, ROOM_SIZE, Weight::Bold), (ARTIST_Y, ARTIST_SIZE, Weight::Regular), (TRACK_Y, TRACK_SIZE, Weight::Bold)]
        .iter()
        .all(|&(y, size, w)| {
            fonts.width(&fonts.fit(text, size, w, chord(y, ROW_MARGIN)), size, w) <= chord(y, ROW_MARGIN)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_stay_inside_the_circle() {
        let fonts = Fonts::new();
        assert!(rows_fit(&fonts, &"Living Room ".repeat(20)));
        assert!(rows_fit(&fonts, ""));
    }

    #[test]
    fn controls_clear_the_art() {
        for c in [Control::Previous, Control::PlayPause, Control::Next, Control::Volume] {
            let (x, y) = control_at(c);
            let d = ((x - ART_CENTRE.0).powi(2) + (y - ART_CENTRE.1).powi(2)).sqrt();
            assert!(d > RING_R + RING_W / 2.0 + SELECT_R, "{c:?} overlaps the art");
            assert!(((x - C).powi(2) + (y - C).powi(2)).sqrt() + SELECT_R < C, "{c:?} off the face");
        }
    }
}

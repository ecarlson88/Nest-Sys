//! The screens: the playing screen (room, artist and track on top, round
//! art with its progress ring, previous / play-pause / next along the
//! bottom, volume on the left, rooms on the right), volume mode, remote
//! mode, the room list, and whole-face messages; the exit arc over all.

use crate::app::{App, Control, Gesture, Screen};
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
/// Remote mode: larger art, and the three gestures along the bottom.
pub const REMOTE_ART: (f32, f32) = (240.0, 256.0);
pub const REMOTE_ART_R: f32 = 106.0;
pub const LEGEND_Y: f32 = 404.0;
pub const LEGEND_DX: f32 = 54.0;
/// What letting go of a hold does, above the exit arc's own words.
pub const HINT_Y: f32 = 376.0;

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
        Control::Rooms => (418.0, ART_CENTRE.1),
    }
}

/// In remote mode the volume arc rings the face: rows stay inside it.
pub const REMOTE_ROW_MARGIN: f32 = C - (look::EDGE_R - look::EDGE_W / 2.0) + 6.0;

fn row(canvas: &mut Canvas, text: &str, y: f32, size: f32, w: Weight, rgb: u32) {
    row_in(canvas, text, y, size, w, rgb, ROW_MARGIN);
}

fn row_in(canvas: &mut Canvas, text: &str, y: f32, size: f32, w: Weight, rgb: u32, margin: f32) {
    let width = chord(y, margin);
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
    presses: u8,
    did: Option<Gesture>,
    volume_shown: bool,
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
        presses: app.presses(),
        did: app.did(now_ms),
        volume_shown: app.volume_shown(now_ms),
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
        Screen::Playing { focus } => playing(app, canvas, now_ms, Some(focus), false, &room),
        Screen::Volume => playing(app, canvas, now_ms, None, true, &room),
        Screen::Remote => remote(app, canvas, now_ms, &room),
    }
    canvas.mask_round();
    if let Some(held_ms) = app.held_ms {
        look::exit_arc(canvas, look::exit_progress(held_ms, now_ms), "Hold to exit");
        let hint = match app.screen() {
            Screen::Remote => Some("Let go for full controls"),
            Screen::Playing { .. } | Screen::Volume => Some("Let go for remote mode"),
            Screen::Rooms { .. } if app.room().is_some() => Some("Let go to go back"),
            _ => None,
        };
        if let Some(hint) = hint {
            canvas.text_centred(C, HINT_Y, hint, 17.0, Weight::Regular, chord(HINT_Y, 10.0), FG);
        }
    }
}

/// Remote mode: what is playing, large; the volume on the edge; and how
/// many presses do what, along the bottom.
fn remote(app: &App, canvas: &mut Canvas, now_ms: u64, room: &str) {
    let Some(p) = app.playback() else { return };
    let m = REMOTE_ROW_MARGIN;
    row_in(canvas, room, ROOM_Y, ROOM_SIZE, Weight::Bold, ACCENT, m);
    row_in(canvas, &p.artist, ARTIST_Y, ARTIST_SIZE, Weight::Regular, DIM, m);
    row_in(canvas, &p.title, TRACK_Y, TRACK_SIZE, Weight::Bold, FG, m);
    let (cx, cy) = REMOTE_ART;
    let turning = app.volume_shown(now_ms);
    let fade = if turning { VOLUME_FADE } else { 1.0 };
    if let Some((at, of)) = app.progress(now_ms).filter(|&(_, of)| of > 0) {
        let sweep = 360.0 * (at as f32 / of as f32).min(1.0);
        canvas.arc(cx, cy, REMOTE_ART_R + 1.0, RING_W, -90.0, sweep, mix(BG, ACCENT, fade));
    }
    match app.art() {
        Some(art) => canvas.image_round(art, cx, cy, 2.0 * REMOTE_ART_R, fade),
        None => {
            canvas.disc(cx, cy, REMOTE_ART_R, mix(BG, TRACK, fade));
            source_mark(canvas, p.source, (cx, cy), mix(BG, DIM2, fade));
        }
    }
    if let Some(level) = p.volume {
        let rgb = if turning { ACCENT } else { mix(BG, ACCENT, 0.55) };
        look::edge(canvas, level as f32 / 100.0, rgb, false);
        if turning {
            level_label(canvas, level, cy);
        }
    }
    if app.held_ms.is_some() {
        return;
    }
    // One press, two, three: what each does, the one about to happen (or
    // just done) lit.
    let lit = Gesture::of(app.presses()).or(app.did(now_ms));
    let skip = p.can_skip() || p.can_seek();
    for (i, (g, c)) in [
        (Gesture::PlayPause, Control::PlayPause),
        (Gesture::Next, Control::Next),
        (Gesture::Previous, Control::Previous),
    ]
    .into_iter()
    .enumerate()
    {
        let x = C + LEGEND_DX * (i as f32 - 1.0);
        let able = g == Gesture::PlayPause || skip;
        let mut rgb = if able { FG } else { DIM2 };
        if lit == Some(g) {
            canvas.disc(x, LEGEND_Y, 22.0, ACCENT);
            rgb = BG;
        }
        if p.can_seek() && c != Control::PlayPause {
            seek_icon(canvas, c == Control::Next, x, LEGEND_Y, rgb, 0.72);
        } else {
            icon_at(canvas, c, p.is_playing, x, LEGEND_Y, rgb, 0.62);
        }
        for d in 0..=i {
            let dx = (d as f32 - i as f32 / 2.0) * 9.0;
            canvas.disc(x + dx, LEGEND_Y + 30.0, 2.8, if able { DIM } else { DIM2 });
        }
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
            source_mark(canvas, p.source, ART_CENTRE, mix(BG, DIM2, fade));
        }
    }
    let available = app.ring_controls();
    // While held, the exit arc's words take the bottom.
    let shown: &[Control] = if app.held_ms.is_some() {
        &[Control::Volume, Control::Rooms]
    } else {
        &[Control::Previous, Control::PlayPause, Control::Next, Control::Volume, Control::Rooms]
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
        if p.can_seek() && matches!(c, Control::Previous | Control::Next) {
            seek_icon(canvas, c == Control::Next, x, y, rgb, 1.0);
        } else {
            icon(canvas, c, p.is_playing, x, y, rgb);
        }
    }
    if volume_mode {
        let level = p.volume.unwrap_or(0);
        look::edge(canvas, level as f32 / 100.0, ACCENT, false);
        level_label(canvas, level, ART_CENTRE.1);
    }
}

/// With no art: a note, a mast or a screen in the empty disc.
fn source_mark(canvas: &mut Canvas, source: Source, (x, y): (f32, f32), rgb: u32) {
    match source {
        Source::Music | Source::Podcast => {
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
    icon_at(canvas, c, is_playing, x, y, rgb, 1.0);
}

/// A podcast's seek: a round arrow with its seconds inside, clockwise and
/// 30 ahead, or anticlockwise and 10 back.
fn seek_icon(canvas: &mut Canvas, ahead: bool, x: f32, y: f32, rgb: u32, k: f32) {
    let r = 15.0 * k;
    // The circle open at the top, its arrowhead there pointing the way it turns.
    canvas.arc(x, y, r, 3.0 * k, -60.0, 300.0, rgb);
    let tip_y = y - r;
    let (back, point) = if ahead { (x - 1.0 * k, x + 7.0 * k) } else { (x + 1.0 * k, x - 7.0 * k) };
    canvas.triangle((back, tip_y - 6.0 * k), (point, tip_y), (back, tip_y + 6.0 * k), rgb);
    let label = if ahead { "30" } else { "10" };
    canvas.text_centred(x, y + 1.0 * k, label, 13.0 * k, Weight::Bold, 2.0 * r, rgb);
}

/// A control's icon, `k` times its usual size.
fn icon_at(canvas: &mut Canvas, c: Control, is_playing: bool, x: f32, y: f32, rgb: u32, k: f32) {
    let h = ICON / 2.0 * k;
    let p = |dx: f32, dy: f32| (x + dx * k, y + dy * k);
    match c {
        Control::PlayPause if is_playing => {
            canvas.line(x - 6.0 * k, y - h + 2.0 * k, x - 6.0 * k, y + h - 2.0 * k, 7.0 * k, rgb);
            canvas.line(x + 6.0 * k, y - h + 2.0 * k, x + 6.0 * k, y + h - 2.0 * k, 7.0 * k, rgb);
        }
        Control::PlayPause => canvas.triangle(p(-9.0, -14.0), p(14.0, 0.0), p(-9.0, 14.0), rgb),
        Control::Previous => {
            canvas.line(x - 12.0 * k, y - h + k, x - 12.0 * k, y + h - k, 4.0 * k, rgb);
            canvas.triangle(p(12.0, -13.0), p(-9.0, 0.0), p(12.0, 13.0), rgb);
        }
        Control::Next => {
            canvas.line(x + 12.0 * k, y - h + k, x + 12.0 * k, y + h - k, 4.0 * k, rgb);
            canvas.triangle(p(-12.0, -13.0), p(9.0, 0.0), p(-12.0, 13.0), rgb);
        }
        Control::Volume => {
            canvas.line(x - 13.0 * k, y, x - 7.0 * k, y, 10.0 * k, rgb);
            canvas.triangle(p(-10.0, 0.0), p(1.0, -12.0), p(1.0, 12.0), rgb);
            canvas.arc(x + 2.0 * k, y, 9.0 * k, 3.0 * k, -45.0, 90.0, rgb);
        }
        Control::Rooms => {
            // A house: roof and walls.
            let w = 3.5 * k;
            let (l, r, eave, top, floor) = (x - 12.0 * k, x + 12.0 * k, y - 3.0 * k, y - 15.0 * k, y + 13.0 * k);
            canvas.line(x - 16.0 * k, eave + 1.0 * k, x, top, w, rgb);
            canvas.line(x, top, x + 16.0 * k, eave + 1.0 * k, w, rgb);
            canvas.line(l, eave, l, floor, w, rgb);
            canvas.line(r, eave, r, floor, w, rgb);
            canvas.line(l, floor, r, floor, w, rgb);
            canvas.line(x - 3.5 * k, floor, x - 3.5 * k, y + 4.0 * k, w * 0.8, rgb);
            canvas.line(x + 3.5 * k, floor, x + 3.5 * k, y + 4.0 * k, w * 0.8, rgb);
            canvas.line(x - 3.5 * k, y + 4.0 * k, x + 3.5 * k, y + 4.0 * k, w * 0.8, rgb);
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
        for c in [Control::Previous, Control::PlayPause, Control::Next, Control::Volume, Control::Rooms] {
            let (x, y) = control_at(c);
            let d = ((x - ART_CENTRE.0).powi(2) + (y - ART_CENTRE.1).powi(2)).sqrt();
            assert!(d > RING_R + RING_W / 2.0 + SELECT_R, "{c:?} overlaps the art");
            assert!(((x - C).powi(2) + (y - C).powi(2)).sqrt() + SELECT_R < C, "{c:?} off the face");
        }
    }
}

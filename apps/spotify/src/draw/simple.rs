//! The simple layout's face: big round art with the artist and track on a
//! dark gradient at its foot, and what a click or a turn did shown over it.

use super::*;
use crate::app::OverlayKind;
use crate::layout::{
    simple_row_width, SCRIM_ALPHA, SCRIM_FROM, SCRIM_TO, SIMPLE_ARTIST_RGB, SIMPLE_ARTIST_SIZE, SIMPLE_ARTIST_Y,
    SIMPLE_ART_R, SIMPLE_RING_R, SIMPLE_TRACK_SIZE, SIMPLE_TRACK_Y,
};
use nest_ui::canvas::Fonts;

/// The artist and track as they fit their rows.
pub(super) fn text_rows(fonts: &Fonts, artists: &str, name: &str) -> (String, String) {
    (
        fonts.fit(artists, SIMPLE_ARTIST_SIZE, Weight::Bold, simple_row_width(SIMPLE_ARTIST_Y, SIMPLE_ARTIST_SIZE)),
        fonts.fit(name, SIMPLE_TRACK_SIZE, Weight::Bold, simple_row_width(SIMPLE_TRACK_Y, SIMPLE_TRACK_SIZE)),
    )
}

/// A bold row centred on `y`, with a thin dark halo so that it reads over
/// whatever the cover has behind it.
fn haloed(canvas: &mut Canvas, text: &str, y: f32, size: f32, width: f32, rgb: u32) {
    for (dx, dy) in
        [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5), (-1.1, -1.1), (1.1, -1.1), (-1.1, 1.1), (1.1, 1.1)]
    {
        canvas.text_centred(C + dx, y + dy, text, size, Weight::Bold, width, BG);
    }
    canvas.text_centred(C, y, text, size, Weight::Bold, width, rgb);
}

pub(super) fn draw(app: &App, canvas: &mut Canvas, now_ms: u64) {
    let Some(p) = app.playback() else { return };
    let overlay = app.overlay(now_ms);
    let strength = overlay.map_or(0.0, |o| o.strength);
    // The art, its ring and the scrim fade to 15% under an overlay.
    let fade = 1.0 - (1.0 - VOLUME_FADE) * strength;
    let (cx, cy) = ART_CENTRE;
    // The ring first, so the art covers its inner half.
    if let Some((at, of)) = app.progress(now_ms).filter(|&(_, of)| of > 0) {
        let sweep = 360.0 * (at as f32 / of as f32).min(1.0);
        canvas.arc(cx, cy, SIMPLE_RING_R, RING_W, -90.0, sweep, mix(BG, GREEN, fade));
    }
    match app.art() {
        Some(art) => canvas.image_round(art, cx, cy, 2.0 * SIMPLE_ART_R, fade),
        None => canvas.disc(cx, cy, SIMPLE_ART_R, mix(BG, TRACK, fade)),
    }
    canvas.scrim(cx, cy, SIMPLE_ART_R, SCRIM_FROM, SCRIM_TO, BG, SCRIM_ALPHA * fade);
    if let Some(t) = &p.track {
        let (artist, name) = text_rows(&canvas.fonts, &t.artists, &t.name);
        let aw = simple_row_width(SIMPLE_ARTIST_Y, SIMPLE_ARTIST_SIZE);
        let nw = simple_row_width(SIMPLE_TRACK_Y, SIMPLE_TRACK_SIZE);
        let (y, size) = (SIMPLE_ARTIST_Y, SIMPLE_ARTIST_SIZE);
        haloed(canvas, &artist, y, size, aw, SIMPLE_ARTIST_RGB);
        haloed(canvas, &name, SIMPLE_TRACK_Y, SIMPLE_TRACK_SIZE, nw, FG);
    }
    let Some(overlay) = overlay else { return };
    let icon = mix(BG, FG, strength);
    match overlay.kind {
        OverlayKind::Paused => {
            for x in [cx - 18.0, cx + 18.0] {
                canvas.line(x, cy - 34.0, x, cy + 34.0, 20.0, icon);
            }
        }
        OverlayKind::Playing => canvas.triangle((cx - 22.0, cy - 34.0), (cx + 26.0, cy), (cx - 22.0, cy + 34.0), icon),
        OverlayKind::Volume => {
            let level = p.device.volume_percent.unwrap_or(crate::app::VOLUME_UNKNOWN);
            look::edge(canvas, level as f32 / 100.0, mix(BG, GREEN, strength), false);
            level_label(canvas, level, strength);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app_with, around_art, brightness, click, playback, render, white};
    use super::*;
    use crate::net::Outcome;

    fn simple_app(progress_ms: u64) -> App {
        app_with(Outcome::Player(Some(playback(progress_ms, true))), Some(white())).with_controls(Controls::Simple)
    }

    #[test]
    fn art_is_340_across_with_the_ring_peeking() {
        let c = render(&simple_app(20_000), None, 0);
        let (x, y) = around_art(173.0, 18.0);
        assert_eq!(c.get(x, y), GREEN, "the ring shows past the art at 10%");
        let (x, y) = around_art(173.0, 180.0);
        assert_eq!(c.get(x, y), BG, "and not where the track has not got to");
        assert_eq!(c.get(240, 100), 0xffffff, "the art reaches near the top");
        assert_eq!(c.get(240 + 165, 240), 0xffffff, "and its sides");
    }

    #[test]
    fn the_text_sits_on_a_dark_gradient() {
        let c = render(&simple_app(0), None, 0);
        let (high, low) = (brightness(c.get(200, 300)), brightness(c.get(200, 395)));
        assert!(high > 3 * low, "{high} against {low}");
    }

    #[test]
    fn the_artist_row_is_readable_on_a_white_cover() {
        let c = render(&simple_app(0), None, 0);
        // Beside the text (which is about 110 px wide) the scrim is what is behind it.
        let behind = brightness(c.get(240 + 110, SIMPLE_ARTIST_Y as usize));
        assert!(behind * 100 <= 765 * 45, "{behind} of 765 behind the artist row");
        let rgb = crate::layout::SIMPLE_ARTIST_RGB;
        assert!([rgb >> 16, rgb >> 8 & 0xff, rgb & 0xff].iter().all(|&ch| ch >= 0xd0), "the artist text is light");
    }

    #[test]
    fn a_click_shows_the_icon_and_dims_the_art() {
        let mut a = simple_app(0);
        click(&mut a);
        let c = render(&a, None, 0);
        assert!(brightness(c.get(222, 240)) > 700, "a bar of the pause icon");
        assert!(brightness(c.get(240, 150)) * 10 <= 765 * 3, "the art is dim");
        assert_eq!(render(&a, None, 1_100).get(240, 150), 0xffffff, "and back a second later");
    }

    #[test]
    fn turning_the_ring_shows_the_level_and_the_edge() {
        let mut a = simple_app(0);
        a.handle(nest_ui::input::Event::Turn(2), 0);
        let c = render(&a, None, 0);
        let e = nest_ui::look::EDGE_START.to_radians();
        let at = |r: f32| ((240.0 + r * e.cos()).round() as usize, (240.0 + r * e.sin()).round() as usize);
        let (x, y) = at(nest_ui::look::EDGE_R);
        assert_eq!(c.get(x, y), GREEN);
        assert!(brightness(c.get(240, 150)) * 10 <= 765 * 3, "the art is dim");
    }

    #[test]
    fn long_names_stay_clear_of_the_volume_ring() {
        let mut p = playback(0, true);
        let track = p.track.as_mut().unwrap();
        (track.artists, track.name) = ("W".repeat(80), "W".repeat(80));
        let a = app_with(Outcome::Player(Some(p)), Some(white())).with_controls(Controls::Simple);
        let c = render(&a, None, 0);
        // The volume ring is drawn over the text and covers radius 199 and out.
        for y in 0..FACE {
            for x in 0..FACE {
                let r = ((x as f32 + 0.5 - 240.0).hypot(y as f32 + 0.5 - 240.0)).round();
                if (200.0..235.0).contains(&r) {
                    assert_eq!(c.get(x, y), BG, "text at ({x}, {y}), radius {r}");
                }
            }
        }
    }

    #[test]
    fn long_names_stay_inside_the_circle() {
        let fonts = Fonts::new();
        let long = "Time ".repeat(40);
        let (artist, track) = text_rows(&fonts, &long, &long);
        assert!(artist.ends_with('…') && track.ends_with('…'));
        assert!(
            fonts.width(&artist, SIMPLE_ARTIST_SIZE, Weight::Bold)
                <= simple_row_width(SIMPLE_ARTIST_Y, SIMPLE_ARTIST_SIZE)
        );
        assert!(
            fonts.width(&track, SIMPLE_TRACK_SIZE, Weight::Bold) <= simple_row_width(SIMPLE_TRACK_Y, SIMPLE_TRACK_SIZE)
        );
        assert_eq!(text_rows(&fonts, "Khruangbin", "Time (You and I)").0, "Khruangbin");
    }
}

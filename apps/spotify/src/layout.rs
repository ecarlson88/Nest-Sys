//! Where things go on the face: the approved mockup's positions, and the
//! rows of text fitted to the round edge. Face pixels, 480 across.

use crate::app::Control;
use nest_ui::canvas::{Fonts, Weight};

/// Spotify's green: the progress and volume rings and the selection.
pub const GREEN: u32 = 0x1ed760;

pub const ARTIST_Y: f32 = 62.0;
pub const ARTIST_SIZE: f32 = 24.0;
pub const TRACK_Y: f32 = 98.0;
pub const TRACK_SIZE: f32 = 30.0;
/// Kept clear between a row's text and the round edge, on each side.
pub const ROW_MARGIN: f32 = 20.0;

pub const ART_CENTRE: (f32, f32) = (240.0, 240.0);
pub const ART_R: f32 = 106.0;
pub const RING_R: f32 = 107.0;
pub const RING_W: f32 = 10.0;

/// The simple layout: the art is 340 px across, with the progress ring
/// peeking 6 px out from behind it; the artist and track rows sit low on the
/// art, over a scrim that darkens from `SCRIM_FROM` to full at `SCRIM_TO`.
pub const SIMPLE_ART_R: f32 = 170.0;
pub const SIMPLE_RING_R: f32 = 171.0;
pub const SIMPLE_ARTIST_Y: f32 = 334.0;
pub const SIMPLE_ARTIST_SIZE: f32 = 22.0;
/// The artist row's colour: a light grey, bold, so it reads on a pale cover.
pub const SIMPLE_ARTIST_RGB: u32 = 0xe8e8e8;
pub const SIMPLE_TRACK_Y: f32 = 366.0;
pub const SIMPLE_TRACK_SIZE: f32 = 28.0;
pub const SCRIM_FROM: f32 = 265.0;
pub const SCRIM_TO: f32 = 365.0;
pub const SCRIM_ALPHA: f32 = 0.9;

/// The simple layout's rows stay inside this radius, just short of the
/// volume ring (which starts at 199) that is drawn over them while the ring
/// turns, so no letter is ever cut by it.
pub const SIMPLE_TEXT_R: f32 = 198.0;

/// The widest a simple-layout row of `size` px centred on `y` may be: the
/// chord of the `SIMPLE_TEXT_R` circle at the foot of its letters.
pub fn simple_row_width(y: f32, size: f32) -> f32 {
    let dy = y + size / 2.0 - 240.0;
    2.0 * (SIMPLE_TEXT_R * SIMPLE_TEXT_R - dy * dy).max(0.0).sqrt()
}

/// The controls' icons are this tall; a selected one is ringed this wide.
pub const ICON: f32 = 28.0;
pub const SELECT_R: f32 = 30.0;

/// The circle's chord at height y, less `margin` on each side (0 outside).
pub fn chord(y: f32, margin: f32) -> f32 {
    let (c, dy) = (240.0, y - 240.0);
    let half = (c * c - dy * dy).max(0.0).sqrt();
    (2.0 * (half - margin)).max(0.0)
}

/// Where a control's icon is centred.
pub fn control_at(c: Control) -> (f32, f32) {
    match c {
        Control::Previous => (148.0, 396.0),
        Control::PlayPause => (240.0, 422.0),
        Control::Next => (332.0, 396.0),
        Control::Volume => (62.0, 240.0),
    }
}

/// A row's text as it fits its chord, cut short with "…" if need be.
pub fn fit_row(fonts: &Fonts, text: &str, y: f32, size: f32, w: Weight) -> String {
    fonts.fit(text, size, w, chord(y, ROW_MARGIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chord_is_widest_in_the_middle() {
        assert_eq!(chord(240.0, 0.0), 480.0);
        let expect = 2.0 * (240.0f32 * 240.0 - 152.0 * 152.0).sqrt() - 40.0;
        assert!((chord(88.0, 20.0) - expect).abs() < 0.01);
        assert_eq!(chord(-5.0, 0.0), 0.0);
        assert_eq!(chord(2.0, 40.0), 0.0, "never negative");
    }

    #[test]
    fn controls_sit_where_the_mockup_has_them() {
        assert_eq!(control_at(Control::Previous), (148.0, 396.0));
        assert_eq!(control_at(Control::PlayPause), (240.0, 422.0));
        assert_eq!(control_at(Control::Next), (332.0, 396.0));
        assert_eq!(control_at(Control::Volume), (62.0, 240.0));
    }

    #[test]
    fn long_names_stay_inside_the_circle() {
        let fonts = Fonts::new();
        let long = "Time ".repeat(40);
        let fitted = fit_row(&fonts, &long, TRACK_Y, TRACK_SIZE, Weight::Bold);
        assert!(fitted.ends_with('…'));
        assert!(fonts.width(&fitted, TRACK_SIZE, Weight::Bold) <= chord(TRACK_Y, ROW_MARGIN));
        assert_eq!(fit_row(&fonts, "", TRACK_Y, TRACK_SIZE, Weight::Bold), "");
        assert_eq!(fit_row(&fonts, "Khruangbin", ARTIST_Y, ARTIST_SIZE, Weight::Regular), "Khruangbin");
        assert_eq!(fit_row(&fonts, "東京事変", TRACK_Y, TRACK_SIZE, Weight::Bold), "東京事変");
    }
}

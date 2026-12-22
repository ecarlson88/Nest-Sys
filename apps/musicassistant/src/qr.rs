//! The setup page's QR code: the text as modules, and as a black and white
//! image with whole pixels per module, to be drawn at its own size.

use nest_ui::canvas::Image;
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};

/// Light modules all round the code, in modules (the standard's four).
const QUIET: usize = 4;

#[derive(Clone)]
pub struct Qr {
    code: QrCode,
    /// What it says: two codes are the same when their texts are.
    text: String,
}

impl PartialEq for Qr {
    fn eq(&self, other: &Qr) -> bool {
        self.text == other.text
    }
}

impl std::fmt::Debug for Qr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Qr").field("side", &self.side()).finish_non_exhaustive()
    }
}

impl Qr {
    /// None when `text` does not fit version 4 at low error correction (78 bytes).
    pub fn new(text: &str) -> Option<Qr> {
        let segments = QrSegment::make_segments(text);
        let code =
            QrCode::encode_segments_advanced(&segments, QrCodeEcc::Low, Version::new(1), Version::new(4), None, true)
                .ok()?;
        Some(Qr { code, text: text.to_string() })
    }

    /// Modules on a side, without the quiet zone.
    pub fn side(&self) -> usize {
        self.code.size() as usize
    }

    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.code.get_module(x as i32, y as i32)
    }

    /// Black on white, `module_px` pixels a module, with a quiet zone: RGBA rows.
    pub fn rgba(&self, module_px: usize) -> Vec<u8> {
        let side = (self.side() + 2 * QUIET) * module_px;
        let mut out = vec![255u8; side * side * 4];
        for y in 0..side {
            for x in 0..side {
                let (mx, my) = (x / module_px, y / module_px);
                let inside = mx >= QUIET && my >= QUIET && mx < QUIET + self.side() && my < QUIET + self.side();
                if inside && self.dark(mx - QUIET, my - QUIET) {
                    let i = (y * side + x) * 4;
                    out[i..i + 3].fill(0);
                }
            }
        }
        out
    }

    /// The same as an image, to be drawn at its own size.
    pub fn image(&self, module_px: usize) -> Image {
        let side = (self.side() + 2 * QUIET) * module_px;
        Image::from_rgba(side, side, self.rgba(module_px)).expect("a QR code is a small image")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "http://192.168.100.100:8480/setup?k=0123456789abcdef01234567";

    #[test]
    fn a_setup_url_fits() {
        let qr = Qr::new(URL).unwrap();
        assert!((21..=33).contains(&qr.side()), "{}", qr.side());
        assert_eq!(qr.side() % 2, 1);
    }

    #[test]
    fn equal_texts_make_equal_codes() {
        assert!(Qr::new(URL) == Qr::new(URL));
        assert!(Qr::new(URL) != Qr::new("http://192.168.0.3:8480/setup?k=x"));
        assert!(Qr::new(URL).unwrap().clone() == Qr::new(URL).unwrap());
    }

    #[test]
    fn a_long_text_does_not_fit() {
        assert!(Qr::new(&"x".repeat(200)).is_none());
    }

    #[test]
    fn the_finder_patterns_are_where_they_belong() {
        let qr = Qr::new(URL).unwrap();
        let last = qr.side() - 1;
        assert!(qr.dark(0, 0) && qr.dark(6, 0) && qr.dark(0, 6) && qr.dark(last, 0) && qr.dark(0, last));
        assert!(!qr.dark(1, 1), "the finder's inner ring is light");
        assert!(qr.dark(3, 3));
    }

    #[test]
    fn the_image_has_a_quiet_zone_and_whole_pixels() {
        let qr = Qr::new(URL).unwrap();
        let img = qr.image(5);
        let side = (qr.side() + 8) * 5;
        assert_eq!((img.width(), img.height()), (side, side));
        let rgba = qr.rgba(5);
        assert_eq!(rgba.len(), side * side * 4);
        let px = |x: usize, y: usize| {
            let i = (y * side + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        assert_eq!(px(0, 0), [255, 255, 255, 255]);
        assert_eq!(px(4 * 5 + 2, 4 * 5 + 2), [0, 0, 0, 255], "inside module (0, 0)");
        assert!(rgba.chunks(4).all(|p| p == [0, 0, 0, 255] || p == [255, 255, 255, 255]));
    }
}

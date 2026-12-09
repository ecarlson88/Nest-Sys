//! Album art: Spotify's JPEG made into a small square image for the face.
//! Everything from the network is limited before it is decoded: its size
//! in bytes and its size in pixels.

use nest_ui::canvas::Image;

/// The art's side as decoded, in pixels: the simple layout draws it this
/// large, and the full layout scales it down to 212 when it draws.
pub const ART_PX: usize = 350;
pub const ART_MAX_BYTES: usize = 512 * 1024;
pub const ART_MAX_SIDE: usize = 1024;

/// JPEG bytes to a square ART_PX image: the centre square, scaled down once.
pub fn decode(jpeg: &[u8]) -> Result<Image, String> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    use zune_jpeg::JpegDecoder;

    if jpeg.len() > ART_MAX_BYTES {
        return Err(format!("{} bytes of art is too many", jpeg.len()));
    }
    // The decoder fills in a JPEG cut short; a whole one ends with EOI.
    if !jpeg.ends_with(&[0xff, 0xd9]) {
        return Err("art: cut short".into());
    }
    let options = DecoderOptions::default()
        .set_max_width(ART_MAX_SIDE)
        .set_max_height(ART_MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    decoder.decode_headers().map_err(|e| format!("art: {e:?}"))?;
    let info = decoder.info().ok_or("art: no size")?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w > ART_MAX_SIDE || h > ART_MAX_SIDE {
        return Err(format!("art of {w}x{h} is not used"));
    }
    let rgb = decoder.decode().map_err(|e| format!("art: {e:?}"))?;
    if rgb.len() < w * h * 3 {
        return Err("art: short".into());
    }
    Image::from_rgba(ART_PX, ART_PX, square(&rgb, w, h, ART_PX))
}

/// The centre square of a w×h RGB image, scaled to side×side RGBA by
/// averaging the source pixels under each target pixel.
fn square(rgb: &[u8], w: usize, h: usize, side: usize) -> Vec<u8> {
    let n = w.min(h);
    let (x0, y0) = ((w - n) / 2, (h - n) / 2);
    let mut out = Vec::with_capacity(side * side * 4);
    for ty in 0..side {
        let (sy0, sy1) = (y0 + ty * n / side, y0 + ((ty + 1) * n / side).max(ty * n / side + 1));
        for tx in 0..side {
            let (sx0, sx1) = (x0 + tx * n / side, x0 + ((tx + 1) * n / side).max(tx * n / side + 1));
            let mut sum = [0u32; 3];
            let mut count = 0;
            for sy in sy0..sy1.min(h) {
                for sx in sx0..sx1.min(w) {
                    let p = &rgb[(sy * w + sx) * 3..][..3];
                    for (s, &c) in sum.iter_mut().zip(p) {
                        *s += c as u32;
                    }
                    count += 1;
                }
            }
            let count = count.max(1);
            out.extend(sum.map(|s| (s / count) as u8));
            out.push(255);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ART: &[u8] = include_bytes!("../tests/data/art.jpg");
    const WIDE: &[u8] = include_bytes!("../tests/data/wide.jpg");

    /// The colour at (x, y) of `img` drawn at its own size on black.
    fn pixel(img: &Image, x: usize, y: usize) -> (u32, u32, u32) {
        let mut c = nest_ui::canvas::Canvas::new(ART_PX);
        c.image(img, ART_PX as f32 / 2.0, ART_PX as f32 / 2.0, ART_PX as f32, 1.0);
        let p = c.get(x, y);
        (p >> 16 & 0xff, p >> 8 & 0xff, p & 0xff)
    }

    #[test]
    fn decodes_the_test_art_to_a_square() {
        let img = decode(ART).unwrap();
        assert_eq!((img.width(), img.height()), (ART_PX, ART_PX));
        let (r, _, b) = pixel(&img, 2, 2);
        assert!(r > b, "top left is reddish");
        let (r, _, b) = pixel(&img, ART_PX - 3, ART_PX - 3);
        assert!(b > r, "bottom right is bluish");
    }

    #[test]
    fn refuses_too_many_bytes() {
        let mut big = ART.to_vec();
        big.resize(600 * 1024, 0);
        assert!(decode(&big).is_err());
    }

    #[test]
    fn refuses_a_side_over_1024() {
        assert!(decode(WIDE).is_err());
    }

    #[test]
    fn refuses_what_is_not_jpeg() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
        assert!(decode(&png).is_err());
        assert!(decode(&[]).is_err());
        assert!(decode(&ART[..ART.len() / 2]).is_err());
    }
}

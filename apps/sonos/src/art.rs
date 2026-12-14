//! Album art: what the speaker's `/getaa` serves (JPEG, now and then PNG),
//! made into a small square image for the face. Everything from the
//! network is limited before it is decoded: its size in bytes and in pixels.

use nest_ui::canvas::Image;

/// The art's side as decoded, in pixels: drawn at 192, a little room to spare.
pub const ART_PX: usize = 200;
pub const ART_MAX_BYTES: usize = 1024 * 1024;
/// Services hand Sonos art up to 1500 or so a side.
pub const ART_MAX_SIDE: usize = 2048;

/// JPEG or PNG bytes to a square ART_PX image: the centre square, scaled once.
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    if bytes.len() > ART_MAX_BYTES {
        return Err(format!("{} bytes of art is too many", bytes.len()));
    }
    let (w, h, rgb) = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { png(bytes)? } else { jpeg(bytes)? };
    Image::from_rgba(ART_PX, ART_PX, square(&rgb, w, h, ART_PX))
}

fn jpeg(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    use zune_jpeg::JpegDecoder;

    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err("art: not JPEG or PNG".into());
    }
    // The decoder fills in a JPEG cut short; a whole one ends with EOI.
    if !bytes.ends_with(&[0xff, 0xd9]) {
        return Err("art: cut short".into());
    }
    let options = DecoderOptions::default()
        .set_max_width(ART_MAX_SIDE)
        .set_max_height(ART_MAX_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| format!("art: {e:?}"))?;
    let info = decoder.info().ok_or("art: no size")?;
    let (w, h) = (info.width as usize, info.height as usize);
    check(w, h)?;
    let rgb = decoder.decode().map_err(|e| format!("art: {e:?}"))?;
    if rgb.len() < w * h * 3 {
        return Err("art: short".into());
    }
    Ok((w, h, rgb))
}

fn png(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut dec = png::Decoder::new(bytes);
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = dec.read_info().map_err(|e| format!("art: {e}"))?;
    let (w, h) = (r.info().width as usize, r.info().height as usize);
    check(w, h)?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| format!("art: {e}"))?;
    buf.truncate(info.buffer_size());
    // On black, as it is drawn.
    let rgb: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => {
            buf.chunks(4).flat_map(|p| [0, 1, 2].map(|i| (p[i] as u32 * p[3] as u32 / 255) as u8)).collect()
        }
        png::ColorType::GrayscaleAlpha => {
            buf.chunks(2).flat_map(|p| [(p[0] as u32 * p[1] as u32 / 255) as u8; 3]).collect()
        }
        other => return Err(format!("art: unsupported colours ({other:?})")),
    };
    if rgb.len() < w * h * 3 {
        return Err("art: short".into());
    }
    Ok((w, h, rgb))
}

fn check(w: usize, h: usize) -> Result<(), String> {
    if w == 0 || h == 0 || w > ART_MAX_SIDE || h > ART_MAX_SIDE {
        return Err(format!("art of {w}x{h} is not used"));
    }
    Ok(())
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

    const JPG: &[u8] = include_bytes!("../tests/data/art.jpg");
    const PNG: &[u8] = include_bytes!("../tests/data/art.png");

    fn pixel(img: &Image, x: usize, y: usize) -> (u32, u32, u32) {
        let mut c = nest_ui::canvas::Canvas::new(ART_PX);
        c.image(img, ART_PX as f32 / 2.0, ART_PX as f32 / 2.0, ART_PX as f32, 1.0);
        let p = c.get(x, y);
        (p >> 16 & 0xff, p >> 8 & 0xff, p & 0xff)
    }

    #[test]
    fn decodes_jpeg_and_png() {
        let img = decode(JPG).unwrap();
        assert_eq!((img.width(), img.height()), (ART_PX, ART_PX));
        let img = decode(PNG).unwrap();
        let (r, _, b) = pixel(&img, 5, 100);
        assert!(r > 200 && b < 50, "left half red");
        let (r, _, b) = pixel(&img, ART_PX - 5, 100);
        assert!(b > 200 && r < 50, "right half blue");
    }

    #[test]
    fn refuses_rubbish() {
        assert!(decode(&[]).is_err());
        assert!(decode(b"<html>").is_err());
        assert!(decode(&JPG[..JPG.len() / 2]).is_err());
        assert!(decode(&PNG[..PNG.len() / 2]).is_err());
        let mut big = JPG.to_vec();
        big.resize(ART_MAX_BYTES + 1, 0);
        assert!(decode(&big).is_err());
    }
}

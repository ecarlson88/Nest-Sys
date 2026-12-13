//! Draws the app's icon, apps/macropad/pack/icon.png: four round keys inside
//! the ring.
//!
//!     cargo run -p macropad --example icon

use nest_ui::canvas::Canvas;

fn main() -> std::io::Result<()> {
    const BLUE: u32 = 0x2fa8ff;
    const KEY: u32 = 0xf4f7fa;
    let mut c = Canvas::new(256);
    c.clear(0x000000);
    c.ring(128.0, 128.0, 110.0, 16.0, BLUE);
    // The ring's knob.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    c.disc(128.0 + 110.0 * s, 128.0 - 110.0 * s, 15.0, KEY);
    for (i, (x, y)) in [(98.0, 98.0), (158.0, 98.0), (98.0, 158.0), (158.0, 158.0)].into_iter().enumerate() {
        let rgb = if i == 1 { BLUE } else { KEY };
        c.disc(x, y, 23.0, rgb);
    }
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pack/icon.png");
    std::fs::write(&out, c.to_png())?;
    println!("{}", out.display());
    Ok(())
}

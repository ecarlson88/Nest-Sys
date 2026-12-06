//! The look the apps share: colours, the face's geometry, and the pieces
//! drawn the same way everywhere (wheels as a drum, the position dots, the
//! edge arc, a whole-face message and the exit arc).
//!
//! Wheels are drawn as a drum: when the choice moves, the rows roll to
//! their new places, shrinking and fading as they turn away from the
//! middle. A [`Motion`] keeps where drums, slides and arcs have got to
//! between frames.

use crate::canvas::{mix, Canvas, Weight, FACE};

pub const BG: u32 = 0x000000;
pub const FG: u32 = 0xffffff;
pub const DIM: u32 = 0x9a9a9a;
pub const DIM2: u32 = 0x4e4e4e;
pub const TRACK: u32 = 0x2c2c2c;
pub const ACCENT: u32 = 0x2fa8ff;
pub const EDIT: u32 = 0xff9a2e;
pub const RED: u32 = 0xff453a;

/// The face's centre, across and down.
pub const C: f32 = FACE as f32 / 2.0;
/// The edge arc of dials and the volume: its radius and width.
pub const EDGE_R: f32 = 212.0;
pub const EDGE_W: f32 = 26.0;
/// It starts at the lower left and runs clockwise to the lower right.
pub const EDGE_START: f32 = 135.0;
pub const EDGE_SWEEP: f32 = 270.0;

/// How quickly a drum settles: the time for it to cover 63% of the way.
const DRUM_TAU_S: f32 = 0.075;
/// Each row of a drum is this many degrees around it from the next.
const DRUM_STEP_DEG: f32 = 25.0;
/// How far from the middle, in rows, a drum's rows are seen: one either
/// side, and a row rolling in fades in over the half row beyond.
const DRUM_SHOWN: f32 = 1.5;
/// The drum's radius: how far from the middle rows sit at a quarter turn.
const DRUM_R: f32 = 190.0;

/// Where a drum has rolled to, in rows (counting on past the last row
/// rather than wrapping, so a wrap rolls the short way).
struct Drum {
    key: String,
    n: usize,
    index: usize,
    target: f32,
    pos: f32,
}

impl Drum {
    fn new() -> Drum {
        Drum { key: String::new(), n: 0, index: 0, target: 0.0, pos: 0.0 }
    }
}

/// How quickly an edge arc (a level, a dial, a meter) glides to a new
/// value: the time for it to cover 63% of the way.
const EDGE_TAU_S: f32 = 0.06;

/// Where an edge arc has got to, as a fraction of its sweep.
struct Glide {
    key: String,
    pos: f32,
}

/// What a frame needs from the frames before it: one drum, one slide and
/// one edge arc in motion at a time (a face shows at most one of each).
pub struct Motion {
    drum: Drum,
    edge: Glide,
    slide: Drum,
    /// Seconds since the last frame (at most 0.1).
    pub dt: f32,
    pub now_ms: u64,
    /// Whether something drawn this frame is still on its way.
    pub moving: bool,
    last_ms: Option<u64>,
}

impl Default for Motion {
    fn default() -> Self {
        Motion::new()
    }
}

impl Motion {
    pub fn new() -> Motion {
        let edge = Glide { key: String::new(), pos: 0.0 };
        Motion { drum: Drum::new(), edge, slide: Drum::new(), dt: 0.0, now_ms: 0, moving: false, last_ms: None }
    }

    /// Starts a frame drawn as at now_ms.
    pub fn start(&mut self, now_ms: u64) {
        let dt = self.last_ms.map_or(0.0, |t| now_ms.saturating_sub(t) as f32 / 1000.0);
        self.last_ms = Some(now_ms);
        self.dt = dt.min(0.1);
        self.now_ms = now_ms;
        self.moving = false;
    }

    /// The drum's position for wheel `key` of n rows, now on row `index`.
    pub fn drum(&mut self, key: &str, n: usize, index: usize) -> f32 {
        let d = &mut self.drum;
        if d.key != key || d.n != n {
            *d = Drum { key: key.to_owned(), n, index, target: index as f32, pos: index as f32 };
        } else if index != d.index {
            let n = n as i64;
            let mut step = (index as i64 - d.index as i64).rem_euclid(n);
            if step > n / 2 {
                step -= n;
            }
            d.target += step as f32;
            d.index = index;
        }
        d.pos += (d.target - d.pos) * (1.0 - (-self.dt / DRUM_TAU_S).exp());
        if (d.target - d.pos).abs() < 0.002 {
            d.pos = d.target;
        } else {
            self.moving = true;
        }
        d.pos
    }

    /// Where a list that does not wrap (the Controls list, the launcher's
    /// apps) has slid to, for `key` of n entries, now on `index`.
    pub fn slide(&mut self, key: &str, n: usize, index: usize) -> f32 {
        let d = &mut self.slide;
        if d.key != key || d.n != n {
            *d = Drum { key: key.to_owned(), n, index, target: index as f32, pos: index as f32 };
        }
        d.index = index;
        d.target = index as f32;
        d.pos += (d.target - d.pos) * (1.0 - (-self.dt / DRUM_TAU_S).exp());
        if (d.target - d.pos).abs() < 0.002 {
            d.pos = d.target;
        } else {
            self.moving = true;
        }
        d.pos
    }

    /// Where the edge arc of `key` is drawn, gliding towards `target`: the
    /// ring's detents come a few at a time, and remote changes in steps, so
    /// the arc would otherwise jump.
    pub fn edge(&mut self, key: &str, target: f32) -> f32 {
        let g = &mut self.edge;
        if g.key != key {
            *g = Glide { key: key.to_owned(), pos: target };
        }
        g.pos += (target - g.pos) * (1.0 - (-self.dt / EDGE_TAU_S).exp());
        if (target - g.pos).abs() < 0.001 {
            g.pos = target;
        } else {
            self.moving = true;
        }
        g.pos
    }
}

/// A whole-face message (no controls, connecting, ...).
pub fn status(canvas: &mut Canvas, title: &str, detail: &str) {
    canvas.clear(BG);
    canvas.text_centred(C, 200.0, title, 40.0, Weight::Bold, 380.0, FG);
    let lines = canvas.fonts.wrap(detail, 22.0, Weight::Regular, 320.0, 3);
    for (i, line) in lines.iter().enumerate() {
        canvas.text_centred(C, 262.0 + 32.0 * i as f32, line, 22.0, Weight::Regular, 340.0, DIM);
    }
    canvas.mask_round();
}

/// rows as a drum turned to `pos`: the row there in the middle on a pill
/// of `pill`, in `rgb`; one row above and one below, smaller and fainter.
/// A row rolling in or out fades over the last half row of its turn.
pub fn drum(canvas: &mut Canvas, rows: &[String], pos: f32, pill: u32, rgb: u32) {
    drum_rows(canvas, rows, pos, pill, rgb, true);
}

/// [`drum`] for a list that does not wrap: nothing above the first row or
/// below the last. `pos` is the row's own place, as [`Motion::slide`] gives.
pub fn drum_ends(canvas: &mut Canvas, rows: &[String], pos: f32, pill: u32, rgb: u32) {
    drum_rows(canvas, rows, pos, pill, rgb, false);
}

fn drum_rows(canvas: &mut Canvas, rows: &[String], pos: f32, pill: u32, rgb: u32, wrap: bool) {
    let n = rows.len() as i64;
    if n == 0 {
        return;
    }
    canvas.line(90.0, 240.0, 390.0, 240.0, 78.0, pill);
    let base = pos.round() as i64;
    let (lo, hi) = if !wrap {
        // Only the rows there are.
        ((base - 3).max(0), (base + 3).min(n - 1))
    } else if n >= 7 {
        (base - 3, base + 3)
    } else {
        // Each row once: a window of at most n rows around the middle.
        let lo = base - ((n - 1) / 2).min(2);
        (lo, lo + n.min(5) - 1)
    };
    for k in lo..=hi {
        let o = k as f32 - pos;
        let shown = ((DRUM_SHOWN - o.abs()) / 0.5).clamp(0.0, 1.0);
        if shown <= 0.0 {
            continue;
        }
        let theta = (o * DRUM_STEP_DEG).to_radians();
        let (sin, cos) = theta.sin_cos();
        let y = C + DRUM_R * sin;
        // Smaller and fainter as it turns away; the middle row in rgb.
        let size = (40.0 * (0.22 + 0.78 * cos.powi(6)) * 2.0).round() / 2.0;
        let faded = mix(BG, DIM, cos * cos);
        let colour = mix(BG, mix(faded, rgb, (1.0 - o.abs()).clamp(0.0, 1.0)), shown);
        let half_chord = (C * C - (y - C) * (y - C)).max(0.0).sqrt();
        let width = (2.0 * half_chord - 70.0).clamp(60.0, 320.0);
        let text = &rows[k.rem_euclid(n) as usize];
        // A long row shrinks to fit (down to 70%) before it is cut short.
        let natural = canvas.fonts.width(text, size, Weight::Bold);
        let size = if natural > width { ((size * (width / natural).max(0.7)) * 2.0).floor() / 2.0 } else { size };
        canvas.text_centred(C, y, text, size, Weight::Bold, width, colour);
    }
}

/// Where the focus is among n: dots, or "i / n" when they would not fit.
pub fn dots(i: usize, n: usize, canvas: &mut Canvas) {
    if n <= 1 {
        return;
    }
    if n > 14 {
        canvas.text_centred(C, 446.0, &format!("{} / {}", i + 1, n), 18.0, Weight::Regular, 200.0, DIM);
        return;
    }
    let gap = 15.0;
    let left = C - gap * (n as f32 - 1.0) / 2.0;
    for k in 0..n {
        let (r, rgb) = if k == i { (4.5, FG) } else { (3.0, DIM2) };
        canvas.disc(left + gap * k as f32, 446.0, r, rgb);
    }
}

/// The track and fill of a dial or the volume around the face's edge.
pub fn edge(canvas: &mut Canvas, fraction: f32, rgb: u32, knob: bool) {
    canvas.arc(C, C, EDGE_R, EDGE_W, EDGE_START, EDGE_SWEEP, TRACK);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        canvas.arc(C, C, EDGE_R, EDGE_W, EDGE_START, EDGE_SWEEP * f, rgb);
    }
    if knob {
        let a = (EDGE_START + EDGE_SWEEP * f).to_radians();
        canvas.disc(C + EDGE_R * a.cos(), C + EDGE_R * a.sin(), EDGE_W / 2.0 + 4.0, FG);
    }
}

/// A hold on its way to leaving an app: the edge fills, from the top and
/// clockwise, as it goes on (progress 0 to 1, from input::HOLD_MS to
/// input::LONG_HOLD_MS), with what it leads to written under it. Every app
/// draws its exit this way, so leaving feels the same everywhere.
pub fn exit_arc(canvas: &mut Canvas, progress: f32, text: &str) {
    canvas.arc(C, C, EDGE_R + 8.0, 14.0, -90.0, 360.0 * progress.clamp(0.0, 1.0), RED);
    canvas.text_centred(C, 400.0, text, 19.0, Weight::Regular, 300.0, RED);
}

/// How far a hold that began at `held_ms` has got towards a long hold, at
/// `now_ms` (0 at input::HOLD_MS, 1 at input::LONG_HOLD_MS).
pub fn exit_progress(held_ms: u64, now_ms: u64) -> f32 {
    let span = (crate::input::LONG_HOLD_MS - crate::input::HOLD_MS) as f32;
    (now_ms.saturating_sub(held_ms) as f32 / span).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motion(dt: f32) -> Motion {
        Motion { dt, ..Motion::new() }
    }

    #[test]
    fn an_edge_arc_glides_to_a_new_value() {
        let mut a = motion(0.03);
        // A new control starts where it is, without gliding in.
        assert_eq!(a.edge("Zone.gain", 0.5), 0.5);
        assert!(!a.moving);
        // A step up is covered over a few frames, not at once.
        let first = a.edge("Zone.gain", 0.6);
        assert!(first > 0.5 && first < 0.6, "{first}");
        assert!(a.moving);
        let mut pos = first;
        for _ in 0..20 {
            a.moving = false;
            pos = a.edge("Zone.gain", 0.6);
        }
        assert_eq!(pos, 0.6);
        assert!(!a.moving, "at rest once there");
        // Another control starts afresh.
        assert_eq!(a.edge("Panel.knob", 0.1), 0.1);
    }

    #[test]
    fn a_drum_rolls_the_short_way_round_a_wrap() {
        let mut a = motion(0.0);
        assert_eq!(a.drum("w", 5, 4), 4.0);
        a.dt = 1.0;
        // From the last row to the first is one step on, not four back.
        assert_eq!(a.drum("w", 5, 0), 5.0);
    }

    /// Pixels in rows y0..y1 that are not the background.
    fn lit(c: &Canvas, y0: usize, y1: usize) -> usize {
        (y0..y1).flat_map(|y| (0..FACE).map(move |x| (x, y))).filter(|&(x, y)| c.get(x, y) != BG).count()
    }

    #[test]
    fn a_drum_that_does_not_wrap_shows_nothing_past_its_ends() {
        let rows: Vec<String> = ["One", "Two", "Three", "Four"].iter().map(|s| s.to_string()).collect();
        let draw = |wrap: bool, pos: f32| {
            let mut c = Canvas::new(FACE);
            c.clear(BG);
            drum_rows(&mut c, &rows, pos, BG, FG, wrap);
            c
        };
        // On the first row, the wrapping drum shows the last row above it.
        assert!(lit(&draw(true, 0.0), 0, 190) > 0);
        assert_eq!(lit(&draw(false, 0.0), 0, 190), 0);
        // On the last row, nothing below it.
        assert!(lit(&draw(true, 3.0), 290, FACE) > 0);
        assert_eq!(lit(&draw(false, 3.0), 290, FACE), 0);
        // The row past the middle is still there.
        assert!(lit(&draw(false, 0.0), 290, FACE) > 0);
    }

    #[test]
    fn the_exit_fills_between_a_hold_and_a_long_hold() {
        let span = crate::input::LONG_HOLD_MS - crate::input::HOLD_MS;
        assert_eq!(exit_progress(1000, 1000), 0.0);
        assert_eq!(exit_progress(1000, 1000 + span / 2), 0.5);
        assert_eq!(exit_progress(1000, 1000 + 2 * span), 1.0);
    }
}

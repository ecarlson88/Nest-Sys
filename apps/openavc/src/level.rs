//! A level (a slider or fader): how the ring moves it, how a device's
//! reading becomes the value shown, and how often it is sent. It follows the
//! web panel's `level.js`, over OpenAVC's cases in tests/level.rs.
//!
//! What is sent is the value shown: the server scales it to the device's
//! output range.

use crate::rules::as_number;
use serde_json::Value;

/// How long the ring rests before a level that sends on release is sent.
pub const SETTLE_MS: u64 = 400;
/// The travel of one detent.
const DETENT: f64 = 0.01;
/// More detents than any level needs from end to end.
const DETENTS_MAX: i32 = 10_000;

/// The scale of a level or meter: its range, the curve along its travel,
/// and the device's own range.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    min: f64,
    max: f64,
    /// Not above 0: no snapping.
    step: f64,
    /// The dB span of a logarithmic travel.
    db: Option<f64>,
    output: Option<(f64, f64)>,
    /// The output range holds the value, rather than being stretched over it.
    limited: bool,
    /// None: one, dropped when it is 0.
    decimals: Option<usize>,
    unit: String,
    pub rate_ms: u64,
    pub on_release: bool,
}

impl Scale {
    pub fn from_json(element: &Value) -> Scale {
        let number = |key: &str| as_number(&element[key]);
        let kind = element["type"].as_str().unwrap_or("");
        let slider = kind == "slider";
        let (low, high) = if kind == "level_meter" { (-60.0, 0.0) } else { (0.0, 100.0) };
        let (mut min, mut max) = (number("min").unwrap_or(low), number("max").unwrap_or(high));
        if min > max {
            (min, max) = (max, min);
        }
        let step = number("step").unwrap_or(1.0);
        let db = (element["response"] == "logarithmic")
            .then(|| number("response_db_range").filter(|d| *d > 0.0).unwrap_or(60.0));
        let (out_min, out_max) = (number("output_min"), number("output_max"));
        let ranged = out_min.is_some() || out_max.is_some();
        let mut output = ranged.then(|| (out_min.unwrap_or(min), out_max.unwrap_or(max)));
        let held = element["scale_to_full"] == false;
        if let Some((a, b)) = output.filter(|(a, b)| held && a > b) {
            output = Some((b, a));
        }
        let decimals = match (number("display_decimals"), kind) {
            (Some(d), _) => Some(d.clamp(0.0, 10.0) as usize),
            (None, "slider") => Some(usize::from(step < 1.0)),
            (None, "fader") => Some(1),
            _ => None,
        };
        let rate = number("send_throttle_ms").unwrap_or(if slider { 100.0 } else { 50.0 });
        Scale {
            min,
            max,
            step,
            db,
            output,
            limited: output.is_some_and(|(a, b)| held || a == b),
            decimals,
            unit: element["unit"].as_str().unwrap_or("").chars().take(12).collect(),
            rate_ms: rate.clamp(0.0, 60_000.0) as u64,
            on_release: element["send_on_release"] == true,
        }
    }

    /// A device's value as the value shown; None when it is no number.
    pub fn reading(&self, raw: Option<&Value>) -> Option<f64> {
        let device = as_number(raw?)?;
        match self.output {
            Some((a, b)) if !self.limited => Some(self.min + (device - a) / (b - a) * (self.max - self.min)),
            _ => Some(device),
        }
    }

    /// The value after a turn, a hundredth of the travel a detent and at
    /// least a step, held to the range.
    pub fn turn(&self, value: f64, detents: i32) -> f64 {
        let way = f64::from(detents.signum());
        let mut value = self.hold(value);
        for _ in 0..detents.unsigned_abs().min(DETENTS_MAX as u32) {
            let next = self.hold(self.snap(self.at(self.travel(value) + way * DETENT)));
            let moved = (next - value) * way > 1e-9;
            let least = if self.step > 0.0 { self.step } else { (self.max - self.min) * DETENT };
            let next = if moved { next } else { self.hold(self.snap(value + way * least)) };
            if (next - value) * way <= 1e-9 {
                break;
            }
            value = next;
        }
        value
    }

    /// Where a value is along the travel, 0 to 1.
    pub fn fraction(&self, value: f64) -> f32 {
        self.travel(value) as f32
    }

    /// A value as shown, with its unit.
    pub fn text(&self, value: f64) -> String {
        let mut text = match self.decimals {
            Some(d) => format!("{value:.d$}"),
            None => {
                let t = format!("{value:.1}");
                t.strip_suffix(".0").map_or(t.clone(), str::to_string)
            }
        };
        if text.starts_with('-') && !text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            text.remove(0);
        }
        self.with_unit(&text)
    }

    /// The two ends of the range, as shown.
    pub fn ends(&self) -> (String, String) {
        (self.text(self.min), self.text(self.max))
    }

    pub fn with_unit(&self, text: &str) -> String {
        if self.unit.is_empty() {
            text.to_string()
        } else {
            format!("{text} {}", self.unit)
        }
    }

    fn hold(&self, value: f64) -> f64 {
        let value = value.clamp(self.min, self.max);
        match self.output {
            Some((a, b)) if self.limited => value.clamp(a, b),
            _ => value,
        }
    }

    /// The nearest step, without the noise a fraction's float leaves.
    fn snap(&self, value: f64) -> f64 {
        if self.step <= 0.0 {
            return value;
        }
        let snapped = (value / self.step + 0.5).floor() * self.step;
        let places = self.step.to_string().split_once('.').map_or(0, |(_, d)| d.len().min(10));
        format!("{snapped:.places$}").parse().unwrap_or(snapped)
    }

    /// The value at a travel.
    fn at(&self, travel: f64) -> f64 {
        let travel = travel.clamp(0.0, 1.0);
        let share = match self.db.map(|d| (d, 10f64.powf(d / 20.0) - 1.0)) {
            Some((d, all)) if all.is_finite() => (10f64.powf(d * travel / 20.0) - 1.0) / all,
            _ => travel,
        };
        self.min + share * (self.max - self.min)
    }

    fn travel(&self, value: f64) -> f64 {
        let span = self.max - self.min;
        if span <= 0.0 {
            return 0.0;
        }
        let share = ((value - self.min) / span).clamp(0.0, 1.0);
        match self.db.map(|d| (d, 10f64.powf(d / 20.0) - 1.0)) {
            Some((d, all)) if all.is_finite() => (20.0 / d * (share * all + 1.0).log10()).clamp(0.0, 1.0),
            _ => share,
        }
    }
}

/// Holds a level's values back to its rate, or until the ring rests. Only
/// the newest is kept, so nothing piles up and the last one always goes.
pub struct Sender {
    rate_ms: u64,
    on_release: bool,
    held: Option<f64>,
    set_ms: u64,
    sent_ms: Option<u64>,
}

impl Sender {
    pub fn new(rate_ms: u64, on_release: bool) -> Sender {
        Sender { rate_ms, on_release, held: None, set_ms: 0, sent_ms: None }
    }

    pub fn set(&mut self, value: f64, now_ms: u64) {
        self.held = Some(value);
        self.set_ms = now_ms;
    }

    /// The value to send now, if one is due.
    pub fn due(&mut self, now_ms: u64) -> Option<f64> {
        let at =
            if self.on_release { self.set_ms + SETTLE_MS } else { self.sent_ms.map_or(0, |sent| sent + self.rate_ms) };
        if self.held.is_none() || now_ms < at {
            return None;
        }
        self.sent_ms = Some(now_ms);
        self.held.take()
    }

    /// The value not sent yet, to send at once.
    pub fn finish(&mut self) -> Option<f64> {
        self.held.take()
    }
}

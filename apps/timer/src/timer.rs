//! The countdown of one timer, and the lengths the Set screen steps through.

/// The shortest and longest timer, and the length Set opens on when there
/// is no recent one.
pub const MIN_MS: u64 = 5_000;
pub const MAX_MS: u64 = 12 * 3_600_000;
pub const FIRST_MS: u64 = 300_000;

/// The step from `ms`, going up: 5 s below a minute, 15 s below ten, a
/// minute below an hour, five above.
fn step_up(ms: u64) -> u64 {
    if ms < 60_000 {
        5_000
    } else if ms < 600_000 {
        15_000
    } else if ms < 3_600_000 {
        60_000
    } else {
        300_000
    }
}

/// `ms` moved `steps` steps, each the size of the band it moves in, kept
/// within MIN_MS and MAX_MS.
pub fn step(ms: u64, steps: i32) -> u64 {
    let mut ms = ms.clamp(MIN_MS, MAX_MS);
    for _ in 0..steps.unsigned_abs() {
        ms = if steps > 0 {
            (ms + step_up(ms)).min(MAX_MS)
        } else {
            // Down from a band's edge uses the band below's step.
            ms.saturating_sub(step_up(ms - 1)).max(MIN_MS)
        };
    }
    ms
}

/// A length as a clock, the seconds rounded up: `0:05`, `10:00`,
/// `1:05:00`.
pub fn fmt_len(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The time left of a timer, which can be paused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    length_ms: u64,
    /// Run before the last resume.
    used_ms: u64,
    /// When it last started or resumed; None while paused.
    since_ms: Option<u64>,
}

impl Countdown {
    pub fn start(length_ms: u64, now_ms: u64) -> Countdown {
        Countdown { length_ms, used_ms: 0, since_ms: Some(now_ms) }
    }

    fn used(&self, now_ms: u64) -> u64 {
        let running = self.since_ms.map_or(0, |since| now_ms.saturating_sub(since));
        (self.used_ms + running).min(self.length_ms)
    }

    pub fn pause(&mut self, now_ms: u64) {
        if self.since_ms.is_some() {
            self.used_ms = self.used(now_ms);
            self.since_ms = None;
        }
    }

    pub fn resume(&mut self, now_ms: u64) {
        if self.since_ms.is_none() {
            self.since_ms = Some(now_ms);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.since_ms.is_none()
    }

    /// How long it has run past zero.
    pub fn over_ms(&self, now_ms: u64) -> u64 {
        let running = self.since_ms.map_or(0, |since| now_ms.saturating_sub(since));
        (self.used_ms + running).saturating_sub(self.length_ms)
    }

    pub fn length_ms(&self) -> u64 {
        self.length_ms
    }

    pub fn left_ms(&self, now_ms: u64) -> u64 {
        self.length_ms - self.used(now_ms)
    }

    pub fn is_done(&self, now_ms: u64) -> bool {
        self.left_ms(now_ms) == 0
    }

    /// The part still to run, 1 at the start and 0 at the end.
    pub fn fraction_left(&self, now_ms: u64) -> f32 {
        if self.length_ms == 0 {
            return 0.0;
        }
        self.left_ms(now_ms) as f32 / self.length_ms as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_and_pauses() {
        let mut c = Countdown::start(10_000, 1_000);
        assert_eq!(c.left_ms(4_000), 7_000);
        c.pause(4_000);
        assert_eq!(c.left_ms(60_000), 7_000);
        c.resume(60_000);
        assert_eq!(c.left_ms(61_000), 6_000);
        assert!(c.is_done(67_000) && c.left_ms(90_000) == 0);
    }

    #[test]
    fn steps_grow_with_the_length() {
        assert_eq!(step(30_000, 1), 35_000);
        assert_eq!(step(55_000, 1), 60_000);
        assert_eq!(step(60_000, 1), 75_000);
        assert_eq!(step(60_000, -1), 55_000);
        assert_eq!(step(600_000, 1), 660_000);
        assert_eq!(step(600_000, -1), 585_000);
        assert_eq!(step(3_600_000, 1), 3_900_000);
        assert_eq!(step(3_600_000, -1), 3_540_000);
        assert_eq!(step(300_000, 3), 345_000);
    }

    #[test]
    fn set_stops_at_the_ends() {
        assert_eq!(step(MIN_MS, -1), MIN_MS);
        assert_eq!(step(10_000, -50), MIN_MS);
        assert_eq!(step(MAX_MS, 1), MAX_MS);
        assert_eq!(step(MAX_MS - 60_000, 500), MAX_MS);
    }

    #[test]
    fn lengths_read_as_clocks() {
        assert_eq!(fmt_len(5_000), "0:05");
        assert_eq!(fmt_len(600_000), "10:00");
        assert_eq!(fmt_len(3_900_000), "1:05:00");
        assert_eq!(fmt_len(59_001), "1:00", "seconds round up");
    }

    #[test]
    fn over_counts_past_zero() {
        let c = Countdown::start(10_000, 0);
        assert_eq!((c.is_done(10_000), c.over_ms(52_000), c.over_ms(5_000)), (true, 42_000, 0));
        assert_eq!(c.length_ms(), 10_000);
    }
}

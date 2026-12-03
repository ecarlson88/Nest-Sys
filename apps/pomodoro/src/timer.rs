//! The presets and the countdown of one phase.

/// A minute, as the presets count it (the simulator's `--fast` shortens it).
pub const MINUTE_MS: u64 = 60_000;

/// The two ways to work: 25 minutes' focus and 5 of break, or 50 and 10.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Short,
    Long,
}

impl Preset {
    pub const ALL: [Preset; 2] = [Preset::Short, Preset::Long];

    /// How long `phase` lasts, in minutes.
    pub fn minutes(self, phase: Phase) -> u64 {
        match (self, phase) {
            (Preset::Short, Phase::Focus) => 25,
            (Preset::Short, Phase::Break) => 5,
            (Preset::Long, Phase::Focus) => 50,
            (Preset::Long, Phase::Break) => 10,
        }
    }

    /// As the Pick screen shows it.
    pub fn label(self) -> &'static str {
        match self {
            Preset::Short => "25 / 5",
            Preset::Long => "50 / 10",
        }
    }

    /// As settings.json keeps it.
    pub fn key(self) -> &'static str {
        match self {
            Preset::Short => "25/5",
            Preset::Long => "50/10",
        }
    }

    pub fn from_key(key: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.key() == key)
    }

    /// Its place in `ALL`.
    pub fn index(self) -> usize {
        match self {
            Preset::Short => 0,
            Preset::Long => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Break,
}

impl Phase {
    pub fn next(self) -> Phase {
        match self {
            Phase::Focus => Phase::Break,
            Phase::Break => Phase::Focus,
        }
    }
}

/// The time left of one phase, which can be paused.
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

/// `ms` as minutes and seconds, the seconds rounded up: a phase shows its
/// full length at its start and 0:00 only at its end.
pub fn mmss(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_25_5_and_50_10() {
        assert_eq!((Preset::Short.minutes(Phase::Focus), Preset::Short.minutes(Phase::Break)), (25, 5));
        assert_eq!((Preset::Long.minutes(Phase::Focus), Preset::Long.minutes(Phase::Break)), (50, 10));
        assert_eq!(Preset::from_key("50/10"), Some(Preset::Long));
        assert_eq!(Preset::from_key("nonsense"), None);
    }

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
    fn pause_at_the_last_second_then_resume() {
        let mut c = Countdown::start(5_000, 0);
        c.pause(4_999);
        assert!(!c.is_done(100_000));
        c.resume(100_000);
        assert_eq!(c.left_ms(100_000), 1);
        assert!(c.is_done(100_001));
    }

    #[test]
    fn shows_minutes_and_seconds_rounded_up() {
        assert_eq!(mmss(25 * MINUTE_MS), "25:00");
        assert_eq!(mmss(59_001), "1:00");
        assert_eq!(mmss(59_000), "0:59");
        assert_eq!(mmss(0), "0:00");
    }
}

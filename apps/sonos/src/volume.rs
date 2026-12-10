//! Volume while the ring turns: sent at most every VOLUME_EVERY_MS, so a
//! quick turn makes a few requests rather than dozens, and the last value
//! always sent, so the level ends where the ring stopped.

pub const VOLUME_EVERY_MS: u64 = 250;

#[derive(Default)]
pub struct Throttle {
    /// The last value sent, and when.
    sent: Option<(u8, u64)>,
    /// A value set but not sent yet.
    waiting: Option<u8>,
}

impl Throttle {
    /// The user set `percent`: the value to send now, if VOLUME_EVERY_MS has
    /// passed since the last one sent; else it waits for `tick`.
    pub fn set(&mut self, percent: u8, now_ms: u64) -> Option<u8> {
        self.waiting = Some(percent);
        self.tick(now_ms)
    }

    /// A waiting value, once VOLUME_EVERY_MS has passed since the last sent.
    pub fn tick(&mut self, now_ms: u64) -> Option<u8> {
        let percent = self.waiting?;
        match self.sent {
            Some((last, _)) if last == percent => {
                self.waiting = None;
                None
            }
            Some((_, at)) if now_ms < at + VOLUME_EVERY_MS => None,
            _ => {
                self.waiting = None;
                self.sent = Some((percent, now_ms));
                Some(percent)
            }
        }
    }

    /// Keeps `percent` to send at the next `tick`, without sending now.
    pub fn put(&mut self, percent: u8) {
        self.waiting = Some(percent);
    }

    /// Whether a value is set but not sent yet.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Drops a waiting value (volume mode left because the device changed).
    pub fn clear(&mut self) {
        self.waiting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_value_goes_at_once() {
        assert_eq!(Throttle::default().set(40, 0), Some(40));
    }

    #[test]
    fn values_within_250_ms_wait() {
        let mut t = Throttle::default();
        t.set(40, 0);
        assert_eq!(t.set(41, 100), None);
        assert_eq!(t.set(42, 200), None);
        assert_eq!(t.tick(249), None);
        assert_eq!(t.tick(250), Some(42));
        assert_eq!(t.tick(600), None);
    }

    #[test]
    fn last_value_is_always_sent() {
        let mut t = Throttle::default();
        t.set(40, 0);
        t.set(45, 10);
        let sent: Vec<u8> = (11..=1_000).filter_map(|ms| t.tick(ms)).collect();
        assert_eq!(sent, [45]);
    }

    #[test]
    fn a_value_already_sent_is_not_sent_again() {
        let mut t = Throttle::default();
        t.set(40, 0);
        assert_eq!(t.set(40, 300), None);
        assert_eq!(t.tick(600), None);
    }

    #[test]
    fn put_waits_for_tick() {
        let mut t = Throttle::default();
        t.put(40);
        assert!(t.is_waiting());
        assert_eq!(t.tick(0), Some(40));
        assert!(!t.is_waiting());
    }

    #[test]
    fn clear_drops_the_waiting_value() {
        let mut t = Throttle::default();
        t.set(40, 0);
        t.set(45, 10);
        t.clear();
        assert_eq!(t.tick(1_000), None);
    }
}

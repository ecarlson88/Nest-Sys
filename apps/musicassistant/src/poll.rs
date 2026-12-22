//! When to ask the player what it is playing. The server is on the same
//! network and answers in milliseconds, so the app polls often while the
//! screen is on, rarely while it is off, at once after anything changes,
//! and at the moment a track should end.

/// Between polls while the screen is on.
pub const POLL_MS: u64 = 2_000;
/// Between polls while the screen is off.
pub const POLL_OFF_MS: u64 = 15_000;
/// A track's end is polled this long after it should have come.
pub const TRACK_END_SLACK_MS: u64 = 700;

#[derive(Default)]
pub struct Poller {
    in_flight: bool,
    last_ms: Option<u64>,
    soon: bool,
    track_end_ms: Option<u64>,
}

impl Poller {
    /// Whether a poll should leave now; never while one is in flight.
    pub fn due(&self, now_ms: u64, screen_on: bool) -> bool {
        if self.in_flight {
            return false;
        }
        let every = if screen_on { POLL_MS } else { POLL_OFF_MS };
        let regular = self.last_ms.is_none_or(|last| now_ms >= last + every);
        let track_end = self.track_end_ms.is_some_and(|end| now_ms >= end + TRACK_END_SLACK_MS);
        regular || self.soon || track_end
    }

    pub fn started(&mut self) {
        self.in_flight = true;
        self.soon = false;
        self.track_end_ms = None;
    }

    pub fn finished(&mut self, now_ms: u64) {
        self.in_flight = false;
        self.last_ms = Some(now_ms);
    }

    /// Poll as soon as nothing is in flight (after a command, on waking).
    pub fn soon(&mut self) {
        self.soon = true;
    }

    pub fn track_ends_at(&mut self, at_ms: Option<u64>) {
        self.track_end_ms = at_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polled_at(at_ms: u64) -> Poller {
        let mut p = Poller::default();
        p.started();
        p.finished(at_ms);
        p
    }

    #[test]
    fn first_at_once_then_every_two_seconds() {
        assert!(Poller::default().due(0, true));
        let p = polled_at(1_000);
        assert!(!p.due(2_999, true));
        assert!(p.due(3_000, true));
        assert!(!p.due(15_999, false));
        assert!(p.due(16_000, false));
    }

    #[test]
    fn never_two_in_flight_and_soon_once() {
        let mut p = polled_at(0);
        p.started();
        p.soon();
        assert!(!p.due(100_000, true));
        p.finished(100_000);
        assert!(p.due(100_000, true));
        p.started();
        p.finished(100_010);
        assert!(!p.due(100_020, true));
    }

    #[test]
    fn polls_when_the_track_ends() {
        let mut p = polled_at(0);
        p.track_ends_at(Some(1_000));
        assert!(!p.due(1_699, true));
        assert!(p.due(1_700, true));
    }
}

//! When to ask Spotify what is playing. The Web API pushes nothing, so the
//! app polls: often while someone may be looking, rarely while the screen
//! is off, at once after anything changes, and never while Spotify has
//! asked it to wait.

/// Between polls while the screen is on.
pub const POLL_MS: u64 = 5_000;
/// Between polls while the screen is off.
pub const POLL_OFF_MS: u64 = 30_000;
/// A track's end is polled this long after it should have come.
pub const TRACK_END_SLACK_MS: u64 = 1_000;
/// The longest `Retry-After` kept, so a strange header cannot wedge the app.
pub const RETRY_AFTER_MAX_MS: u64 = 3_600_000;

#[derive(Default)]
pub struct Poller {
    in_flight: bool,
    /// When the last poll's reply came; None before the first.
    last_ms: Option<u64>,
    /// Poll as soon as nothing is in flight.
    soon: bool,
    /// When the track should end; used by one poll.
    track_end_ms: Option<u64>,
    /// Nothing is sent before this (429).
    held_until_ms: u64,
}

impl Poller {
    /// Whether a poll should leave now. Never while one is in flight or held.
    pub fn due(&self, now_ms: u64, screen_on: bool) -> bool {
        if self.in_flight || self.held(now_ms) {
            return false;
        }
        let every = if screen_on { POLL_MS } else { POLL_OFF_MS };
        let regular = self.last_ms.is_none_or(|last| now_ms >= last + every);
        let track_end = self.track_end_ms.is_some_and(|end| now_ms >= end + TRACK_END_SLACK_MS);
        regular || self.soon || track_end
    }

    pub fn started(&mut self, _now_ms: u64) {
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

    /// Also poll at this time (plus the slack); None clears it.
    pub fn track_ends_at(&mut self, at_ms: Option<u64>) {
        self.track_end_ms = at_ms;
    }

    /// 429: nothing, polls or commands, before `now_ms + retry_after_ms`
    /// (capped at RETRY_AFTER_MAX_MS; 0 waits POLL_MS).
    pub fn hold(&mut self, now_ms: u64, retry_after_ms: u64) {
        let wait = if retry_after_ms == 0 { POLL_MS } else { retry_after_ms.min(RETRY_AFTER_MAX_MS) };
        self.held_until_ms = now_ms + wait;
    }

    pub fn held(&self, now_ms: u64) -> bool {
        now_ms < self.held_until_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A poller whose last poll finished at `at_ms`.
    fn polled_at(at_ms: u64) -> Poller {
        let mut p = Poller::default();
        p.started(at_ms);
        p.finished(at_ms);
        p
    }

    #[test]
    fn first_poll_is_at_once() {
        assert!(Poller::default().due(0, true));
    }

    #[test]
    fn polls_every_five_seconds() {
        let p = polled_at(1_000);
        assert!(!p.due(5_999, true));
        assert!(p.due(6_000, true));
    }

    #[test]
    fn polls_every_thirty_seconds_with_the_screen_off() {
        let p = polled_at(0);
        assert!(!p.due(29_999, false));
        assert!(p.due(30_000, false));
    }

    #[test]
    fn never_two_in_flight() {
        let mut p = Poller::default();
        p.started(0);
        assert!(!p.due(100_000, true));
        p.finished(100_000);
        assert!(p.due(105_000, true));
    }

    #[test]
    fn soon_polls_once_nothing_is_in_flight() {
        let mut p = polled_at(0);
        p.started(1_000);
        p.soon();
        assert!(!p.due(1_500, true));
        p.finished(2_000);
        assert!(p.due(2_000, true));
        p.started(2_000);
        p.finished(2_100);
        assert!(!p.due(2_200, true), "soon is used once");
    }

    #[test]
    fn polls_when_the_track_ends() {
        let mut p = polled_at(0);
        p.track_ends_at(Some(2_000));
        assert!(!p.due(2_999, true));
        assert!(p.due(3_000, true));
    }

    #[test]
    fn a_past_track_end_polls_once() {
        let mut p = polled_at(0);
        p.track_ends_at(Some(0));
        assert!(p.due(1_000, true));
        p.started(1_000);
        p.finished(5_000);
        assert!(!p.due(9_999, true));
        assert!(p.due(10_000, true));
    }

    #[test]
    fn held_sends_nothing() {
        let mut p = Poller::default();
        p.hold(0, 20_000);
        assert!(p.held(19_999));
        assert!(!p.due(19_999, true));
        assert!(!p.held(20_000));
        assert!(p.due(20_000, true));
    }

    #[test]
    fn retry_after_is_kept_within_bounds() {
        let mut p = Poller::default();
        p.hold(0, 0);
        assert!(p.held(POLL_MS - 1));
        assert!(!p.held(POLL_MS));
        p.hold(0, 10 * 24 * 3_600_000);
        assert!(p.held(RETRY_AFTER_MAX_MS - 1));
        assert!(!p.held(RETRY_AFTER_MAX_MS));
    }
}

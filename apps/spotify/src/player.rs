//! What Spotify says is playing, as the app keeps it: the reply to
//! `GET /v1/me/player`, cut down to what the screen shows.

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub name: String,
    /// The artists, joined for one row.
    pub artists: String,
    pub art_url: Option<String>,
    /// 0 when Spotify did not say.
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub supports_volume: bool,
    pub volume_percent: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub track: Option<Track>,
    pub device: Device,
    pub is_playing: bool,
    pub progress_ms: u64,
}

impl Playback {
    fn duration_ms(&self) -> u64 {
        self.track.as_ref().map_or(0, |t| t.duration_ms)
    }

    /// Progress at `now_ms` for a reply received at `at_ms`: counts up while
    /// playing, never past the duration. A duration of 0 is unknown: then it
    /// stands still.
    pub fn progress_at(&self, at_ms: u64, now_ms: u64) -> u64 {
        let duration = self.duration_ms();
        if !self.is_playing || duration == 0 {
            return self.progress_ms;
        }
        (self.progress_ms + now_ms.saturating_sub(at_ms)).min(duration.max(self.progress_ms))
    }

    /// When the track should end, for a reply received at `at_ms`; None when
    /// paused, with no track, or the duration unknown or already passed.
    pub fn ends_at(&self, at_ms: u64) -> Option<u64> {
        let duration = self.duration_ms();
        (self.is_playing && duration > self.progress_ms).then(|| at_ms + (duration - self.progress_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playback(progress_ms: u64, duration_ms: u64, is_playing: bool) -> Playback {
        let track = Track {
            id: "t".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: None,
            duration_ms,
        };
        let device = Device { supports_volume: true, volume_percent: Some(40) };
        Playback { track: Some(track), device, is_playing, progress_ms }
    }

    #[test]
    fn progress_counts_up_while_playing() {
        assert_eq!(playback(10_000, 200_000, true).progress_at(1_000, 6_000), 15_000);
    }

    #[test]
    fn progress_stops_at_the_duration() {
        assert_eq!(playback(199_000, 200_000, true).progress_at(0, 10_000), 200_000);
    }

    #[test]
    fn paused_progress_stands_still() {
        assert_eq!(playback(10_000, 200_000, false).progress_at(0, 10_000), 10_000);
    }

    #[test]
    fn unknown_duration_does_not_count() {
        let p = playback(10_000, 0, true);
        assert_eq!(p.progress_at(0, 10_000), 10_000);
        assert_eq!(p.ends_at(0), None);
    }

    #[test]
    fn ends_at_is_when_the_rest_runs_out() {
        assert_eq!(playback(190_000, 200_000, true).ends_at(5_000), Some(15_000));
        assert_eq!(playback(190_000, 200_000, false).ends_at(5_000), None, "paused");
        assert_eq!(playback(200_000, 200_000, true).ends_at(5_000), None, "at the end");
        assert_eq!(playback(250_000, 200_000, true).ends_at(5_000), None, "past the end");
    }

    #[test]
    fn no_track_has_no_end() {
        let p = Playback { track: None, ..playback(0, 200_000, true) };
        assert_eq!(p.ends_at(0), None);
    }
}

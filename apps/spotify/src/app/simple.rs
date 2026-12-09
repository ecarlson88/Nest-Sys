//! The simple controls: a click is play/pause and the ring is volume, with
//! what each did shown over the art for a moment.

use super::*;

/// An overlay shows in full this long after the click or turn, then fades.
pub const OVERLAY_HOLD_MS: u64 = 600;
pub const OVERLAY_FADE_MS: u64 = 400;

/// What the overlay shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    /// Paused by the click: the pause icon.
    Paused,
    /// Played by the click: the play icon.
    Playing,
    /// The ring turned: the volume level.
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay {
    pub kind: OverlayKind,
    /// 1.0 while held, falling to 0.0 as it fades.
    pub strength: f32,
}

impl App {
    /// What shows over the art at `now_ms`, if anything.
    pub fn overlay(&self, now_ms: u64) -> Option<Overlay> {
        let (kind, from) = self.overlay_from?;
        let age = now_ms.saturating_sub(from);
        if age >= OVERLAY_HOLD_MS + OVERLAY_FADE_MS {
            return None;
        }
        let fading = age.saturating_sub(OVERLAY_HOLD_MS) as f32;
        Some(Overlay { kind, strength: 1.0 - fading / OVERLAY_FADE_MS as f32 })
    }

    /// True while the user is setting the volume: Spotify's answers lag
    /// behind the ring, so the level on screen stands.
    pub(super) fn adjusting_volume(&self, now_ms: u64) -> bool {
        self.mode == Mode::Volume || self.overlay(now_ms).is_some_and(|o| o.kind == OverlayKind::Volume)
    }

    /// The ring is volume; a device that cannot set it gets nothing.
    pub(super) fn simple_turn(&mut self, detents: i32, now_ms: u64) {
        if !self.current.as_ref().is_some_and(|p| p.device.supports_volume) {
            return;
        }
        self.overlay_from = Some((OverlayKind::Volume, now_ms));
        self.set_volume(detents, now_ms);
    }

    /// A click toggles play/pause, unless Spotify has asked the app to wait.
    pub(super) fn simple_click(&mut self, now_ms: u64) {
        if self.poller.held(now_ms) {
            self.sounds.push(Sound::End);
            return;
        }
        self.toggle_play(now_ms);
        if let Some(p) = &self.current {
            let kind = if p.is_playing { OverlayKind::Playing } else { OverlayKind::Paused };
            self.overlay_from = Some((kind, now_ms));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{drop_art, playing, poll_answer, track_playback};
    use super::super::*;
    use nest_ui::input::HOLD_MS;

    fn simple() -> App {
        playing().with_controls(Controls::Simple)
    }

    fn turn(a: &mut App, detents: i32, now_ms: u64) {
        a.handle(Event::Turn(detents), now_ms);
    }

    fn click(a: &mut App, now_ms: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, now_ms);
        }
    }

    fn hold(a: &mut App, now_ms: u64) {
        a.handle(Event::Down, now_ms);
        a.handle(Event::Hold, now_ms + HOLD_MS);
        a.handle(Event::Up, now_ms + HOLD_MS + 300);
    }

    fn sent(a: &mut App) -> Vec<Request> {
        drop_art(a);
        a.out.drain(..).map(|s| s.request).collect()
    }

    fn answer_last(a: &mut App, now_ms: u64, outcome: Outcome) {
        let sent = a.out.pop().expect("a request went out");
        a.reply(Reply { id: sent.id, outcome }, now_ms);
    }

    #[test]
    fn click_toggles_play_pause_at_once_and_sends() {
        let mut a = simple();
        assert_eq!(a.screen(), Screen::Simple);
        sent(&mut a);
        click(&mut a, 1_000);
        assert!(!a.playback().unwrap().is_playing);
        assert_eq!(sent(&mut a), [Request::Pause]);
        let o = a.overlay(1_000).unwrap();
        assert_eq!((o.kind, o.strength), (OverlayKind::Paused, 1.0));
        click(&mut a, 2_000);
        assert_eq!(sent(&mut a), [Request::Play]);
        assert_eq!(a.overlay(2_000).unwrap().kind, OverlayKind::Playing);
    }

    #[test]
    fn click_while_rate_limited_sends_nothing_and_sounds_end() {
        let mut a = simple();
        sent(&mut a);
        click(&mut a, 5_000);
        answer_last(&mut a, 5_100, Outcome::RateLimited { retry_after_ms: 20_000 });
        a.send(Request::Poll, 5_200);
        answer_last(&mut a, 5_300, Outcome::Player(Some(track_playback(true, 15_300))));
        assert_eq!(a.screen(), Screen::Simple);
        a.out.clear();
        a.sounds.clear();
        click(&mut a, 6_000);
        assert!(a.playback().unwrap().is_playing, "nothing changes on screen");
        a.tick(6_000);
        assert!(sent(&mut a).is_empty(), "and nothing is sent");
        assert!(a.sounds.contains(&Sound::End));
    }

    #[test]
    fn the_overlay_holds_fades_and_goes() {
        let mut a = simple();
        click(&mut a, 1_000);
        assert_eq!(a.overlay(1_000 + OVERLAY_HOLD_MS).unwrap().strength, 1.0);
        let half = a.overlay(1_000 + OVERLAY_HOLD_MS + OVERLAY_FADE_MS / 2).unwrap().strength;
        assert!((half - 0.5).abs() < 1e-6, "{half}");
        assert!(a.overlay(1_000 + OVERLAY_HOLD_MS + OVERLAY_FADE_MS).is_none());
    }

    #[test]
    fn the_ring_sets_volume_and_shows_the_level() {
        let mut a = simple();
        sent(&mut a);
        turn(&mut a, 5, 1_000);
        assert_eq!(a.playback().unwrap().device.volume_percent, Some(45));
        assert_eq!(sent(&mut a), [Request::Volume(45)]);
        assert_eq!(a.overlay(1_000).unwrap().kind, OverlayKind::Volume);
        assert!(a.sounds.contains(&Sound::Tick));
    }

    #[test]
    fn the_ring_does_nothing_without_volume_support() {
        let mut a = App::new(true, Some(60_000), 0).with_controls(Controls::Simple);
        let mut p = track_playback(true, 10_000);
        p.device.supports_volume = false;
        poll_answer(&mut a, 0, Outcome::Player(Some(p)));
        sent(&mut a);
        a.sounds.clear();
        turn(&mut a, 5, 1_000);
        a.tick(1_300);
        assert!(sent(&mut a).is_empty());
        assert!(a.sounds.is_empty());
        assert!(a.overlay(1_000).is_none());
    }

    #[test]
    fn a_poll_just_after_a_turn_keeps_the_users_volume() {
        let mut a = simple();
        sent(&mut a);
        turn(&mut a, 3, 0);
        assert_eq!(sent(&mut a), [Request::Volume(43)]);
        // Spotify's poll lags behind the turn.
        a.send(Request::Poll, 100);
        let mut lagging = track_playback(true, 10_100);
        lagging.device.volume_percent = Some(40);
        answer_last(&mut a, 120, Outcome::Player(Some(lagging)));
        assert_eq!(a.playback().unwrap().device.volume_percent, Some(43));
    }

    #[test]
    fn switching_to_simple_from_volume_mode_leaves_volume_mode() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        assert_eq!(a.screen(), Screen::Volume);
        hold(&mut a, 1_000);
        turn(&mut a, 2, 2_000);
        click(&mut a, 2_100);
        assert_eq!(a.controls(), Controls::Simple);
        hold(&mut a, 3_000);
        assert_eq!(a.screen(), Screen::Simple);
        sent(&mut a);
        click(&mut a, 4_000);
        assert_eq!(sent(&mut a), [Request::Pause]);
        turn(&mut a, 3, 4_100);
        assert!(sent(&mut a).contains(&Request::Volume(43)));
    }
}

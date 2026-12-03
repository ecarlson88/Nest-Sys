//! What the app is: its screens, what Spotify's replies do to them, and (in
//! `handle`) what the ring and click do. No display, ring, clock or network
//! of its own: time, input and replies come in as arguments, and requests
//! go out in `out`, so tests drive it through whole sessions.

use crate::net::{Outcome, Problem, Reply, Request, Sent};
use crate::player::Playback;
use crate::poll::Poller;
use nest_ui::input::Event;
use nest_ui::Sound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Volume,
    Previous,
    PlayPause,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    SignInAgain,
    Back,
}

impl MenuItem {
    pub fn label(self) -> &'static str {
        match self {
            MenuItem::SignInAgain => "Sign in again",
            MenuItem::Back => "Back",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Not signed in: the setup QR code (M4).
    Setup,
    /// Signed in, no reply yet: the logo.
    Starting,
    Playing {
        focus: Control,
    },
    Volume,
    /// Nothing playing, or no active device: the logo.
    Idle,
    Problem(Problem),
    SignInExpired,
    Menu {
        at: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    On,
    Off,
}

/// What Spotify's replies say, under whatever the user has open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Starting,
    Playing,
    Idle,
    Problem(Problem),
    SignInExpired,
}

/// What the user has open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Controls,
    Setup,
}

pub struct App {
    /// When the click, still down, became a hold.
    pub held_ms: Option<u64>,
    pub quit: bool,
    /// Requests for the network thread to take.
    pub out: Vec<Sent>,
    /// Sounds for the front end to play.
    pub sounds: Vec<Sound>,
    signed_in: bool,
    screen_off_ms: Option<u64>,
    status: Status,
    mode: Mode,
    /// The menu, over `mode`, with the item at the middle.
    menu: Option<usize>,
    focus: Control,
    /// The playback shown, and when its reply came.
    current: Option<Playback>,
    received_ms: u64,
    poller: Poller,
    /// The id the next request takes.
    next_id: u64,
    /// The poll in flight.
    poll_id: Option<u64>,
    /// The latest command's id: polls sent before it are not shown.
    command_id: u64,
    /// After SignInExpired, nothing is sent.
    stopped: bool,
    /// The last input of any kind.
    touched_ms: u64,
}

impl App {
    pub const MENU: [MenuItem; 2] = [MenuItem::SignInAgain, MenuItem::Back];

    pub fn new(signed_in: bool, screen_off_ms: Option<u64>, now_ms: u64) -> App {
        App {
            held_ms: None,
            quit: false,
            out: Vec::new(),
            sounds: Vec::new(),
            signed_in,
            screen_off_ms,
            status: Status::Starting,
            mode: if signed_in { Mode::Controls } else { Mode::Setup },
            menu: None,
            focus: Control::PlayPause,
            current: None,
            received_ms: now_ms,
            poller: Poller::default(),
            next_id: 1,
            poll_id: None,
            command_id: 0,
            stopped: false,
            touched_ms: now_ms,
        }
    }

    pub fn screen(&self) -> Screen {
        if let Some(at) = self.menu {
            return Screen::Menu { at };
        }
        match (self.mode, self.status) {
            (Mode::Setup, _) => Screen::Setup,
            (_, Status::Starting) => Screen::Starting,
            (_, Status::Playing) => Screen::Playing { focus: self.focus },
            (_, Status::Idle) => Screen::Idle,
            (_, Status::Problem(p)) => Screen::Problem(p),
            (_, Status::SignInExpired) => Screen::SignInExpired,
        }
    }

    /// The playback shown: the last reply, with the user's Play/Pause applied.
    pub fn playback(&self) -> Option<&Playback> {
        self.current.as_ref()
    }

    /// (progress, duration) at `now_ms`, counting up between polls.
    pub fn progress(&self, now_ms: u64) -> Option<(u64, u64)> {
        let p = self.current.as_ref()?;
        let track = p.track.as_ref()?;
        Some((p.progress_at(self.received_ms, now_ms), track.duration_ms))
    }

    pub fn light(&self, now_ms: u64) -> Light {
        match self.screen_off_ms {
            Some(ms) if now_ms.saturating_sub(self.touched_ms) >= ms => Light::Off,
            _ => Light::On,
        }
    }

    /// The art to have on screen; None while the screen is off.
    pub fn art_wanted(&self, now_ms: u64) -> Option<&str> {
        if self.light(now_ms) == Light::Off {
            return None;
        }
        self.current.as_ref()?.track.as_ref()?.art_url.as_deref()
    }

    pub fn handle(&mut self, _ev: Event, _now_ms: u64) {
        unimplemented!()
    }

    pub fn reply(&mut self, reply: Reply, now_ms: u64) {
        let was_poll = self.poll_id == Some(reply.id);
        if was_poll {
            self.poll_id = None;
            self.poller.finished(now_ms);
        }
        match reply.outcome {
            Outcome::Player(playback) => {
                if was_poll && reply.id < self.command_id {
                    return;
                }
                let has_track = playback.as_ref().is_some_and(|p| p.track.is_some());
                self.poller.track_ends_at(playback.as_ref().and_then(|p| p.ends_at(now_ms)));
                self.current = playback;
                self.received_ms = now_ms;
                self.status = if has_track { Status::Playing } else { Status::Idle };
            }
            Outcome::Done => self.poller.soon(),
            Outcome::Failed(p) => self.status = Status::Problem(p),
            Outcome::RateLimited { retry_after_ms } => {
                self.status = Status::Problem(Problem::RateLimited);
                self.poller.hold(now_ms, retry_after_ms);
            }
            Outcome::SignInExpired => {
                self.status = Status::SignInExpired;
                self.stopped = true;
            }
        }
    }

    /// Time going by: polls due, the volume throttle, the menu closing.
    pub fn tick(&mut self, now_ms: u64) {
        let screen_on = self.light(now_ms) == Light::On;
        if self.signed_in && !self.stopped && self.poller.due(now_ms, screen_on) {
            self.send(Request::Poll, now_ms);
        }
    }

    fn send(&mut self, request: Request, now_ms: u64) {
        let id = self.next_id;
        self.next_id += 1;
        if request == Request::Poll {
            self.poll_id = Some(id);
            self.poller.started(now_ms);
        } else {
            self.command_id = id;
        }
        self.out.push(Sent { id, request });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{Device, Track};

    pub(super) fn track_playback(is_playing: bool, progress_ms: u64) -> Playback {
        let track = Track {
            id: "t".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: Some("https://i.scdn.co/image/abc".into()),
            duration_ms: 200_000,
        };
        let device = Device { supports_volume: true, volume_percent: Some(40) };
        Playback { track: Some(track), device, is_playing, progress_ms }
    }

    /// Ticks at `now_ms` and answers the poll it sends with `outcome`.
    pub(super) fn poll_answer(a: &mut App, now_ms: u64, outcome: Outcome) {
        a.tick(now_ms);
        let sent = a.out.pop().expect("a poll went out");
        assert_eq!(sent.request, Request::Poll);
        a.reply(Reply { id: sent.id, outcome }, now_ms);
    }

    /// An app showing a playing track, answered at time 0.
    pub(super) fn playing() -> App {
        let mut a = App::new(true, Some(60_000), 0);
        poll_answer(&mut a, 0, Outcome::Player(Some(track_playback(true, 10_000))));
        a
    }

    /// Every request sent by ticks from `from_ms` to `to_ms`, a second apart.
    fn sent_between(a: &mut App, from_ms: u64, to_ms: u64) -> Vec<Request> {
        (from_ms..to_ms).step_by(1_000).for_each(|ms| a.tick(ms));
        a.out.drain(..).map(|s| s.request).collect()
    }

    #[test]
    fn not_signed_in_shows_setup_and_sends_nothing() {
        let mut a = App::new(false, Some(60_000), 0);
        assert_eq!(a.screen(), Screen::Setup);
        assert!(sent_between(&mut a, 0, 60_000).is_empty());
    }

    #[test]
    fn signed_in_starts_with_a_poll() {
        let mut a = App::new(true, Some(60_000), 0);
        a.tick(0);
        assert_eq!(a.out, [Sent { id: 1, request: Request::Poll }]);
        assert_eq!(a.screen(), Screen::Starting);
    }

    #[test]
    fn a_track_shows_playing_on_play_pause() {
        let a = playing();
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
        assert_eq!(a.playback().unwrap().track.as_ref().unwrap().artists, "Khruangbin");
    }

    #[test]
    fn nothing_playing_shows_idle() {
        let mut a = playing();
        poll_answer(&mut a, 5_000, Outcome::Player(None));
        assert_eq!(a.screen(), Screen::Idle);
        let mut a = playing();
        let no_track = Playback { track: None, ..track_playback(false, 0) };
        poll_answer(&mut a, 5_000, Outcome::Player(Some(no_track)));
        assert_eq!(a.screen(), Screen::Idle);
    }

    #[test]
    fn each_problem_shows_its_message() {
        for p in [Problem::Offline, Problem::Premium, Problem::Server] {
            let mut a = playing();
            poll_answer(&mut a, 5_000, Outcome::Failed(p));
            assert_eq!(a.screen(), Screen::Problem(p));
        }
        let mut a = playing();
        poll_answer(&mut a, 5_000, Outcome::RateLimited { retry_after_ms: 20_000 });
        assert_eq!(a.screen(), Screen::Problem(Problem::RateLimited));
        assert!(sent_between(&mut a, 5_000, 25_000).is_empty());
        assert_eq!(sent_between(&mut a, 25_000, 26_000), [Request::Poll]);
    }

    #[test]
    fn a_good_reply_clears_a_problem() {
        let mut a = playing();
        poll_answer(&mut a, 5_000, Outcome::Failed(Problem::Offline));
        poll_answer(&mut a, 10_000, Outcome::Player(Some(track_playback(true, 20_000))));
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
    }

    #[test]
    fn sign_in_expired_stops_polling() {
        let mut a = playing();
        poll_answer(&mut a, 5_000, Outcome::SignInExpired);
        assert_eq!(a.screen(), Screen::SignInExpired);
        assert!(sent_between(&mut a, 5_000, 605_000).is_empty());
    }

    #[test]
    fn stale_poll_does_not_undo_a_click() {
        let mut a = playing();
        a.tick(5_000);
        let poll = a.out.pop().unwrap();
        // The user pauses while that poll is out.
        a.current.as_mut().unwrap().is_playing = false;
        a.send(Request::Pause, 5_100);
        let pause = a.out.pop().unwrap();
        a.reply(Reply { id: poll.id, outcome: Outcome::Player(Some(track_playback(true, 15_000))) }, 5_200);
        assert!(!a.playback().unwrap().is_playing, "the poll left before the pause");
        a.reply(Reply { id: pause.id, outcome: Outcome::Done }, 5_300);
        poll_answer(&mut a, 5_300, Outcome::Player(Some(track_playback(true, 15_300))));
        assert!(a.playback().unwrap().is_playing, "the poll after the pause decides");
    }

    #[test]
    fn progress_counts_between_polls() {
        let a = playing();
        assert_eq!(a.progress(4_000), Some((14_000, 200_000)));
    }

    #[test]
    fn the_track_end_is_polled() {
        let mut a = App::new(true, Some(60_000), 0);
        poll_answer(&mut a, 0, Outcome::Player(Some(track_playback(true, 197_000))));
        assert!(sent_between(&mut a, 1_000, 4_000).is_empty());
        assert_eq!(sent_between(&mut a, 4_000, 4_001), [Request::Poll]);
    }

    #[test]
    fn no_art_while_the_screen_is_off() {
        let mut a = playing();
        assert_eq!(a.art_wanted(59_999), Some("https://i.scdn.co/image/abc"));
        assert_eq!(a.light(60_000), Light::Off);
        assert_eq!(a.art_wanted(60_000), None);
        a.tick(60_000);
    }
}

//! What the app is: its screens, what Spotify's replies do to them, and (in
//! `handle`) what the ring and click do. No display, ring, clock or network
//! of its own: time, input and replies come in as arguments, and requests
//! go out in `out`, so tests drive it through whole sessions.

use crate::net::{Outcome, Problem, Reply, Request, Sent};
use crate::player::Playback;
use crate::poll::Poller;
use crate::settings::Controls;
use crate::volume::Throttle;
use nest_ui::canvas::Image;
use nest_ui::input::{Event, ListGear};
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
    /// Switches between the full and the simple playing screen.
    Controls,
    Back,
}

impl MenuItem {
    /// The row's text; the Controls row says which layout is on.
    pub fn label(self, controls: Controls) -> &'static str {
        match self {
            MenuItem::SignInAgain => "Sign in again",
            MenuItem::Controls if controls == Controls::Simple => "Controls: Simple",
            MenuItem::Controls => "Controls: Full",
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
    /// Playing, with the simple controls.
    Simple,
    /// Nothing playing, or no active device: the logo.
    Idle,
    Problem(Problem),
    SignInExpired,
    Menu {
        at: usize,
    },
}

/// The menu goes back by itself after this long untouched.
pub const MENU_CLOSE_MS: u64 = 15_000;
/// The volume when the device does not say.
pub const VOLUME_UNKNOWN: u8 = 50;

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
    Volume,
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
    /// Which playing screen is shown, and a change not yet saved.
    controls: Controls,
    save_controls: Option<Controls>,
    /// What the simple controls last did, to show over the art, and when.
    overlay_from: Option<(OverlayKind, u64)>,
    /// The playback shown, and when its reply came.
    current: Option<Playback>,
    received_ms: u64,
    poller: Poller,
    throttle: Throttle,
    gear: ListGear,
    /// The click went down on a dark screen: it only wakes it.
    waking: bool,
    /// The id the next request takes.
    next_id: u64,
    /// The poll in flight.
    poll_id: Option<u64>,
    /// The latest command's id: polls sent before it are not shown.
    command_id: u64,
    /// The latest volume command's id.
    volume_id: u64,
    /// The track whose end the poller was last told of: told once a track,
    /// so a device stuck just short of the end is not polled every second.
    track_end_for: Option<String>,
    /// The art held, with its URL.
    art: Option<(String, Image)>,
    /// The art request in flight: its id and URL.
    art_asked: Option<(u64, String)>,
    /// The last URL whose art could not be had: not asked for again.
    art_failed: Option<String>,
    /// After SignInExpired, nothing is sent.
    stopped: bool,
    /// The last input of any kind.
    touched_ms: u64,
}

impl App {
    pub const MENU: [MenuItem; 3] = [MenuItem::SignInAgain, MenuItem::Controls, MenuItem::Back];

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
            controls: Controls::Full,
            save_controls: None,
            overlay_from: None,
            current: None,
            received_ms: now_ms,
            poller: Poller::default(),
            throttle: Throttle::default(),
            gear: ListGear::default(),
            waking: false,
            next_id: 1,
            poll_id: None,
            command_id: 0,
            volume_id: 0,
            track_end_for: None,
            art: None,
            art_asked: None,
            art_failed: None,
            stopped: false,
            touched_ms: now_ms,
        }
    }

    /// The app showing `controls` (the saved choice) to begin with.
    pub fn with_controls(mut self, controls: Controls) -> App {
        self.controls = controls;
        self
    }

    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// The menu's rows as drawn.
    pub fn menu_rows(&self) -> Vec<String> {
        Self::MENU.iter().map(|m| m.label(self.controls).to_string()).collect()
    }

    /// The choice to save, once after each change.
    pub fn take_controls_to_save(&mut self) -> Option<Controls> {
        self.save_controls.take()
    }

    /// True while a setup screen is what the app is on: no sign-in yet, "Sign in
    /// again" chosen, or Spotify refused the saved one. Also with the screen dark.
    pub fn setup_wanted(&self) -> bool {
        self.mode == Mode::Setup || self.status == Status::SignInExpired
    }

    /// A sign-in finished and was saved: the app leaves setup, forgets an expired
    /// sign-in, wakes the screen, and asks Spotify what is playing at once.
    pub fn signed_in_now(&mut self, now_ms: u64) {
        self.signed_in = true;
        self.mode = Mode::Controls;
        self.status = Status::Starting;
        self.stopped = false;
        self.menu = None;
        self.current = None;
        self.poll_id = None;
        self.poller = Poller::default();
        self.touched_ms = now_ms;
    }

    pub fn screen(&self) -> Screen {
        if let Some(at) = self.menu {
            return Screen::Menu { at };
        }
        match (self.mode, self.status) {
            (Mode::Setup, _) => Screen::Setup,
            (_, Status::Starting) => Screen::Starting,
            (_, Status::Playing) if self.controls == Controls::Simple => Screen::Simple,
            (Mode::Volume, Status::Playing) => Screen::Volume,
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

    /// The art of the track on screen, once it has come.
    pub fn art(&self) -> Option<&Image> {
        let (url, image) = self.art.as_ref()?;
        (Some(url.as_str()) == self.track_art_url()).then_some(image)
    }

    fn track_art_url(&self) -> Option<&str> {
        self.current.as_ref()?.track.as_ref()?.art_url.as_deref()
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        let awake = self.light(now_ms) == Light::On;
        self.touched_ms = now_ms;
        if !awake {
            self.poller.soon();
        }
        match ev {
            Event::Turn(n) if awake => self.turn(n, now_ms),
            Event::Turn(_) => {}
            Event::Down => {
                self.waking = !awake;
                self.gear.clear();
            }
            Event::Click if !self.waking => self.click(now_ms),
            Event::Click => {}
            Event::Hold => self.held_ms = Some(now_ms),
            Event::Up => {
                if self.held_ms.take().is_some() {
                    self.hold_released();
                }
            }
            Event::LongHold => self.quit = true,
        }
    }

    /// The controls the ring steps through, in order.
    fn ring_controls(&self) -> Vec<Control> {
        let volume = self.current.as_ref().is_some_and(|p| p.device.supports_volume);
        [Control::Volume, Control::Previous, Control::PlayPause, Control::Next]
            .into_iter()
            .filter(|&c| volume || c != Control::Volume)
            .collect()
    }

    /// Steps `at` by `steps` within `0..n`, with a Tick for a move and an End
    /// against an end.
    fn step(&mut self, at: usize, steps: i32, n: usize) -> usize {
        let to = (at as i64 + steps as i64).clamp(0, n as i64 - 1) as usize;
        if to != at {
            self.sounds.push(Sound::Tick);
        }
        if to as i64 != at as i64 + steps as i64 {
            self.sounds.push(Sound::End);
        }
        to
    }

    fn turn(&mut self, detents: i32, now_ms: u64) {
        match self.screen() {
            Screen::Playing { focus } => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    let controls = self.ring_controls();
                    let at = controls.iter().position(|&c| c == focus).unwrap_or(0);
                    let to = self.step(at, steps, controls.len());
                    self.focus = controls[to];
                }
            }
            Screen::Menu { at } => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    self.menu = Some(self.step(at, steps, Self::MENU.len()));
                }
            }
            Screen::Volume => self.set_volume(detents, now_ms),
            Screen::Simple => self.simple_turn(detents, now_ms),
            _ => {}
        }
    }

    /// Moves the volume by `detents` percent (stopping at 0 and 100) and
    /// sends it, a few times a second at most.
    fn set_volume(&mut self, detents: i32, now_ms: u64) {
        let Some(p) = self.current.as_mut() else { return };
        let was = p.device.volume_percent.unwrap_or(VOLUME_UNKNOWN);
        let want = was as i32 + detents;
        let to = want.clamp(0, 100) as u8;
        p.device.volume_percent = Some(to);
        if to != was {
            self.sounds.push(Sound::Tick);
        }
        if to as i32 != want {
            self.sounds.push(Sound::End);
        }
        if self.poller.held(now_ms) {
            self.throttle.put(to);
        } else if let Some(v) = self.throttle.set(to, now_ms) {
            self.command(Request::Volume(v), now_ms);
        }
    }

    fn click(&mut self, now_ms: u64) {
        match self.screen() {
            Screen::Playing { focus } if focus != Control::Volume && self.poller.held(now_ms) => {
                self.sounds.push(Sound::End);
            }
            Screen::Playing { focus } => match focus {
                Control::PlayPause => self.toggle_play(now_ms),
                Control::Previous => self.command(Request::Previous, now_ms),
                Control::Next => self.command(Request::Next, now_ms),
                Control::Volume => self.mode = Mode::Volume,
            },
            Screen::Simple => self.simple_click(now_ms),
            Screen::Volume => {
                self.mode = Mode::Controls;
                self.focus = Control::Volume;
                // Volume's Done did not poll while the ring turned: once now.
                self.poller.soon();
            }
            Screen::Menu { at } => match Self::MENU[at] {
                MenuItem::SignInAgain => {
                    self.menu = None;
                    self.mode = Mode::Setup;
                }
                MenuItem::Controls => {
                    self.controls = match self.controls {
                        Controls::Full => Controls::Simple,
                        Controls::Simple => Controls::Full,
                    };
                    self.save_controls = Some(self.controls);
                    // Volume mode belongs to the full layout.
                    if self.mode == Mode::Volume {
                        self.mode = Mode::Controls;
                        self.focus = Control::PlayPause;
                        self.throttle.clear();
                    }
                }
                MenuItem::Back => self.menu = None,
            },
            _ => {}
        }
    }

    /// Pauses what is playing or plays what is paused, shown at once.
    fn toggle_play(&mut self, now_ms: u64) {
        let received_ms = self.received_ms;
        let Some(p) = self.current.as_mut() else { return };
        p.progress_ms = p.progress_at(received_ms, now_ms);
        p.is_playing = !p.is_playing;
        self.received_ms = now_ms;
        self.poller.track_ends_at(p.ends_at(now_ms));
        let request = if p.is_playing { Request::Play } else { Request::Pause };
        self.command(request, now_ms);
    }

    fn hold_released(&mut self) {
        if self.menu.is_some() {
            self.menu = None;
        } else if self.signed_in || self.mode != Mode::Setup {
            self.gear.clear();
            self.menu = Some(0);
        }
    }

    /// Sends a command, unless Spotify has asked the app to wait.
    fn command(&mut self, request: Request, now_ms: u64) {
        if !self.poller.held(now_ms) {
            self.send(request, now_ms);
        }
    }

    pub fn reply(&mut self, reply: Reply, now_ms: u64) {
        // An art request answered with an error: no art for that URL, and
        // not a problem for the whole screen. A 429 still holds everything,
        // and a refused sign-in is the account's, so that goes on below.
        if self.art_asked.as_ref().is_some_and(|(id, _)| *id == reply.id) && !matches!(reply.outcome, Outcome::Art(_)) {
            let (_, url) = self.art_asked.take().expect("checked above");
            match reply.outcome {
                Outcome::RateLimited { retry_after_ms } => return self.poller.hold(now_ms, retry_after_ms),
                Outcome::SignInExpired => {}
                _ => return self.art_failed = Some(url),
            }
        }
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
                let mut playback = playback;
                let has_track = playback.as_ref().is_some_and(|p| p.track.is_some());
                let track_id = playback.as_ref().and_then(|p| p.track.as_ref()).map(|t| t.id.clone());
                if track_id != self.track_end_for {
                    self.poller.track_ends_at(playback.as_ref().and_then(|p| p.ends_at(now_ms)));
                    self.track_end_for = track_id;
                }
                // While the ring sets the volume, the user's level stands:
                // Spotify's answer lags behind it.
                let local = self.current.as_ref().and_then(|p| p.device.volume_percent);
                if self.adjusting_volume(now_ms) || self.throttle.is_waiting() {
                    if let Some(p) = playback.as_mut() {
                        p.device.volume_percent = local.or(p.device.volume_percent);
                    }
                }
                let volume = has_track && playback.as_ref().is_some_and(|p| p.device.supports_volume);
                if !volume && (self.mode == Mode::Volume || self.focus == Control::Volume) {
                    if self.mode == Mode::Volume {
                        self.mode = Mode::Controls;
                    }
                    self.focus = Control::PlayPause;
                    self.throttle.clear();
                }
                self.current = playback;
                self.received_ms = now_ms;
                self.status = if has_track { Status::Playing } else { Status::Idle };
            }
            Outcome::Done if reply.id == self.volume_id && self.adjusting_volume(now_ms) => {}
            Outcome::Done => self.poller.soon(),
            Outcome::Failed(p) => self.status = Status::Problem(p),
            Outcome::RateLimited { retry_after_ms } => {
                self.status = Status::Problem(Problem::RateLimited);
                self.poller.hold(now_ms, retry_after_ms);
            }
            Outcome::Art(image) => {
                let Some((_, url)) = self.art_asked.take_if(|(id, _)| *id == reply.id) else { return };
                if Some(url.as_str()) != self.track_art_url() {
                    return;
                }
                match image {
                    Some(image) => self.art = Some((url, image)),
                    None => self.art_failed = Some(url),
                }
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
        if self.menu.is_some() && now_ms.saturating_sub(self.touched_ms) >= MENU_CLOSE_MS {
            self.menu = None;
        }
        if !self.poller.held(now_ms) {
            if let Some(v) = self.throttle.tick(now_ms) {
                self.command(Request::Volume(v), now_ms);
            }
        }
        if self.signed_in && !self.stopped && self.poller.due(now_ms, screen_on) {
            self.send(Request::Poll, now_ms);
        }
        if let Some(url) = self.art_wanted(now_ms) {
            let held = self.art.as_ref().is_some_and(|(u, _)| u == url);
            let failed = self.art_failed.as_deref() == Some(url);
            if !held && !failed && self.art_asked.is_none() && !self.stopped && !self.poller.held(now_ms) {
                let url = url.to_owned();
                self.send(Request::Art(url), now_ms);
            }
        }
    }

    fn send(&mut self, request: Request, now_ms: u64) {
        let id = self.next_id;
        self.next_id += 1;
        match &request {
            Request::Poll => {
                self.poll_id = Some(id);
                self.poller.started(now_ms);
            }
            Request::Art(url) => self.art_asked = Some((id, url.clone())),
            Request::Volume(_) => {
                self.command_id = id;
                self.volume_id = id;
            }
            _ => self.command_id = id,
        }
        self.out.push(Sent { id, request });
    }
}

mod simple;
pub use simple::{Overlay, OverlayKind, OVERLAY_FADE_MS, OVERLAY_HOLD_MS};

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
        drop_art(a);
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

    /// Sets art requests aside (they have their own tests, in art_tests);
    /// one left unanswered asks for nothing more.
    pub(super) fn drop_art(a: &mut App) {
        a.out.retain(|s| !matches!(s.request, Request::Art(_)));
    }

    /// Every request but art sent by ticks from `from_ms` to `to_ms`, a
    /// second apart.
    fn sent_between(a: &mut App, from_ms: u64, to_ms: u64) -> Vec<Request> {
        (from_ms..to_ms).step_by(1_000).for_each(|ms| a.tick(ms));
        drop_art(a);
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
        drop_art(&mut a);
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

#[cfg(test)]
mod input_tests {
    use super::tests::{playing, poll_answer, track_playback};
    use super::*;
    use nest_ui::input::{HOLD_MS, LONG_HOLD_MS};

    fn turn(a: &mut App, detents: i32, now_ms: u64) {
        a.handle(Event::Turn(detents), now_ms);
    }

    fn click(a: &mut App, now_ms: u64) {
        for ev in [Event::Down, Event::Up, Event::Click] {
            a.handle(ev, now_ms);
        }
    }

    /// A hold let go before the long hold.
    fn hold(a: &mut App, now_ms: u64) {
        a.handle(Event::Down, now_ms);
        a.handle(Event::Hold, now_ms + HOLD_MS);
        a.handle(Event::Up, now_ms + HOLD_MS + 300);
    }

    fn long_hold(a: &mut App, now_ms: u64) {
        a.handle(Event::Down, now_ms);
        a.handle(Event::Hold, now_ms + HOLD_MS);
        a.handle(Event::LongHold, now_ms + LONG_HOLD_MS);
    }

    fn sent(a: &mut App) -> Vec<Request> {
        super::tests::drop_art(a);
        a.out.drain(..).map(|s| s.request).collect()
    }

    fn focus(a: &App) -> Control {
        match a.screen() {
            Screen::Playing { focus } => focus,
            other => panic!("not playing: {other:?}"),
        }
    }

    #[test]
    fn ring_steps_the_controls_in_order() {
        let mut a = playing();
        turn(&mut a, 2, 1_000);
        assert_eq!(focus(&a), Control::Next);
        a.sounds.clear();
        turn(&mut a, 2, 1_100);
        assert_eq!(focus(&a), Control::Next);
        assert!(a.sounds.contains(&Sound::End));
        turn(&mut a, -6, 1_200);
        assert_eq!(focus(&a), Control::Volume);
        a.sounds.clear();
        turn(&mut a, -2, 1_300);
        assert_eq!(focus(&a), Control::Volume);
        assert!(a.sounds.contains(&Sound::End));
    }

    #[test]
    fn greyed_volume_is_skipped() {
        let mut a = App::new(true, Some(60_000), 0);
        let mut p = track_playback(true, 0);
        p.device.supports_volume = false;
        poll_answer(&mut a, 0, Outcome::Player(Some(p)));
        turn(&mut a, -4, 1_000);
        assert_eq!(focus(&a), Control::Previous);
        assert!(a.sounds.contains(&Sound::End));
    }

    #[test]
    fn click_play_pause_shows_at_once_and_sends() {
        let mut a = playing();
        click(&mut a, 1_000);
        assert!(!a.playback().unwrap().is_playing);
        assert_eq!(sent(&mut a), [Request::Pause]);
        click(&mut a, 2_000);
        assert!(a.playback().unwrap().is_playing);
        assert_eq!(sent(&mut a), [Request::Play]);
    }

    #[test]
    fn pausing_stops_the_progress_where_it_is() {
        let mut a = playing();
        click(&mut a, 4_000);
        assert_eq!(a.progress(9_000), Some((14_000, 200_000)));
    }

    #[test]
    fn click_next_and_previous_send() {
        let mut a = playing();
        turn(&mut a, 2, 1_000);
        click(&mut a, 1_000);
        turn(&mut a, -4, 1_000);
        click(&mut a, 1_000);
        assert_eq!(sent(&mut a), [Request::Next, Request::Previous]);
    }

    #[test]
    fn volume_mode_turns_and_throttles() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        assert_eq!(a.screen(), Screen::Volume);
        turn(&mut a, 3, 0);
        turn(&mut a, 2, 100);
        assert_eq!(sent(&mut a), [Request::Volume(43)]);
        assert_eq!(a.playback().unwrap().device.volume_percent, Some(45), "shown at once");
        a.tick(249);
        assert!(sent(&mut a).is_empty());
        a.tick(250);
        assert_eq!(sent(&mut a), [Request::Volume(45)]);
        click(&mut a, 300);
        assert_eq!(a.screen(), Screen::Playing { focus: Control::Volume });
    }

    #[test]
    fn volume_stops_at_its_ends() {
        let mut a = App::new(true, Some(60_000), 0);
        let mut p = track_playback(true, 0);
        p.device.volume_percent = Some(99);
        poll_answer(&mut a, 0, Outcome::Player(Some(p)));
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        a.sounds.clear();
        turn(&mut a, 3, 0);
        assert_eq!(a.playback().unwrap().device.volume_percent, Some(100));
        assert!(a.sounds.contains(&Sound::End));
    }

    #[test]
    fn volume_mode_ends_when_the_device_loses_volume() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        turn(&mut a, 1, 4_900);
        turn(&mut a, 1, 4_950);
        assert_eq!(sent(&mut a), [Request::Volume(41)]);
        let mut p = track_playback(true, 5_000);
        p.device.supports_volume = false;
        poll_answer(&mut a, 5_000, Outcome::Player(Some(p)));
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
        a.tick(6_000);
        assert!(!sent(&mut a).contains(&Request::Volume(42)), "the waiting value is dropped");

        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        poll_answer(&mut a, 5_000, Outcome::Player(None));
        assert_eq!(a.screen(), Screen::Idle);
        poll_answer(&mut a, 10_000, Outcome::Player(Some(track_playback(true, 0))));
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause }, "not back in volume mode");
    }

    #[test]
    fn hold_released_opens_the_menu_and_long_hold_quits() {
        let mut screens: Vec<App> = Vec::new();
        screens.push(playing());
        let mut volume = playing();
        turn(&mut volume, -4, 0);
        click(&mut volume, 0);
        screens.push(volume);
        for outcome in [Outcome::Player(None), Outcome::Failed(Problem::Offline), Outcome::SignInExpired] {
            let mut a = playing();
            poll_answer(&mut a, 5_000, outcome);
            screens.push(a);
        }
        screens.push(App::new(true, Some(60_000), 0));
        for mut a in screens {
            let before = a.screen();
            hold(&mut a, 10_000);
            assert_eq!(a.screen(), Screen::Menu { at: 0 }, "from {before:?}");
            hold(&mut a, 11_500);
            assert_eq!(a.screen(), before, "the menu goes back");
            long_hold(&mut a, 13_000);
            assert!(a.quit, "long hold from {before:?}");
        }
        let mut setup = App::new(false, Some(60_000), 0);
        hold(&mut setup, 1_000);
        assert_eq!(setup.screen(), Screen::Setup, "nothing to go back to");
        long_hold(&mut setup, 3_000);
        assert!(setup.quit);
    }

    #[test]
    fn menu_sign_in_again_goes_to_setup() {
        let mut a = playing();
        hold(&mut a, 1_000);
        click(&mut a, 2_000);
        assert_eq!(a.screen(), Screen::Setup);

        let mut a = playing();
        hold(&mut a, 1_000);
        turn(&mut a, 4, 2_000);
        assert_eq!(a.screen(), Screen::Menu { at: 2 }, "Back is the third row");
        click(&mut a, 2_100);
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
    }

    #[test]
    fn menu_controls_row_toggles_and_asks_to_save() {
        let mut a = playing();
        assert_eq!(a.controls(), Controls::Full);
        hold(&mut a, 1_000);
        turn(&mut a, 2, 2_000);
        assert_eq!(a.screen(), Screen::Menu { at: 1 });
        assert_eq!(a.menu_rows()[1], "Controls: Full");
        click(&mut a, 2_100);
        assert_eq!(a.screen(), Screen::Menu { at: 1 }, "the menu stays open");
        assert_eq!(a.controls(), Controls::Simple);
        assert_eq!(a.menu_rows()[1], "Controls: Simple");
        assert_eq!(a.take_controls_to_save(), Some(Controls::Simple));
        assert_eq!(a.take_controls_to_save(), None);
        click(&mut a, 2_200);
        assert_eq!(a.controls(), Controls::Full);
        assert_eq!(a.take_controls_to_save(), Some(Controls::Full));
    }

    #[test]
    fn menu_closes_after_15_s() {
        let mut a = playing();
        hold(&mut a, 1_000);
        a.tick(1_000 + HOLD_MS + 300 + 14_999);
        assert_eq!(a.screen(), Screen::Menu { at: 0 });
        a.tick(1_000 + HOLD_MS + 300 + 15_000);
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
    }

    #[test]
    fn screen_goes_off_after_the_launchers_delay() {
        let a = App::new(true, Some(60_000), 0);
        assert_eq!(a.light(59_999), Light::On);
        assert_eq!(a.light(60_000), Light::Off);
        let a = App::new(true, None, 0);
        assert_eq!(a.light(10_000_000), Light::On);
    }

    #[test]
    fn first_press_after_off_only_wakes() {
        let mut a = playing();
        poll_answer(&mut a, 60_000, Outcome::Player(Some(track_playback(true, 70_000))));
        click(&mut a, 70_000);
        assert_eq!(a.light(70_000), Light::On);
        assert!(a.playback().unwrap().is_playing, "the click did nothing");
        a.tick(70_000);
        assert_eq!(sent(&mut a), [Request::Poll], "waking polls at once");

        let mut a = playing();
        turn(&mut a, 2, 61_000);
        assert_eq!(focus(&a), Control::PlayPause, "a turn while off only wakes");
    }

    #[test]
    fn waking_press_still_holds() {
        let mut a = playing();
        long_hold(&mut a, 61_000);
        assert!(a.quit);
    }

    /// Answers the newest request out with `outcome`.
    fn answer_last(a: &mut App, now_ms: u64, outcome: Outcome) {
        let sent = a.out.pop().expect("a request went out");
        a.reply(Reply { id: sent.id, outcome }, now_ms);
    }

    #[test]
    fn a_click_while_held_changes_nothing() {
        let mut a = playing();
        a.tick(5_000);
        let at = a.out.iter().position(|s| s.request == Request::Poll).unwrap();
        let poll_before = a.out.remove(at);
        a.out.clear();
        turn(&mut a, 2, 5_000);
        click(&mut a, 5_000);
        answer_last(&mut a, 5_100, Outcome::RateLimited { retry_after_ms: 20_000 });
        // A poll that left after the command: send it by hand, as a
        // network thread running requests side by side might answer it.
        a.reply(Reply { id: poll_before.id, outcome: Outcome::Player(Some(track_playback(true, 15_000))) }, 5_200);
        a.send(Request::Poll, 5_200);
        answer_last(&mut a, 5_300, Outcome::Player(Some(track_playback(true, 15_300))));
        assert!(matches!(a.screen(), Screen::Playing { .. }), "the controls are back");
        turn(&mut a, -2, 6_000);
        click(&mut a, 6_000);
        assert!(a.playback().unwrap().is_playing, "nothing changes on screen");
        a.tick(6_000);
        assert!(sent(&mut a).is_empty(), "and nothing is sent");
    }

    #[test]
    fn volume_waits_out_a_hold() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        turn(&mut a, 1, 0);
        turn(&mut a, 2, 100);
        answer_last(&mut a, 120, Outcome::RateLimited { retry_after_ms: 20_000 });
        a.tick(1_000);
        a.tick(19_000);
        assert!(sent(&mut a).is_empty(), "nothing while held");
        a.tick(20_120);
        assert!(sent(&mut a).contains(&Request::Volume(43)), "the last value goes once the hold ends");
    }

    #[test]
    fn a_poll_during_a_turn_keeps_the_users_volume() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        turn(&mut a, 3, 0);
        assert_eq!(sent(&mut a), [Request::Volume(43)]);
        // Spotify's poll lags behind the turn.
        a.send(Request::Poll, 100);
        turn(&mut a, 2, 100);
        let mut lagging = track_playback(true, 10_100);
        lagging.device.volume_percent = Some(43);
        answer_last(&mut a, 120, Outcome::Player(Some(lagging)));
        turn(&mut a, 1, 130);
        assert_eq!(a.playback().unwrap().device.volume_percent, Some(46));
        a.tick(250);
        assert_eq!(sent(&mut a), [Request::Volume(46)]);
    }

    #[test]
    fn volume_done_does_not_poll_while_turning() {
        let mut a = playing();
        turn(&mut a, -4, 0);
        click(&mut a, 0);
        turn(&mut a, 3, 0);
        answer_last(&mut a, 50, Outcome::Done);
        a.tick(60);
        assert!(sent(&mut a).is_empty(), "no poll on every volume step");
        click(&mut a, 1_000);
        a.tick(1_000);
        assert_eq!(sent(&mut a), [Request::Poll], "one poll once volume mode is left");
    }

    #[test]
    fn a_stalled_track_end_does_not_poll_every_second() {
        let mut a = App::new(true, Some(600_000), 0);
        let mut polls = 0;
        for now in (0..30_000).step_by(100) {
            a.tick(now);
            if let Some(s) = a.out.pop() {
                polls += 1;
                a.reply(Reply { id: s.id, outcome: Outcome::Player(Some(track_playback(true, 199_900))) }, now);
            }
        }
        assert!(polls <= 8, "{polls} polls in 30 s");
    }

    /// What the app sends while time goes from `from_ms` to `to_ms`, ticking every 100 ms.
    fn requests_between(a: &mut App, from_ms: u64, to_ms: u64) -> Vec<Request> {
        let mut sent = Vec::new();
        for now in (from_ms..=to_ms).step_by(100) {
            a.tick(now);
            sent.extend(a.out.drain(..).map(|s| s.request).filter(|r| !matches!(r, Request::Art(_))));
        }
        sent
    }

    #[test]
    fn setup_is_wanted_on_setup_and_after_sign_in_expired() {
        assert!(App::new(false, Some(60_000), 0).setup_wanted());
        let mut a = playing();
        assert!(!a.setup_wanted());
        poll_answer(&mut a, 5_000, Outcome::SignInExpired);
        assert!(a.setup_wanted());
        let mut b = playing();
        hold(&mut b, 1_000);
        assert_eq!(b.screen(), Screen::Menu { at: 0 });
        assert!(!b.setup_wanted(), "a menu over the controls");
        click(&mut b, 2_000);
        assert_eq!(b.screen(), Screen::Setup, "Sign in again");
        assert!(b.setup_wanted());
        let mut idle = playing();
        poll_answer(&mut idle, 5_000, Outcome::Player(None));
        assert!(!idle.setup_wanted());
        let mut problem = playing();
        poll_answer(&mut problem, 5_000, Outcome::Failed(Problem::Offline));
        assert!(!problem.setup_wanted());
        let dark = App::new(false, Some(1_000), 0);
        assert_eq!(dark.light(5_000), Light::Off);
        assert!(dark.setup_wanted(), "still wanted with the screen dark");
    }

    #[test]
    fn signing_in_leaves_setup() {
        let mut a = App::new(false, Some(60_000), 0);
        a.tick(0);
        assert!(a.out.is_empty());
        a.signed_in_now(1_000);
        a.tick(1_000);
        assert_eq!(a.screen(), Screen::Starting);
        assert_eq!(a.out, [Sent { id: 1, request: Request::Poll }]);
        assert!(!a.setup_wanted());
    }

    #[test]
    fn signing_in_again_clears_an_expired_sign_in() {
        let mut a = playing();
        poll_answer(&mut a, 5_000, Outcome::SignInExpired);
        assert!(requests_between(&mut a, 5_000, 20_000).is_empty());
        a.signed_in_now(20_000);
        assert_eq!(a.screen(), Screen::Starting);
        // A poll goes out at once (poll_answer finds it), and its answer is shown.
        poll_answer(&mut a, 20_000, Outcome::Player(Some(track_playback(true, 20_000))));
        assert_eq!(a.screen(), Screen::Playing { focus: Control::PlayPause });
    }

    #[test]
    fn signing_in_wakes_a_dark_screen() {
        let mut a = App::new(false, Some(1_000), 0);
        assert_eq!(a.light(5_000), Light::Off);
        a.signed_in_now(5_000);
        assert_eq!(a.light(5_000), Light::On);
    }
}

#[cfg(test)]
mod art_tests {
    use super::tests::{playing, poll_answer, track_playback};
    use super::*;
    use crate::net::Problem;

    fn image() -> Image {
        Image::from_rgba(1, 1, vec![1, 2, 3, 255]).unwrap()
    }

    fn art_requests(a: &mut App) -> Vec<(u64, String)> {
        let (art, rest): (Vec<Sent>, Vec<Sent>) = a.out.drain(..).partition(|s| matches!(s.request, Request::Art(_)));
        a.out = rest;
        art.into_iter()
            .map(|s| match s.request {
                Request::Art(url) => (s.id, url),
                _ => unreachable!(),
            })
            .collect()
    }

    fn with_art(url: &str, progress_ms: u64) -> Outcome {
        let mut p = track_playback(true, progress_ms);
        let t = p.track.as_mut().unwrap();
        t.art_url = Some(url.into());
        t.id = url.into();
        Outcome::Player(Some(p))
    }

    #[test]
    fn art_is_asked_for_once_per_track() {
        let mut a = playing();
        a.tick(100);
        let asked = art_requests(&mut a);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].1, "https://i.scdn.co/image/abc");
        poll_answer(&mut a, 5_000, Outcome::Player(Some(track_playback(true, 15_000))));
        a.tick(5_100);
        assert!(art_requests(&mut a).is_empty(), "one in flight, and the same URL");
    }

    #[test]
    fn art_reply_is_shown() {
        let mut a = playing();
        a.tick(100);
        let (id, _) = art_requests(&mut a)[0].clone();
        assert!(a.art().is_none());
        a.reply(Reply { id, outcome: Outcome::Art(Some(image())) }, 200);
        assert_eq!(a.art(), Some(&image()));
        poll_answer(&mut a, 5_000, Outcome::Player(Some(track_playback(true, 15_000))));
        a.tick(5_100);
        assert!(art_requests(&mut a).is_empty(), "held art is not asked for again");
    }

    #[test]
    fn late_art_for_an_old_track_is_dropped() {
        let mut a = App::new(true, Some(60_000), 0);
        poll_answer(&mut a, 0, with_art("A", 0));
        a.tick(10);
        let (id_a, _) = art_requests(&mut a)[0].clone();
        poll_answer(&mut a, 5_000, with_art("B", 0));
        a.reply(Reply { id: id_a, outcome: Outcome::Art(Some(image())) }, 5_100);
        assert!(a.art().is_none(), "A's art is not B's");
        a.tick(5_200);
        assert_eq!(art_requests(&mut a)[0].1, "B");
    }

    #[test]
    fn failed_art_is_not_asked_again_for_the_same_url() {
        let mut a = playing();
        a.tick(100);
        let (id, _) = art_requests(&mut a)[0].clone();
        a.reply(Reply { id, outcome: Outcome::Art(None) }, 200);
        for t in (5_000..60_000).step_by(5_000) {
            poll_answer(&mut a, t, Outcome::Player(Some(track_playback(true, t))));
            a.tick(t + 10);
            assert!(art_requests(&mut a).is_empty());
        }
    }

    #[test]
    fn art_failure_reported_as_offline_does_not_block_or_show_a_problem() {
        let mut a = App::new(true, Some(600_000), 0);
        poll_answer(&mut a, 0, with_art("A", 0));
        a.tick(10);
        let (id, _) = art_requests(&mut a)[0].clone();
        a.reply(Reply { id, outcome: Outcome::Failed(Problem::Offline) }, 20);
        assert!(matches!(a.screen(), Screen::Playing { .. }), "art failing is not a problem screen");
        a.tick(30);
        assert!(art_requests(&mut a).is_empty(), "A failed: not asked again");
        poll_answer(&mut a, 5_000, with_art("B", 0));
        a.tick(5_010);
        assert_eq!(art_requests(&mut a)[0].1, "B", "the next track's art is still asked for");
    }

    #[test]
    fn a_429_on_art_still_holds_everything() {
        let mut a = App::new(true, Some(600_000), 0);
        poll_answer(&mut a, 0, with_art("A", 0));
        a.tick(10);
        let (id, _) = art_requests(&mut a)[0].clone();
        a.reply(Reply { id, outcome: Outcome::RateLimited { retry_after_ms: 20_000 } }, 20);
        a.tick(5_000);
        assert!(a.out.is_empty(), "nothing during the hold");
    }

    #[test]
    fn no_art_is_asked_for_while_the_screen_is_off() {
        let mut a = App::new(true, Some(60_000), 0);
        a.tick(70_000);
        let poll = a.out.pop().unwrap();
        a.reply(Reply { id: poll.id, outcome: with_art("A", 0) }, 70_000);
        a.tick(70_100);
        assert!(art_requests(&mut a).is_empty());
    }
}

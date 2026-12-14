//! Whole sessions: the app and its network thread against a made-up
//! household (`sonos::fake`) on 127.0.0.1, in real time.

use nest_ui::input::{Button, Event, Input};
use sonos::app::{App, Control, Screen};
use sonos::fake::Household;
use sonos::net::Problem;
use sonos::settings::Settings;
use sonos::worker::{Config, Worker};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Session {
    app: App,
    worker: Worker,
    button: Button,
    start: Instant,
    house: Arc<Household>,
}

impl Session {
    fn new(settings: Settings) -> Session {
        let house = Household::start(&["Living Room", "Kitchen", "Office"]).unwrap();
        house.room(2).radio = true;
        Session::with(house, settings)
    }

    fn with(house: Arc<Household>, mut settings: Settings) -> Session {
        let port = house.rooms[0].0.port();
        settings.hosts = vec![Ipv4Addr::LOCALHOST];
        Session {
            app: App::new(settings, None, 0),
            worker: Worker::spawn(Config { port, ssdp: false, sweep: false }),
            button: Button::default(),
            start: Instant::now(),
            house,
        }
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn round(&mut self, inputs: Vec<Input>) {
        let now = self.now();
        for r in self.worker.replies() {
            self.app.reply(r, now);
        }
        for i in inputs {
            let evs = match i {
                Input::Turn(n) => vec![Event::Turn(n)],
                Input::Down => self.button.down(now),
                Input::Up => self.button.up(now),
            };
            for ev in evs {
                self.app.handle(ev, now);
            }
        }
        if let Some(ev) = self.button.tick(now) {
            self.app.handle(ev, now);
        }
        self.app.tick(now);
        for s in self.app.out.drain(..) {
            self.worker.send(s);
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    /// Runs until `done`, for at most `secs`.
    fn until(&mut self, secs: u64, what: &str, done: impl Fn(&App, &Household) -> bool) {
        let end = Instant::now() + Duration::from_secs(secs);
        while !done(&self.app, &self.house) {
            assert!(Instant::now() < end, "timed out waiting for {what}; on {:?}", self.app.screen());
            self.round(Vec::new());
        }
    }

    fn click(&mut self) {
        self.round(vec![Input::Down]);
        self.round(vec![Input::Up]);
    }

    fn turn(&mut self, n: i32) {
        self.round(vec![Input::Turn(n)]);
    }

    fn hold(&mut self) {
        self.round(vec![Input::Down]);
        let end = Instant::now() + Duration::from_millis(900);
        while Instant::now() < end {
            self.round(Vec::new());
        }
        self.round(vec![Input::Up]);
    }
}

fn title(app: &App) -> String {
    app.playback().map(|p| p.title.clone()).unwrap_or_default()
}

#[test]
fn finds_the_rooms_picks_one_and_controls_it() {
    let mut s = Session::new(Settings::default());
    s.until(5, "the room list", |a, _| matches!(a.screen(), Screen::Rooms { .. }));
    assert_eq!(s.app.room_rows(), ["Kitchen", "Living Room", "Office"]);
    // Two steps a row: to Living Room.
    s.turn(2);
    assert_eq!(s.app.screen(), Screen::Rooms { at: 1 });
    s.click();
    let saved = s.app.take_settings_to_save().expect("the choice is saved");
    assert_eq!(saved.room.as_deref(), Some("RINCON_FAKE0001400"));
    assert_eq!(saved.hosts, [Ipv4Addr::LOCALHOST]);
    s.until(5, "playing", |a, _| matches!(a.screen(), Screen::Playing { .. }));
    assert_eq!(title(&s.app), "Time (You and I)");
    assert!(s.app.playback().unwrap().is_playing);
    s.until(5, "the art", |a, _| a.art().is_some());

    // Play/pause is focused first: a click pauses the speaker.
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::PlayPause });
    s.click();
    assert!(!s.app.playback().unwrap().is_playing, "shown at once");
    s.until(5, "the speaker to pause", |_, h| !h.room(0).playing);

    // Next.
    s.turn(2);
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Next });
    s.click();
    s.until(5, "the next track", |a, _| title(a) == "So We Won't Forget");

    // Volume: all the way left, click, then up five.
    s.turn(-8);
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Volume });
    s.click();
    assert_eq!(s.app.screen(), Screen::Volume);
    let was = s.house.room(0).volume;
    for _ in 0..5 {
        s.turn(1);
    }
    s.until(5, "the new volume", |_, h| h.room(0).volume == was + 5);
    s.click();
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Volume });
}

#[test]
fn a_saved_room_is_used_at_once_and_radio_cannot_skip() {
    let settings = Settings { room: Some("RINCON_FAKE0201400".into()), ..Settings::default() };
    let mut s = Session::new(settings);
    s.until(5, "playing", |a, _| matches!(a.screen(), Screen::Playing { .. }));
    assert_eq!(s.app.room().unwrap().name, "Office");
    let p = s.app.playback().unwrap();
    assert_eq!((p.title.as_str(), p.artist.as_str()), ("Feeling Good", "Nina Simone"));
    assert_eq!(s.app.ring_controls(), [Control::Volume, Control::PlayPause, Control::Rooms]);
}

#[test]
fn the_rooms_control_on_the_right_changes_room() {
    let settings = Settings { room: Some("RINCON_FAKE0001400".into()), ..Settings::default() };
    let mut s = Session::new(settings);
    s.until(5, "playing", |a, _| matches!(a.screen(), Screen::Playing { .. }));
    assert_eq!(
        s.app.ring_controls(),
        [Control::Volume, Control::Previous, Control::PlayPause, Control::Next, Control::Rooms]
    );
    // From play/pause, two controls right.
    s.turn(4);
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Rooms });
    s.click();
    assert_eq!(s.app.screen(), Screen::Rooms { at: 1 }, "the list opens on the room in use");
    // A hold goes back without choosing.
    s.hold();
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Rooms });
    s.click();
    s.turn(-2);
    s.click();
    s.until(5, "the kitchen", |a, _| a.room().is_some_and(|r| r.name == "Kitchen") && a.playback().is_some());
    assert!(!s.app.playback().unwrap().is_playing, "the kitchen was paused");
}

/// Presses, the given number, quickly one after another.
fn presses(s: &mut Session, n: usize) {
    for _ in 0..n {
        s.click();
    }
}

#[test]
fn remote_mode_is_sonos_buttons() {
    let settings = Settings { room: Some("RINCON_FAKE0001400".into()), remote: true, ..Settings::default() };
    let mut s = Session::new(settings);
    s.until(5, "remote mode", |a, _| a.screen() == Screen::Remote);
    assert_eq!(title(&s.app), "Time (You and I)");

    // The ring is the volume.
    let was = s.house.room(0).volume;
    for _ in 0..3 {
        s.turn(1);
    }
    s.until(5, "the volume", |_, h| h.room(0).volume == was + 3);

    // One press: pause, once the presses stop coming.
    presses(&mut s, 1);
    assert!(s.house.room(0).playing, "not before the gap has passed");
    s.until(5, "pause", |_, h| !h.room(0).playing);

    // Two: next.
    presses(&mut s, 2);
    s.until(5, "next", |a, _| title(a) == "So We Won't Forget");
    assert!(!s.house.room(0).playing, "a double press is not two pauses");

    // Three: previous.
    presses(&mut s, 3);
    s.until(5, "previous", |a, _| title(a) == "Time (You and I)");

    // A hold goes back to the full screen, and that is kept.
    s.hold();
    assert!(matches!(s.app.screen(), Screen::Playing { .. }));
    let saved = s.app.take_settings_to_save().unwrap();
    assert!(!saved.remote);
    s.hold();
    assert_eq!(s.app.screen(), Screen::Remote);
}

#[test]
fn remote_mode_cannot_skip_radio() {
    let settings = Settings { room: Some("RINCON_FAKE0201400".into()), remote: true, ..Settings::default() };
    let mut s = Session::new(settings);
    s.until(5, "remote mode", |a, _| a.screen() == Screen::Remote);
    s.app.sounds.clear();
    presses(&mut s, 2);
    s.until(2, "the refusal", |a, _| a.sounds.contains(&nest_ui::Sound::End));
    assert!(!s.house.room(2).log.iter().any(|a| a == "Next"), "nothing was sent");
}

#[test]
fn podcasts_seek_back_10_and_ahead_30() {
    let settings = Settings { room: Some("RINCON_FAKE0101400".into()), ..Settings::default() };
    let house = Household::start(&["Living Room", "Kitchen", "Office"]).unwrap();
    house.room(1).podcast = true;
    house.room(1).playing = true;
    let mut s = Session::with(house, settings);
    s.until(5, "the episode", |a, _| a.playback().is_some_and(|p| p.can_seek()));
    let p = s.app.playback().unwrap();
    assert_eq!((p.artist.as_str(), p.title.as_str()), ("Stuff You Should Know", "How the Voyager Golden Records Work"));
    assert!(s.app.ring_controls().contains(&Control::Next), "previous and next stay, as seeks");
    let at = |h: &Household| h.room(1).position().as_secs();

    // Next: 30 s ahead, within the episode.
    let was = at(&s.house);
    s.turn(2);
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Next });
    s.click();
    s.until(5, "30 s ahead", |_, h| (was + 29..=was + 33).contains(&at(h)));
    assert!(!s.house.room(1).log.iter().any(|a| a == "Next"), "not the next episode");

    // Previous: 10 s back.
    let was = at(&s.house);
    s.turn(-4);
    assert_eq!(s.app.screen(), Screen::Playing { focus: Control::Previous });
    s.click();
    s.until(5, "10 s back", |_, h| (was.saturating_sub(11)..=was.saturating_sub(7)).contains(&at(h)));

    // Remote mode: two presses, 30 s ahead.
    s.hold();
    assert_eq!(s.app.screen(), Screen::Remote);
    let was = at(&s.house);
    presses(&mut s, 2);
    s.until(5, "30 s ahead again", |_, h| (was + 29..=was + 33).contains(&at(h)));
}

#[test]
fn an_unplugged_speaker_is_a_problem_and_comes_back() {
    let settings = Settings { room: Some("RINCON_FAKE0101400".into()), ..Settings::default() };
    let mut s = Session::new(settings);
    s.until(5, "playing", |a, _| matches!(a.screen(), Screen::Playing { .. }));
    s.house.room(1).silent = true;
    s.until(20, "the problem", |a, _| a.screen() == Screen::Problem(Problem::Gone));
    s.house.room(1).silent = false;
    s.until(20, "playing again", |a, _| matches!(a.screen(), Screen::Playing { .. }));
}

#[test]
fn nothing_answering_says_so_and_a_long_hold_still_quits() {
    let mut s = Session {
        app: App::new(Settings { hosts: vec![Ipv4Addr::LOCALHOST], ..Settings::default() }, None, 0),
        worker: Worker::spawn(Config { port: 1, ssdp: false, sweep: false }),
        button: Button::default(),
        start: Instant::now(),
        house: Household::start(&[]).unwrap(),
    };
    s.until(5, "not found", |a, _| a.screen() == Screen::Problem(Problem::NotFound));
    s.round(vec![Input::Down]);
    let end = Instant::now() + Duration::from_millis(3200);
    while Instant::now() < end {
        s.round(Vec::new());
    }
    assert!(s.app.quit);
}

//! Whole sessions: the app and its network thread against the made-up
//! server (`musicassistant::fake`) on 127.0.0.1, in real time.

use musicassistant::app::{App, Control, Screen};
use musicassistant::credentials::Credentials;
use musicassistant::fake::{self, Server};
use musicassistant::net::Problem;
use musicassistant::settings::Settings;
use musicassistant::worker::{Config, Worker};
use nest_ui::input::{Button, Event, Input, LIST_DETENTS};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TOKEN: &str = "good";

struct Session {
    app: App,
    worker: Worker,
    button: Button,
    start: Instant,
    server: Arc<Server>,
}

impl Session {
    fn new(player: Option<&str>) -> Session {
        let server = Server::start(TOKEN).unwrap();
        let creds = Credentials { server: server.addr().to_string(), token: TOKEN.into() };
        Session::with(server, player, Some(creds))
    }

    fn with(server: Arc<Server>, player: Option<&str>, creds: Option<Credentials>) -> Session {
        let settings = Settings { server: Some(server.addr().to_string()), player: player.map(String::from) };
        let token = creds.as_ref().map(|c| c.token.clone()).unwrap_or_default();
        Session {
            app: App::new(settings, creds, None, 0),
            worker: Worker::spawn(Config { port: server.addr().port(), sweep: false, token }),
            button: Button::default(),
            start: Instant::now(),
            server,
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
        for s in self.app.take_sent() {
            self.worker.send(s);
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    /// Runs until `done`, for at most `secs`.
    fn until(&mut self, secs: u64, what: &str, done: impl Fn(&App, &Server) -> bool) {
        let end = Instant::now() + Duration::from_secs(secs);
        while !done(&self.app, &self.server) {
            assert!(
                Instant::now() < end,
                "timed out waiting for {what}; on {:?}, rows {:?}",
                self.app.screen(),
                self.app.rows()
            );
            self.round(Vec::new());
        }
    }

    fn wait(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.round(Vec::new());
        }
    }

    fn click(&mut self) {
        self.round(vec![Input::Down]);
        self.round(vec![Input::Up]);
    }

    /// One step of a list or the ring's controls, slowly enough not to be a fast turn.
    fn step(&mut self, dir: i32) {
        self.round(vec![Input::Turn(dir * LIST_DETENTS)]);
        self.wait(170);
    }

    /// Moves a list's cursor to the row labelled `label` and clicks it.
    fn choose(&mut self, label: &str) {
        self.until(10, &format!("a row {label}"), |a, _| a.rows().iter().any(|r| r == label));
        let to = self.app.rows().iter().position(|r| r == label).unwrap() as i32;
        let at = self.app.cursor() as i32;
        for _ in 0..(to - at).abs() {
            self.step((to - at).signum());
        }
        assert_eq!(self.app.rows()[self.app.cursor()], label);
        self.click();
    }

    /// Moves the playing screen's ring to `control` and clicks it.
    fn control(&mut self, control: Control) {
        let controls = self.app.controls();
        let to = controls.iter().position(|&c| c == control).unwrap() as i32;
        let at = controls.iter().position(|&c| c == self.app.selected()).unwrap() as i32;
        for _ in 0..(to - at).abs() {
            self.step((to - at).signum());
        }
        assert_eq!(self.app.selected(), control);
        self.click();
    }

    fn type_text(&mut self, text: &str) {
        use musicassistant::keyboard::{Key, KEYS};
        for c in text.chars().map(Key::Char).chain([Key::Done]) {
            let at = self.app.keyboard().unwrap().at as i32;
            let to = KEYS.iter().position(|&k| k == c).unwrap() as i32;
            self.round(vec![Input::Turn(to - at)]);
            assert_eq!(self.app.keyboard().unwrap().key(), c);
            self.click();
        }
    }
}

fn title(app: &App) -> String {
    app.player().and_then(|p| p.media.as_ref()).map(|m| m.title.clone()).unwrap_or_default()
}

fn player_title(server: &Server, id: &str) -> Option<String> {
    server.players().iter().find(|p| p.id == id).and_then(|p| p.media.as_ref().map(|m| m.0.clone()))
}

#[test]
fn with_no_token_it_asks_for_setup() {
    let server = Server::start(TOKEN).unwrap();
    let addr = server.addr().to_string();
    let mut s = Session::with(server, None, None);
    s.until(10, "the server found for the page", |a, _| a.found_server().is_some());
    assert_eq!(s.app.screen(), Screen::Setup);
    assert!(s.app.wants_setup_server());
    assert_eq!(s.app.found_server(), Some(addr.as_str()));
}

#[test]
fn signing_in_goes_on_to_the_players() {
    let server = Server::start(TOKEN).unwrap();
    let mut s = Session::with(server, None, None);
    s.until(10, "the server", |a, _| a.found_server().is_some());
    let creds = Credentials { server: s.server.addr().to_string(), token: TOKEN.into() };
    s.worker.set_token(TOKEN.into());
    s.app.signed_in(creds);
    assert!(!s.app.wants_setup_server());
    s.until(10, "the player list", |a, _| a.screen() == Screen::Players && a.rows().len() == 4);
    assert_eq!(s.app.rows(), ["‹ Back", "Kitchen", "Office", "Living room + 1"]);
}

#[test]
fn finds_the_server_and_opens_the_saved_player_playing() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing && a.art().is_some());
    assert_eq!(title(&s.app), fake::track_title(0, 0));
}

#[test]
fn an_idle_player_opens_the_menu() {
    let mut s = Session::new(Some(fake::OFFICE));
    s.until(10, "the menu", |a, _| a.screen() == Screen::Menu);
    assert_eq!(s.app.rows()[s.app.cursor()], "Favorites");
}

#[test]
fn browsing_to_an_album_track_plays_it_on_the_player() {
    let mut s = Session::new(Some(fake::OFFICE));
    s.until(10, "the menu", |a, _| a.screen() == Screen::Menu);
    s.choose("Library");
    s.choose("Albums");
    s.choose("Green Days");
    s.choose(&fake::track_title(1, 2));
    s.until(10, "the track playing", |a, srv| {
        a.screen() == Screen::Playing && player_title(srv, fake::OFFICE) == Some(fake::track_title(1, 2))
    });
    assert!(s.server.calls().contains(&"player_queues/play_media".to_string()));
    s.until(10, "the screen to show it", |a, _| title(a) == fake::track_title(1, 2));
}

#[test]
fn the_menu_control_and_back_go_round() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.control(Control::Menu);
    assert_eq!(s.app.screen(), Screen::Menu);
    s.choose("‹ Back");
    assert_eq!(s.app.screen(), Screen::Playing);
}

#[test]
fn the_players_control_switches_player_without_moving_music() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.control(Control::Players);
    s.until(10, "the player list", |a, _| a.screen() == Screen::Players && a.rows().len() == 4);
    s.choose("Office");
    s.until(10, "the office", |a, _| a.screen() == Screen::Playing && a.player().is_some_and(|p| p.name == "Office"));
    assert!(s.server.players().iter().any(|p| p.id == fake::KITCHEN && p.playing), "the kitchen plays on");
    assert_eq!(s.app.take_settings_to_save().and_then(|st| st.player).as_deref(), Some(fake::OFFICE));
}

#[test]
fn searching_types_and_plays_a_result() {
    let mut s = Session::new(Some(fake::OFFICE));
    s.until(10, "the menu", |a, _| a.screen() == Screen::Menu);
    s.choose("Search…");
    assert_eq!(s.app.screen(), Screen::Search);
    s.type_text("blue");
    s.until(10, "results", |a, _| a.rows().iter().any(|r| r == "Blue Radio"));
    assert_eq!(s.app.screen(), Screen::Menu);
    s.choose("Blue Radio");
    s.until(10, "the station", |_, srv| player_title(srv, fake::OFFICE).as_deref() == Some("Blue Radio"));
}

#[test]
fn a_hold_does_nothing_and_a_long_hold_quits() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    let now = s.now();
    s.app.handle(Event::Hold, now);
    s.app.handle(Event::Up, now);
    assert_eq!(s.app.screen(), Screen::Playing);
    assert!(!s.app.quit());
    s.app.handle(Event::LongHold, now);
    assert!(s.app.quit());
}

#[test]
fn a_chosen_player_that_is_gone_opens_the_player_list() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.server.players().retain(|p| p.id != fake::KITCHEN);
    s.until(35, "the player list without the kitchen", |a, _| {
        a.screen() == Screen::Players && a.rows().len() == 3 && !a.rows().iter().any(|r| r == "Kitchen")
    });
}

#[test]
fn a_revoked_token_goes_back_to_setup() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.server.set_token("other");
    s.until(10, "setup", |a, _| a.screen() == Screen::Setup);
    assert!(s.app.wants_setup_server());
    assert_eq!(s.app.found_server(), Some(s.server.addr().to_string().as_str()));
}

#[test]
fn a_server_that_stops_answering_is_a_problem_and_comes_back() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.server.set_slow(Duration::from_secs(4));
    s.until(20, "a problem", |a, _| matches!(a.screen(), Screen::Problem(Problem::Gone | Problem::NotFound)));
    s.server.set_slow(Duration::ZERO);
    s.until(25, "playing again", |a, _| a.screen() == Screen::Playing);
}

#[test]
fn volume_follows_the_ring() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing && a.player().is_some_and(|p| p.volume.is_some()));
    s.control(Control::Volume);
    assert_eq!(s.app.screen(), Screen::Volume);
    s.round(vec![Input::Turn(5)]);
    s.until(5, "the volume sent", |_, srv| srv.players().iter().any(|p| p.id == fake::KITCHEN && p.volume == 30));
    s.click();
    assert_eq!(s.app.screen(), Screen::Playing);
}

#[test]
fn signing_in_again_after_a_revoked_token_plays_on() {
    let mut s = Session::new(Some(fake::KITCHEN));
    s.until(10, "playing", |a, _| a.screen() == Screen::Playing);
    s.server.set_token("other");
    s.until(10, "setup", |a, _| a.screen() == Screen::Setup);
    s.wait(300);
    s.worker.set_token("other".into());
    s.app.signed_in(Credentials { server: s.server.addr().to_string(), token: "other".into() });
    s.until(10, "playing again", |a, _| a.screen() == Screen::Playing);
    s.server.players().iter_mut().find(|p| p.id == fake::KITCHEN).unwrap().media =
        Some((fake::track_title(2, 0), "Artist 002".into(), "Red Nights".into()));
    s.until(10, "the new track shown", |a, _| title(a) == fake::track_title(2, 0));
    s.control(Control::Players);
    s.until(10, "the player list", |a, _| a.screen() == Screen::Players && a.rows().len() == 4);
}

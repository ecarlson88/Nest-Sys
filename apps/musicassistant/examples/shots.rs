//! Saves the app's main screens as PNGs, run against the made-up server:
//!
//!     cargo run -p musicassistant --example shots -- OUT_DIR
use musicassistant::app::{App, Control, Screen};
use musicassistant::credentials::Credentials;
use musicassistant::draw;
use musicassistant::fake::{self, Server};
use musicassistant::keyboard::{Key, KEYS};
use musicassistant::settings::Settings;
use musicassistant::worker::{Config, Worker};
use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Event, LIST_DETENTS};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Shots {
    app: App,
    worker: Worker,
    start: Instant,
    canvas: Canvas,
    out: std::path::PathBuf,
    _server: Arc<Server>,
}

impl Shots {
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn run(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            let t = self.now();
            for r in self.worker.replies() {
                self.app.reply(r, t);
            }
            self.app.tick(t);
            for s in self.app.take_sent() {
                self.worker.send(s);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ev(&mut self, e: Event) {
        let t = self.now();
        self.app.handle(e, t);
        self.run(200);
    }

    fn shot(&mut self, name: &str, url: Option<&str>) {
        let t = self.now();
        draw::draw(&self.app, &mut self.canvas, url, t);
        std::fs::write(self.out.join(format!("{name}.png")), self.canvas.to_png()).unwrap();
        println!("{name}: {:?}", self.app.screen());
    }

    /// Moves the list's cursor to `label` and clicks it.
    fn choose(&mut self, label: &str) {
        let to = self.app.rows().iter().position(|r| r == label).unwrap_or_else(|| panic!("no {label}"));
        let at = self.app.cursor();
        let d = to as i32 - at as i32;
        for _ in 0..d.abs() {
            self.ev(Event::Turn(d.signum() * LIST_DETENTS));
        }
        self.ev(Event::Click);
        self.run(500);
    }

    fn control(&mut self, c: Control) {
        let controls = self.app.controls();
        let to = controls.iter().position(|&x| x == c).unwrap() as i32;
        let at = controls.iter().position(|&x| x == self.app.selected()).unwrap() as i32;
        for _ in 0..(to - at).abs() {
            self.ev(Event::Turn((to - at).signum() * LIST_DETENTS));
        }
    }
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "shots".into()));
    std::fs::create_dir_all(&out).unwrap();
    let server = Server::start("t").unwrap();
    let addr = server.addr().to_string();

    // Signed out: the setup page's QR code.
    let settings = Settings { server: Some(addr.clone()), player: Some(fake::KITCHEN.into()) };
    let worker = Worker::spawn(Config { port: server.addr().port(), sweep: false, token: String::new() });
    let app = App::new(settings.clone(), None, None, 0);
    let mut s = Shots { app, worker, start: Instant::now(), canvas: Canvas::new(FACE), out, _server: server.clone() };
    s.run(500);
    s.shot("1-setup", Some("http://192.168.1.50:8480/?k=0123456789abcdef0123456789abcdef"));

    let creds = Credentials { server: addr, token: "t".into() };
    s.worker = Worker::spawn(Config { port: server.addr().port(), sweep: false, token: "t".into() });
    s.app = App::new(settings, Some(creds), None, 0);
    s.run(1500);
    assert_eq!(s.app.screen(), Screen::Playing);
    s.shot("2-playing", None);
    s.control(Control::Volume);
    s.ev(Event::Click);
    for _ in 0..12 {
        s.ev(Event::Turn(1));
    }
    s.shot("3-volume", None);
    s.ev(Event::Click);
    s.control(Control::Players);
    s.ev(Event::Click);
    s.run(500);
    s.shot("4-players", None);
    s.choose("‹ Back");
    s.control(Control::Menu);
    s.ev(Event::Click);
    s.shot("5-menu", None);
    s.choose("Library");
    s.choose("Artists");
    s.shot("6-artists", None);
    s.choose("‹ Back");
    s.choose("Albums");
    s.choose("Blue Hours");
    s.shot("7-album", None);
    s.choose("‹ Back");
    s.choose("‹ Back");
    s.choose("‹ Back");
    s.choose("Search…");
    for c in "blue".chars().map(Key::Char) {
        let at = s.app.keyboard().unwrap().at as i32;
        let to = KEYS.iter().position(|&k| k == c).unwrap() as i32;
        s.ev(Event::Turn(to - at));
        s.ev(Event::Click);
    }
    s.shot("8-search", None);
    let at = s.app.keyboard().unwrap().at as i32;
    let to = KEYS.iter().position(|&k| k == Key::Done).unwrap() as i32;
    s.ev(Event::Turn(to - at));
    s.ev(Event::Click);
    s.run(800);
    s.shot("9-results", None);
}

//! The Music Assistant app (apps/musicassistant/DESIGN.md). In a browser:
//!
//!     cargo run -p musicassistant
//!
//! then open http://127.0.0.1:8480. In a browser it runs against a made-up
//! server on this computer (`musicassistant::fake`), signed in, through the
//! same network thread a unit uses; `-- --setup` starts signed out, with
//! the setup page on 127.0.0.1:8481 against that server; `-- --real` looks
//! for Music Assistant on this computer's network, signed out. On a unit,
//! the launcher runs it.

use musicassistant::app::{App, Light};
use musicassistant::credentials::{self, Credentials};
use musicassistant::draw;
use musicassistant::fake;
use musicassistant::settings::{self, Settings};
use musicassistant::setup::{self, SetupServer};
use musicassistant::worker::{Config, Worker};
use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

/// How long after a failed start the setup page is tried again.
const RETRY_MS: u64 = 5_000;
/// How long setup waits for the server's address, to fill in, before
/// starting without it.
const WAIT_FOR_SERVER_MS: u64 = 15_000;

/// The ring, the click and time made into events for the app.
struct Front {
    app: App,
    button: Button,
}

impl Front {
    fn step(&mut self, inputs: Vec<Input>, now_ms: u64) {
        let mut events = Vec::new();
        for input in inputs {
            match input {
                Input::Turn(n) => events.push(Event::Turn(n)),
                Input::Down => events.extend(self.button.down(now_ms)),
                Input::Up => events.extend(self.button.up(now_ms)),
            }
        }
        events.extend(self.button.tick(now_ms));
        for ev in events {
            self.app.handle(ev, now_ms);
        }
        self.app.tick(now_ms);
    }
}

/// Where the setup page listens, and where it saves.
struct Place {
    bind: String,
    /// None: the unit's own address on the network, looked up each start.
    address: Option<Ipv4Addr>,
    dir: PathBuf,
}

impl Place {
    fn address(&self) -> Option<Ipv4Addr> {
        if self.address.is_some() {
            return self.address;
        }
        // Connecting a UDP socket sends nothing; it only picks the route.
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        match socket.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        }
    }
}

/// The setup page: running while the app has no token that works.
#[derive(Default)]
struct Setup {
    server: Option<SetupServer>,
    wanted_ms: Option<u64>,
    retry_ms: Option<u64>,
}

impl Setup {
    /// One round; the credentials, once the page saved a token that works.
    fn step(&mut self, app: &App, place: &Place, now_ms: u64) -> Option<Credentials> {
        if !app.wants_setup_server() {
            *self = Setup::default();
            return None;
        }
        if let Some(c) = self.server.as_ref().and_then(SetupServer::done) {
            *self = Setup::default();
            return Some(c);
        }
        let since = *self.wanted_ms.get_or_insert(now_ms);
        let ready = app.found_server().is_some() || now_ms >= since + WAIT_FOR_SERVER_MS;
        if self.server.is_none() && ready && self.retry_ms.is_none_or(|at| now_ms >= at) {
            self.retry_ms = None;
            let started = place.address().map(|address| {
                SetupServer::start(setup::Config {
                    bind: place.bind.clone(),
                    address,
                    dir: place.dir.clone(),
                    server: app.found_server().map(str::to_string),
                    read_timeout: Duration::from_secs(5),
                })
            });
            match started {
                Some(Ok(server)) => self.server = Some(server),
                Some(Err(e)) => eprintln!("musicassistant: setup page: {}", e.kind()),
                None => {}
            }
            if self.server.is_none() {
                self.retry_ms = Some(now_ms + RETRY_MS);
            }
        }
        None
    }

    fn url(&self) -> Option<String> {
        self.server.as_ref().map(SetupServer::url)
    }
}

/// The app with its network thread, its setup page and its folder, run the
/// same way in a browser and on a unit.
struct Runner {
    front: Front,
    worker: Worker,
    setup: Setup,
    place: Place,
    canvas: Canvas,
    last: Option<draw::Shown>,
    /// Where settings.json goes; None in a browser.
    dir: Option<PathBuf>,
}

impl Runner {
    fn new(app: App, worker: Worker, place: Place, dir: Option<PathBuf>) -> Runner {
        Runner {
            front: Front { app, button: Button::default() },
            worker,
            setup: Setup::default(),
            place,
            canvas: Canvas::new(FACE),
            last: None,
            dir,
        }
    }

    /// One round: true if the screen needs showing again.
    fn round(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool {
        for reply in self.worker.replies() {
            self.front.app.reply(reply, now_ms);
        }
        self.front.step(inputs, now_ms);
        if let Some(c) = self.setup.step(&self.front.app, &self.place, now_ms) {
            self.worker.set_token(c.token.clone());
            self.front.app.signed_in(c);
        }
        for sent in self.front.app.take_sent() {
            self.worker.send(sent);
        }
        if let Some(s) = self.front.app.take_settings_to_save() {
            if let Some(dir) = &self.dir {
                if let Err(e) = settings::save(dir, &s) {
                    eprintln!("musicassistant: {}: {e}", settings::FILE);
                }
            }
        }
        let app = &self.front.app;
        if app.light(now_ms) == Light::Off {
            return false;
        }
        let url = self.setup.url();
        let now = draw::shown(app, url.as_deref(), now_ms);
        let draw = self.last.as_ref() != Some(&now);
        if draw {
            draw::draw(app, &mut self.canvas, url.as_deref(), now_ms);
        }
        self.last = Some(now);
        draw
    }

    fn wait_ms(&self) -> u64 {
        if self.front.app.held_ms().is_some() {
            8
        } else {
            30
        }
    }
}

/// In a browser, on any computer.
fn simulate(real: bool, signed_out: bool) -> std::io::Result<()> {
    let mut sim = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let dir = std::env::temp_dir().join("musicassistant-sim");
    std::fs::create_dir_all(&dir)?;
    let place = Place { bind: "127.0.0.1:8481".into(), address: Some(Ipv4Addr::LOCALHOST), dir };
    let (app, worker) = if real {
        (App::new(Settings::default(), None, Some(60_000), 0), Worker::spawn(Config::default()))
    } else {
        let token = "sim-token";
        let server = fake::Server::start(token)?;
        let addr = server.addr().to_string();
        // The made-up server lives as long as the simulator.
        std::mem::forget(server);
        let creds = (!signed_out).then(|| Credentials { server: addr.clone(), token: token.into() });
        let settings = Settings { server: Some(addr.clone()), player: Some(fake::KITCHEN.into()) };
        let port = addr.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let config = Config { port, sweep: false, token: creds.as_ref().map(|c| c.token.clone()).unwrap_or_default() };
        (App::new(settings, creds, Some(60_000), 0), Worker::spawn(config))
    };
    let start = std::time::Instant::now();
    let mut run = Runner::new(app, worker, place, None);
    while !run.front.app.quit() {
        let now = start.elapsed().as_millis() as u64;
        if run.round(sim.poll(), now) {
            sim.show(&run.canvas);
        }
        run.front.app.take_sounds();
        std::thread::sleep(Duration::from_millis(run.wait_ms()));
    }
    Ok(())
}

/// On the unit's own display, ring, backlight and piezo.
#[cfg(target_os = "linux")]
fn unit(dir: PathBuf) -> std::io::Result<()> {
    use nest_ui::device::{stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tones};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    // SIGTERM: the launcher is stopping; it waits 3 s.
    let stop = stop_flag();
    let mut backlight = Backlight::open();
    let normal = launcher_level().unwrap_or(0.7);
    let mut fb = Framebuffer::open(Path::new("/dev/fb0"))?;
    let _console = Console::graphics();
    let mut inputs = Inputs::open(Path::new("/dev/input"))?;
    let (beeper, tones) = (Beeper::open(), Tones::from_env());
    let start = std::time::Instant::now();
    let screen_off_ms = nest_ui::env::screen_off_from_env().map(|s| s.saturating_mul(1000));
    let creds = credentials::load(&dir);
    let mut settings = settings::load(&dir);
    if settings.server.is_none() {
        settings.server = creds.as_ref().map(|c| c.server.clone());
    }
    let config = Config { token: creds.as_ref().map(|c| c.token.clone()).unwrap_or_default(), ..Config::default() };
    let app = App::new(settings, creds, screen_off_ms, 0);
    let place = Place { bind: format!("0.0.0.0:{}", setup::PORT), address: None, dir: dir.clone() };
    let mut run = Runner::new(app, Worker::spawn(config), place, Some(dir));
    eprintln!("musicassistant: started");
    let mut light = None;
    while !run.front.app.quit() && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms() as i32);
        let now = start.elapsed().as_millis() as u64;
        if run.round(got, now) {
            fb.show(&run.canvas);
        }
        let l = run.front.app.light(now);
        if light != Some(l) {
            if let Some(b) = &mut backlight {
                b.set(if l == Light::On { normal } else { 0.0 });
            }
            light = Some(l);
        }
        let sounds = run.front.app.take_sounds();
        if let Some(b) = &beeper {
            for sound in sounds {
                if let Some(tone) = tones.of(sound) {
                    b.play(tone);
                }
            }
        }
    }
    eprintln!("musicassistant: stopping");
    fb.keep_shown();
    Ok(())
}

/// The backlight's level as the launcher left it, as a fraction of full.
#[cfg(target_os = "linux")]
fn launcher_level() -> Option<f32> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).min()?;
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok()?.trim().parse::<f32>().ok();
    let (now, max) = (read("brightness")?, read("max_brightness")?);
    (max > 0.0 && now > 0.0).then(|| (now / max).min(1.0))
}

fn main() -> std::io::Result<()> {
    // The launcher says where the app's folder is; only it does.
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("NEST_APP_DIR") {
        return unit(PathBuf::from(dir));
    }
    let args: Vec<String> = std::env::args().collect();
    simulate(args.iter().any(|a| a == "--real"), args.iter().any(|a| a == "--setup"))
}

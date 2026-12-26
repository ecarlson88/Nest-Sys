//! The OpenAVC app (apps/openavc/DESIGN.md). In a browser:
//!
//!     cargo run -p openavc
//!
//! then open http://127.0.0.1:8480. It runs against a made-up server on
//! this computer (`openavc::fake`), through the same network thread a unit
//! uses; `-- --setup` starts with no server, and the phone's page on
//! 127.0.0.1:8481; `-- HOST[:PORT]` is a panel of a real server. On a unit,
//! the launcher runs it.

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Input};
use openavc::app::App;
use openavc::draw::Drawer;
use openavc::fake::Fake;
use openavc::saved::{self, Server};
use openavc::setup::{self, SetupServer};
use openavc::worker::Worker;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long after a failed start the phone's page is tried again.
const RETRY_MS: u64 = 5_000;

/// Where the phone's page listens.
struct Place {
    bind: String,
    /// None: the unit's own address on the network, looked up each start.
    address: Option<Ipv4Addr>,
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
            std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        }
    }
}

/// Saves the page used last on a thread of its own: the ring does not wait
/// for the flash. Dropping it waits for the last one.
struct Saver {
    pages: Option<Sender<String>>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    fn spawn(dir: PathBuf) -> Saver {
        let (pages, wanted) = channel::<String>();
        let thread = std::thread::spawn(move || {
            while let Ok(page) = wanted.recv() {
                let page = wanted.try_iter().last().unwrap_or(page);
                if let Err(e) = saved::save_page(&dir, &page) {
                    eprintln!("openavc: could not save the page: {}", e.kind());
                }
            }
        });
        Saver { pages: Some(pages), thread: Some(thread) }
    }

    fn save(&self, page: String) {
        if let Some(pages) = &self.pages {
            let _ = pages.send(page);
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.pages = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The app with its network thread, the phone's page and its folder, run
/// the same way in a browser and on a unit.
struct Runner {
    app: App,
    /// The server as last chosen.
    server: Option<Server>,
    button: Button,
    /// Not while a server is being chosen: both save `server.json`.
    worker: Option<Worker>,
    setup: Option<SetupServer>,
    setup_retry_ms: u64,
    place: Place,
    dir: PathBuf,
    saver: Saver,
    drawer: Drawer,
    canvas: Canvas,
}

impl Runner {
    fn new(dir: PathBuf, place: Place, screen_off_ms: Option<u64>) -> Runner {
        let server = saved::load_server(&dir);
        let app = App::new(server.as_ref().map(|s| s.address.clone()), saved::load_page(&dir), screen_off_ms, 0);
        Runner {
            app,
            server,
            button: Button::default(),
            worker: None,
            setup: None,
            setup_retry_ms: 0,
            place,
            saver: Saver::spawn(dir.clone()),
            dir,
            drawer: Drawer::new(),
            canvas: Canvas::new(FACE),
        }
    }

    /// Runs the phone's page or the network thread, whichever is wanted.
    fn connect(&mut self, now_ms: u64) {
        let left = self.setup.as_ref().is_some_and(|s| s.done().is_some()) || !self.app.wants_setup();
        if let Some(server) = self.setup.take_if(|_| left).and_then(SetupServer::close) {
            self.app.set_server(server.address.clone(), now_ms);
            self.server = Some(server);
        }
        if !self.app.wants_setup() {
            if self.worker.is_none() {
                // The network thread may have saved a newer cookie.
                let server = saved::load_server(&self.dir).or_else(|| self.server.clone());
                self.worker = server.map(|server| Worker::spawn(server, self.dir.clone()));
            }
            return;
        }
        if self.worker.take().is_some() {
            self.app.take(openavc::net::FromServer::Lost, now_ms);
        }
        if self.setup.is_some() || now_ms < self.setup_retry_ms {
            return;
        }
        self.setup_retry_ms = now_ms + RETRY_MS;
        let Some(address) = self.place.address() else { return };
        let config = setup::Config {
            bind: self.place.bind.clone(),
            address,
            dir: self.dir.clone(),
            server: self.app.server().map(str::to_string),
            read_timeout: Duration::from_secs(5),
        };
        match SetupServer::start(config) {
            Ok(server) => self.setup = Some(server),
            Err(e) => eprintln!("openavc: the phone's page: {}", e.kind()),
        }
    }

    /// One round: true if the screen needs showing again.
    fn round(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool {
        self.connect(now_ms);
        for m in self.worker.iter().flat_map(Worker::received) {
            self.app.take(m, now_ms);
        }
        for input in inputs {
            let events = match input {
                Input::Turn(n) => vec![nest_ui::input::Event::Turn(n)],
                Input::Down => self.button.down(now_ms),
                Input::Up => self.button.up(now_ms),
            };
            for ev in events {
                self.app.handle(ev, now_ms);
            }
        }
        if let Some(ev) = self.button.tick(now_ms) {
            self.app.handle(ev, now_ms);
        }
        self.app.tick(now_ms);
        for m in self.app.take_sent() {
            if let Some(worker) = &self.worker {
                worker.send(m);
            }
        }
        if let Some(page) = self.app.take_page_to_save() {
            self.saver.save(page);
        }
        if !self.app.lit() {
            return false;
        }
        let url = self.setup.as_ref().map(SetupServer::url);
        self.drawer.frame(&self.app, url.as_deref(), &mut self.canvas, now_ms)
    }

    /// How long to wait for the ring before the next round.
    fn wait_ms(&self) -> u64 {
        let moving = self.drawer.moving() || self.app.open().is_some();
        if self.app.lit() && (moving || self.app.clicking()) {
            8
        } else {
            30
        }
    }
}

/// In a browser, on any computer.
fn simulate(setup: bool, address: Option<String>) -> std::io::Result<()> {
    let mut sim = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    let dir = std::env::temp_dir().join("openavc-sim");
    std::fs::create_dir_all(&dir)?;
    let fake = Fake::start(setup)?;
    match address {
        // A real server's approval is kept for the next time.
        Some(address) if saved::load_server(&dir).is_some_and(|s| s.address == address) => {}
        address => {
            let _ = std::fs::remove_file(dir.join("server.json"));
            let _ = std::fs::remove_file(dir.join("settings.json"));
            if !setup {
                let address = address.unwrap_or_else(|| fake.address());
                saved::save_server(&dir, &Server { address, cookie: None })?;
            }
        }
    }
    println!("open http://127.0.0.1:8480");
    if setup {
        println!("the made-up server is at {}, and lets a panel in 10 s after it asks", fake.address());
    }
    let place = Place { bind: "127.0.0.1:8481".into(), address: Some(Ipv4Addr::LOCALHOST) };
    let mut run = Runner::new(dir, place, None);
    let start = std::time::Instant::now();
    let mut waiting = None;
    let mut printed = None;
    while !run.app.quit() {
        let now = start.elapsed().as_millis() as u64;
        if run.round(sim.poll(), now) {
            sim.show(&run.canvas);
        }
        run.app.take_sounds();
        let url = run.setup.as_ref().map(SetupServer::url);
        if url.is_some() && url != printed {
            println!("the phone's page: {}", url.as_deref().unwrap_or(""));
            printed = url;
        }
        let asked = setup && matches!(run.app.view(), openavc::app::View::Waiting { .. });
        if asked && now > *waiting.get_or_insert(now) + 10_000 {
            fake.approve();
            waiting = None;
        }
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
    let place = Place { bind: format!("0.0.0.0:{}", setup::PORT), address: None };
    let mut run = Runner::new(dir, place, screen_off_ms);
    eprintln!("openavc: started");
    let mut lit = None;
    while !run.app.quit() && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms() as i32);
        let now = start.elapsed().as_millis() as u64;
        if run.round(got, now) {
            fb.show(&run.canvas);
        }
        if lit != Some(run.app.lit()) {
            lit = Some(run.app.lit());
            if let Some(b) = &mut backlight {
                b.set(if run.app.lit() { normal } else { 0.0 });
            }
        }
        for sound in run.app.take_sounds() {
            if let (Some(b), Some(tone)) = (&beeper, tones.of(sound)) {
                b.play(tone);
            }
        }
    }
    eprintln!("openavc: stopping");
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let address = args.iter().find(|a| !a.starts_with("--")).map(|a| {
        openavc::checkin::parse_address(a).unwrap_or_else(|| {
            eprintln!("not an address: {a}");
            std::process::exit(2);
        })
    });
    simulate(args.iter().any(|a| a == "--setup"), address)
}

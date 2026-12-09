//! The Spotify app (apps/spotify/DESIGN.md). In a browser:
//!
//!     cargo run -p spotify
//!
//! then open http://127.0.0.1:8480 (`-- --setup` starts signed out, to look at
//! the setup screen, with its page on 127.0.0.1:8481; `-- --simple` starts with
//! the simple controls, a choice a browser does not keep). In a browser, the
//! simulator answers every request itself with one made-up track. On a unit,
//! the launcher runs it, and the network thread answers once credentials are
//! saved (credentials.json in the app's folder); without them it shows its
//! setup screen.

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use spotify::app::{App, Light};
use spotify::credentials::Credentials;
use spotify::http::SetupServer;
use spotify::net::{Outcome, Reply, Request, Sent};
use spotify::player::{Device, Playback, Track};
use spotify::qr::Qr;
use spotify::settings::{self, Controls};
use spotify::worker::Worker;
use spotify::{credentials, draw, screen_off};
use std::net::Ipv4Addr;

/// The ring, the click and time made into events for the app.
struct Front {
    app: App,
    button: Button,
}

impl Front {
    /// One round; true if there was input.
    fn step(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool {
        let mut events = Vec::new();
        for input in inputs {
            match input {
                Input::Turn(n) => events.push(Event::Turn(n)),
                Input::Down => events.extend(self.button.down(now_ms)),
                Input::Up => events.extend(self.button.up(now_ms)),
            }
        }
        // Holds come with time, not with an input.
        events.extend(self.button.tick(now_ms));
        let any = !events.is_empty();
        for ev in events {
            self.app.handle(ev, now_ms);
        }
        self.app.tick(now_ms);
        any
    }
}

/// Answers requests as Spotify would, with one track, after a short delay.
struct Canned {
    playback: Playback,
    /// When `playback` was true.
    at_ms: u64,
    waiting: Vec<(u64, Sent)>,
}

/// The canned track's art: the test image made for this repository.
const CANNED_ART_URL: &str = "canned:art";
const CANNED_ART: &[u8] = include_bytes!("../tests/data/art.jpg");

/// How long a canned reply takes.
const CANNED_MS: u64 = 300;

impl Canned {
    fn new() -> Canned {
        let track = Track {
            id: "canned".into(),
            name: "Time (You and I)".into(),
            artists: "Khruangbin".into(),
            art_url: Some(CANNED_ART_URL.into()),
            duration_ms: 240_000,
        };
        let device = Device { supports_volume: true, volume_percent: Some(40) };
        Canned {
            playback: Playback { track: Some(track), device, is_playing: true, progress_ms: 0 },
            at_ms: 0,
            waiting: Vec::new(),
        }
    }

    fn take(&mut self, sent: impl IntoIterator<Item = Sent>, now_ms: u64) {
        self.waiting.extend(sent.into_iter().map(|s| (now_ms + CANNED_MS, s)));
    }

    /// The replies due by `now_ms`.
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        let (due, later): (Vec<_>, Vec<_>) = self.waiting.drain(..).partition(|(at, _)| *at <= now_ms);
        self.waiting = later;
        due.into_iter().map(|(_, sent)| Reply { id: sent.id, outcome: self.answer(sent.request, now_ms) }).collect()
    }

    fn answer(&mut self, request: Request, now_ms: u64) -> Outcome {
        let p = &mut self.playback;
        p.progress_ms = p.progress_at(self.at_ms, now_ms);
        if p.ends_at(now_ms).is_none() && p.is_playing {
            p.progress_ms = 0;
        }
        self.at_ms = now_ms;
        match request {
            Request::Poll => return Outcome::Player(Some(p.clone())),
            Request::Play => p.is_playing = true,
            Request::Pause => p.is_playing = false,
            Request::Next | Request::Previous => p.progress_ms = 0,
            Request::Volume(v) => p.device.volume_percent = Some(v),
            Request::Art(url) => {
                return Outcome::Art((url == CANNED_ART_URL).then(|| spotify::art::decode(CANNED_ART).ok()).flatten())
            }
        }
        Outcome::Done
    }
}

/// Whatever answers the app's requests: the canned player in a browser, the
/// network thread on a unit.
trait Backend {
    fn send(&mut self, sent: Sent, now_ms: u64);
    /// The replies that are due.
    fn replies(&mut self, now_ms: u64) -> Vec<Reply>;
}

impl Backend for Canned {
    fn send(&mut self, sent: Sent, now_ms: u64) {
        self.take([sent], now_ms);
    }
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        Canned::replies(self, now_ms)
    }
}

impl Backend for Worker {
    fn send(&mut self, sent: Sent, _now_ms: u64) {
        Worker::send(self, sent);
    }
    fn replies(&mut self, _now_ms: u64) -> Vec<Reply> {
        Worker::replies(self)
    }
}

/// Not signed in: nothing is sent, and nothing comes back.
impl<B: Backend> Backend for Option<B> {
    fn send(&mut self, sent: Sent, now_ms: u64) {
        if let Some(b) = self {
            b.send(sent, now_ms);
        }
    }
    fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
        self.as_mut().map_or_else(Vec::new, |b| b.replies(now_ms))
    }
}

/// One round of the app with its backend: true if the screen needs showing again.
fn pump(run: &mut Runner, backend: &mut impl Backend, inputs: Vec<Input>, now_ms: u64) -> bool {
    let replies = backend.replies(now_ms);
    let draw = run.round(inputs, replies, now_ms);
    for sent in run.front.app.out.drain(..) {
        backend.send(sent, now_ms);
    }
    draw
}

/// How long after no Wi-Fi or a taken port before starting setup is tried again.
const RETRY_MS: u64 = 5_000;

/// What the setup server needs from the machine it runs on.
trait Launcher {
    /// The machine's private IPv4 address on the network, if it has one.
    fn address(&self) -> Option<Ipv4Addr>;
    fn start(&self, address: Ipv4Addr) -> std::io::Result<SetupServer>;
}

/// The setup server and what the setup screen shows for it: running while the
/// app wants setup, and not otherwise.
#[derive(Default)]
struct Setup {
    server: Option<SetupServer>,
    view: Option<draw::SetupView>,
    /// When a failed start may be tried again.
    retry_ms: Option<u64>,
}

impl Setup {
    /// One round; the credentials, once the phone has finished signing in.
    fn step(&mut self, app: &App, launcher: &impl Launcher, now_ms: u64) -> Option<Credentials> {
        if !app.setup_wanted() {
            *self = Setup::default();
            return None;
        }
        if let Some(credentials) = self.server.as_ref().and_then(SetupServer::done) {
            *self = Setup::default();
            return Some(credentials);
        }
        if self.server.is_none() && self.retry_ms.is_none_or(|at| now_ms >= at) {
            self.retry_ms = None;
            self.view = Some(match launcher.address() {
                None => draw::SetupView::Message("Connect to Wi-Fi to set up"),
                Some(address) => match launcher.start(address) {
                    Ok(server) => {
                        let view = Qr::new(&server.url())
                            .map_or(draw::SetupView::Message("Can't start setup."), draw::SetupView::Qr);
                        self.server = Some(server);
                        view
                    }
                    Err(e) => {
                        eprintln!("spotify: setup server: {}", e.kind());
                        draw::SetupView::Message("Can't start setup. Port 8480 is in use.")
                    }
                },
            });
            if self.server.is_none() {
                self.retry_ms = Some(now_ms + RETRY_MS);
            }
        }
        None
    }
}

/// The app run the same way in a browser and on a unit.
struct Runner {
    front: Front,
    canvas: Canvas,
    /// The logo, from the app's folder, when there is one.
    logo: Option<nest_ui::canvas::Image>,
    /// What was last drawn, to draw only when it changes.
    last: Option<draw::Shown>,
    /// What the setup screens show, from `Setup`.
    setup: Option<draw::SetupView>,
}

impl Runner {
    fn new(app: App) -> Runner {
        Runner {
            front: Front { app, button: Button::default() },
            canvas: Canvas::new(FACE),
            logo: None,
            last: None,
            setup: None,
        }
    }

    /// One round: true if the screen needs showing again.
    fn round(&mut self, inputs: Vec<Input>, replies: Vec<Reply>, now_ms: u64) -> bool {
        for reply in replies {
            self.front.app.reply(reply, now_ms);
        }
        self.front.step(inputs, now_ms);
        let app = &self.front.app;
        if app.light(now_ms) == Light::Off {
            return false;
        }
        let now = draw::shown(app, self.setup.as_ref(), now_ms);
        let draw = self.last.as_ref() != Some(&now) || app.held_ms.is_some();
        if draw {
            draw::draw(app, self.logo.as_ref(), self.setup.as_ref(), &mut self.canvas, now_ms);
        }
        self.last = Some(now);
        draw
    }

    fn wait_ms(&self) -> u64 {
        if self.front.app.held_ms.is_some() {
            8
        } else {
            30
        }
    }
}

/// The unit's own network: the address its default route leaves from, and
/// the setup server on port 8480.
struct Network {
    dir: std::path::PathBuf,
}

impl Launcher for Network {
    fn address(&self) -> Option<Ipv4Addr> {
        // Connecting a UDP socket sends nothing; it only picks the route.
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        match socket.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        }
    }

    fn start(&self, address: Ipv4Addr) -> std::io::Result<SetupServer> {
        SetupServer::start(spotify::http::Config {
            bind: format!("0.0.0.0:{}", spotify::signin::PORT),
            address,
            client: spotify::client::Client::new(spotify::client::Endpoints::spotify()),
            dir: self.dir.clone(),
            saved_client_id: credentials::load(&self.dir).map(|c| c.client_id),
            read_timeout: std::time::Duration::from_secs(5),
        })
    }
}

/// For `--setup` in a browser: the setup screen for looking at, with a server
/// that only the simulator's own computer can reach.
struct Preview;

impl Launcher for Preview {
    fn address(&self) -> Option<Ipv4Addr> {
        Some(Ipv4Addr::LOCALHOST)
    }

    fn start(&self, address: Ipv4Addr) -> std::io::Result<SetupServer> {
        let dir = std::env::temp_dir().join("spotify-setup-preview");
        std::fs::create_dir_all(&dir)?;
        SetupServer::start(spotify::http::Config {
            bind: "127.0.0.1:8481".into(),
            address,
            client: spotify::client::Client::new(spotify::client::Endpoints::spotify()),
            dir,
            saved_client_id: None,
            read_timeout: std::time::Duration::from_secs(5),
        })
    }
}

/// A logo for the logo screens: a PNG, never one kept in this repository.
fn load_logo(path: &std::path::Path) -> Option<nest_ui::canvas::Image> {
    let bytes = std::fs::read(path).ok()?;
    match nest_ui::canvas::Image::from_png(&bytes) {
        Ok(img) => Some(img),
        Err(e) => {
            eprintln!("spotify: {}: {e}", path.display());
            None
        }
    }
}

/// In a browser, on any computer; `logo` is a PNG to try on the logo screens.
fn simulate(logo: Option<std::path::PathBuf>, setup_preview: bool, simple: bool) -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let start = std::time::Instant::now();
    let controls = if simple { Controls::Simple } else { Controls::Full };
    let mut run = Runner::new(App::new(!setup_preview, Some(screen_off::DEFAULT_MS), 0).with_controls(controls));
    run.logo = logo.as_deref().and_then(load_logo);
    let mut canned = Canned::new();
    let mut setup = Setup::default();
    let mut light = None;
    while !run.front.app.quit {
        let now = start.elapsed().as_millis() as u64;
        if setup_preview {
            setup.step(&run.front.app, &Preview, now);
            run.setup = setup.view.clone();
        }
        if pump(&mut run, &mut canned, server.poll(), now) {
            server.show(&run.canvas);
        }
        run.front.app.sounds.clear();
        let l = run.front.app.light(now);
        if light != Some(l) {
            println!("light: {l:?}");
            light = Some(l);
        }
        std::thread::sleep(std::time::Duration::from_millis(run.wait_ms()));
    }
    Ok(())
}

/// On the unit's own display, ring, backlight and piezo.
#[cfg(target_os = "linux")]
fn unit(dir: std::path::PathBuf) -> std::io::Result<()> {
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
    // Signed in when the credentials are saved, by the setup page.
    let saved = credentials::load(&dir);
    let app = App::new(saved.is_some(), screen_off::load(&screen_off::path(&dir)), 0);
    let mut run = Runner::new(app.with_controls(settings::load(&dir)));
    let spawn = |c| Worker::spawn(spotify::client::Client::new(spotify::client::Endpoints::spotify()), c, dir.clone());
    let mut backend = saved.map(spawn);
    let network = Network { dir: dir.clone() };
    let mut setup = Setup::default();
    // Spotify's logo is put on the unit by hand, never kept in this repository.
    run.logo = load_logo(&dir.join("logo.png"));
    eprintln!("spotify: started");
    let mut light = None;
    while !run.front.app.quit && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms() as i32);
        let now = start.elapsed().as_millis() as u64;
        if pump(&mut run, &mut backend, got, now) {
            fb.show(&run.canvas);
        }
        // The phone's sign-in: the server runs while the screen asks for it.
        if let Some(credentials) = setup.step(&run.front.app, &network, now) {
            run.front.app.signed_in_now(now);
            backend = Some(spawn(credentials));
        }
        if run.setup != setup.view {
            run.setup = setup.view.clone();
            run.last = None;
        }
        // A change in the menu is kept for the next time.
        if let Some(controls) = run.front.app.take_controls_to_save() {
            if let Err(e) = settings::save(&dir, controls) {
                eprintln!("spotify: {}: {e}", settings::FILE);
            }
        }
        let l = run.front.app.light(now);
        if light != Some(l) {
            if let Some(b) = &mut backlight {
                b.set(if l == Light::On { normal } else { 0.0 });
            }
            light = Some(l);
        }
        if let Some(b) = &beeper {
            for sound in run.front.app.sounds.drain(..) {
                if let Some(tone) = tones.of(sound) {
                    b.play(tone);
                }
            }
        }
    }
    eprintln!("spotify: stopping");
    // What is shown stays until the launcher draws over it.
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
        return unit(std::path::PathBuf::from(dir));
    }
    let args: Vec<String> = std::env::args().collect();
    let logo = args.iter().position(|a| a == "--logo").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    simulate(logo, args.iter().any(|a| a == "--setup"), args.iter().any(|a| a == "--simple"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spotify::app::Screen;

    /// Runs the app against the canned answers from `from_ms` to `to_ms`.
    fn run_canned(run: &mut Runner, canned: &mut Canned, inputs: &[(u64, Input)], to_ms: u64) {
        for now in (0..=to_ms).step_by(10) {
            let got: Vec<Input> = inputs.iter().filter(|(at, _)| *at == now).map(|(_, i)| *i).collect();
            let replies = canned.replies(now);
            run.round(got, replies, now);
            canned.take(run.front.app.out.drain(..), now);
        }
    }

    #[test]
    fn the_simulator_reaches_playing_and_a_click_pauses() {
        let mut run = Runner::new(App::new(true, Some(60_000), 0));
        let mut canned = Canned::new();
        run_canned(&mut run, &mut canned, &[(1_000, Input::Down), (1_050, Input::Up)], 2_000);
        assert!(matches!(run.front.app.screen(), Screen::Playing { .. }));
        assert!(!run.front.app.playback().unwrap().is_playing);
        assert!(!canned.playback.is_playing, "the pause reached the canned player");
    }

    /// Answers every request at once with the canned player: a stand-in for the
    /// worker, which the loop reaches through the same trait.
    struct Instant(Canned, Vec<Sent>);

    impl Backend for Instant {
        fn send(&mut self, sent: Sent, _now_ms: u64) {
            self.1.push(sent);
        }
        fn replies(&mut self, now_ms: u64) -> Vec<Reply> {
            std::mem::take(&mut self.1)
                .into_iter()
                .map(|s| Reply { id: s.id, outcome: self.0.answer(s.request, now_ms) })
                .collect()
        }
    }

    #[test]
    fn a_backends_reply_reaches_the_screen() {
        let mut run = Runner::new(App::new(true, Some(60_000), 0));
        let mut backend = Instant(Canned::new(), Vec::new());
        for now in (0..=200).step_by(10) {
            pump(&mut run, &mut backend, Vec::new(), now);
        }
        assert!(matches!(run.front.app.screen(), Screen::Playing { .. }));
    }

    #[test]
    fn no_backend_means_nothing_is_sent_and_nothing_comes_back() {
        let mut none: Option<spotify::worker::Worker> = None;
        none.send(Sent { id: 1, request: Request::Poll }, 0);
        assert!(none.replies(0).is_empty());
    }

    /// A stand-in for Spotify's account host: answers every request with tokens.
    fn fake_accounts() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                use std::io::{Read, Write};
                let mut buf = Vec::new();
                let mut byte = [0u8; 1];
                while !buf.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    buf.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&buf).to_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                let mut body = vec![0u8; length];
                let _ = stream.read_exact(&mut body);
                let json = r#"{"access_token":"A","expires_in":3600,"refresh_token":"R"}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
            }
        });
        base
    }

    struct Fake {
        address: std::cell::Cell<Option<std::net::Ipv4Addr>>,
        starts: std::cell::Cell<usize>,
        taken: std::cell::Cell<bool>,
        accounts: String,
        dir: std::path::PathBuf,
    }

    impl Fake {
        fn new(dir: &std::path::Path) -> Fake {
            Fake {
                address: std::cell::Cell::new(Some(std::net::Ipv4Addr::new(192, 168, 0, 3))),
                starts: std::cell::Cell::new(0),
                taken: std::cell::Cell::new(false),
                accounts: fake_accounts(),
                dir: dir.to_path_buf(),
            }
        }
    }

    impl Launcher for Fake {
        fn address(&self) -> Option<std::net::Ipv4Addr> {
            self.address.get()
        }
        fn start(&self, address: std::net::Ipv4Addr) -> std::io::Result<SetupServer> {
            self.starts.set(self.starts.get() + 1);
            if self.taken.get() {
                return Err(std::io::ErrorKind::AddrInUse.into());
            }
            let client = spotify::client::Client::new(spotify::client::Endpoints {
                api: self.accounts.clone(),
                accounts: self.accounts.clone(),
                require_https: false,
            });
            SetupServer::start(spotify::http::Config {
                bind: "127.0.0.1:0".into(),
                address,
                client,
                dir: self.dir.clone(),
                saved_client_id: None,
                read_timeout: std::time::Duration::from_secs(2),
            })
        }
    }

    fn http(port: u16, raw: &str) -> String {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn setup_starts_with_the_screen_and_stops_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(dir.path());
        let mut app = App::new(false, Some(60_000), 0);
        let mut setup = Setup::default();
        assert!(setup.step(&app, &fake, 0).is_none());
        assert!(matches!(setup.view, Some(draw::SetupView::Qr(_))));
        assert!(setup.step(&app, &fake, 100).is_none());
        assert_eq!(fake.starts.get(), 1, "started once, not every round");
        let port = setup.server.as_ref().unwrap().port();
        app.signed_in_now(200);
        assert!(setup.step(&app, &fake, 300).is_none());
        assert!(setup.server.is_none() && setup.view.is_none());
        let end = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
            assert!(std::time::Instant::now() < end, "the port is still taken");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_signed_in_app_starts_no_server() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(dir.path());
        let app = App::new(true, Some(60_000), 0);
        let mut setup = Setup::default();
        setup.step(&app, &fake, 0);
        assert_eq!(fake.starts.get(), 0);
        assert!(setup.view.is_none());
    }

    #[test]
    fn no_wifi_gives_a_message_and_no_server() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(dir.path());
        fake.address.set(None);
        let app = App::new(false, Some(60_000), 0);
        let mut setup = Setup::default();
        setup.step(&app, &fake, 0);
        assert_eq!(setup.view, Some(draw::SetupView::Message("Connect to Wi-Fi to set up")));
        assert_eq!(fake.starts.get(), 0);
        fake.address.set(Some(std::net::Ipv4Addr::new(10, 0, 0, 7)));
        setup.step(&app, &fake, 100);
        assert_eq!(fake.starts.get(), 0, "not tried again at once");
        setup.step(&app, &fake, RETRY_MS);
        assert_eq!(fake.starts.get(), 1);
        assert!(matches!(setup.view, Some(draw::SetupView::Qr(_))));
    }

    #[test]
    fn a_taken_port_gives_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(dir.path());
        fake.taken.set(true);
        let app = App::new(false, Some(60_000), 0);
        let mut setup = Setup::default();
        setup.step(&app, &fake, 0);
        assert_eq!(setup.view, Some(draw::SetupView::Message("Can't start setup. Port 8480 is in use.")));
        assert!(setup.server.is_none());
    }

    #[test]
    fn a_finished_sign_in_signs_the_app_in() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new(dir.path());
        let mut app = App::new(false, Some(60_000), 0);
        let mut setup = Setup::default();
        setup.step(&app, &fake, 0);
        let server = setup.server.as_ref().unwrap();
        let (port, url) = (server.port(), server.url());
        let k = url.rsplit("k=").next().unwrap();
        let form = format!("k={k}&client_id=0123456789abcdef0123456789abcdef");
        let start = http(port, &format!("POST /start HTTP/1.1\r\nContent-Length: {}\r\n\r\n{form}", form.len()));
        let location = start.lines().find_map(|l| l.strip_prefix("Location: ")).expect("a redirect");
        let state = location.rsplit("state=").next().unwrap().to_string();
        let done = http(port, &format!("GET /callback?code=CODE&state={state} HTTP/1.1\r\n\r\n"));
        assert!(done.starts_with("HTTP/1.1 200"), "{done}");
        let credentials = setup.step(&app, &fake, 100).expect("the sign-in finished");
        assert_eq!(credentials.refresh_token, "R");
        app.signed_in_now(100);
        app.tick(100);
        assert_eq!(app.screen(), spotify::app::Screen::Starting);
        assert!(setup.server.is_none());
    }

    #[test]
    fn a_long_hold_quits() {
        let mut run = Runner::new(App::new(false, Some(60_000), 0));
        let mut canned = Canned::new();
        run_canned(&mut run, &mut canned, &[(0, Input::Down)], 3_100);
        assert!(run.front.app.quit);
    }
}

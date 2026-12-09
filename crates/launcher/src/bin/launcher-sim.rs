//! The launcher in a browser, in place of the unit's display: the mouse
//! wheel or the arrow keys turn the ring, a mouse button or the space bar
//! is the click.
//!
//!     cargo run -p launcher --bin launcher-sim -- [--apps DIR]
//!         [--state FILE] [--listen 127.0.0.1:8480]
//!         [--catalog DIR [--trust PUBKEYFILE]]
//!
//! then open http://127.0.0.1:8480. The apps come from --apps (by default
//! the examples in crates/launcher/sim-apps). Their programs are the
//! unit's, so an app started here is a stand-in: its name, and a long hold
//! to quit back to the list, as a real app does. Like the unit, it starts
//! the app last used; the state is kept in --state (by default in the
//! system's temporary folder).
//!
//! Wi-Fi is make-believe: Home (saved by Nest, the unit on it), Cafe
//! (open), Venue (password `letmein123`) and Neighbour (out of range), its
//! saved networks kept in the system's temporary folder.
//!
//! Get apps fetches the published catalog, or with --catalog reads
//! `catalog.json`, `catalog.sig` and the packages from a folder, trusting
//! the --trust key besides the built-in ones. It installs into --apps:
//! give it a copy, not the repository's sim-apps.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime};

use launcher::catalog::Catalog;
use launcher::getapps::{self, Fetch, Folder, Https, Paths, Worker};
use launcher::home::{Action, Home, Outcome};
use launcher::package::keys;
use launcher::package::store::Layout;
use launcher::state::State;
use launcher::wifi::{self, Fake, Network, Security, Timing};
use launcher::Launcher;
use nest_ui::canvas::{Canvas, Weight, FACE};
use nest_ui::input::{Button, Event, Input};
use nest_ui::look::{exit_arc, exit_progress, BG, C, DIM, FG};
use nest_ui::sim::Server;

struct Args {
    apps: PathBuf,
    state: PathBuf,
    listen: String,
    catalog: Option<PathBuf>,
    trust: Vec<String>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        apps: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("sim-apps"),
        state: std::env::temp_dir().join("launcher-sim-state.json"),
        listen: "127.0.0.1:8480".into(),
        catalog: None,
        trust: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--apps" => a.apps = value()?.into(),
            "--state" => a.state = value()?.into(),
            "--listen" => a.listen = value()?,
            "--catalog" => a.catalog = Some(value()?.into()),
            "--trust" => a.trust.push(value()?),
            s => {
                return Err(format!(
                    "unknown option {s}; usage: launcher-sim [--apps DIR] [--state FILE] [--listen ADDR] \
                     [--catalog DIR [--trust PUBKEYFILE]]"
                ))
            }
        }
    }
    Ok(a)
}

/// The built-in trusted keys, then those in the `--trust` files.
fn trusted(files: &[String]) -> Result<Vec<ed25519_dalek::VerifyingKey>, String> {
    let mut trusted = keys::trusted();
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        trusted.push(keys::verifying_key(&text).map_err(|e| format!("{file}: {e}"))?);
    }
    Ok(trusted)
}

/// When the apps last changed: the time of `.changed`, if it is there.
fn changed_at(layout: &Layout) -> Option<SystemTime> {
    std::fs::metadata(layout.changed()).and_then(|m| m.modified()).ok()
}

/// An app as the simulator runs it: its name until a long hold quits it.
struct StandIn {
    index: usize,
    name: String,
    started: Instant,
    button: Button,
    held_at: Option<u64>,
}

impl StandIn {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Takes an input; whether it quit.
    fn input(&mut self, input: Input) -> bool {
        let t = self.now_ms();
        let events = match input {
            Input::Turn(_) => vec![],
            Input::Down => self.button.down(t),
            Input::Up => self.button.up(t),
        };
        events.into_iter().any(|ev| self.event(ev, t))
    }

    fn event(&mut self, ev: Event, t: u64) -> bool {
        match ev {
            Event::Hold => self.held_at = Some(t),
            Event::Up => self.held_at = None,
            Event::LongHold => return true,
            _ => {}
        }
        false
    }

    /// Time passing; whether it quit.
    fn tick(&mut self) -> bool {
        let t = self.now_ms();
        self.button.tick(t).is_some_and(|ev| self.event(ev, t))
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.clear(BG);
        canvas.text_centred(C, 200.0, &self.name, 44.0, Weight::Bold, 360.0, FG);
        canvas.text_centred(C, 258.0, "runs here on the unit", 22.0, Weight::Regular, 340.0, DIM);
        match self.held_at {
            Some(at) => exit_arc(canvas, exit_progress(at, self.now_ms()), "Keep holding to exit"),
            None => canvas.text_centred(C, 400.0, "Hold to go back to the apps", 19.0, Weight::Regular, 300.0, DIM),
        }
        canvas.mask_round();
    }
}

fn start(launcher: &mut Launcher, index: usize) -> StandIn {
    launcher.home.starting(index);
    let name = launcher.home.catalog.apps[index].name.clone();
    StandIn { index, name, started: Instant::now(), button: Button::default(), held_at: None }
}

/// The make-believe Wi-Fi: networks to try the page on.
fn wifi_worker() -> std::io::Result<wifi::Worker> {
    let dir = std::env::temp_dir().join("launcher-sim-wifi");
    std::fs::create_dir_all(&dir)?;
    // Home is saved by Nest, as on a unit set up by Nest's own screen.
    std::fs::write(
        dir.join(wifi::NEST_FILE),
        "[service_home]\nType = wifi\nSSID = 486f6d65\nSecurity = psk\nPassphrase = homepass1\n",
    )?;
    let net = |name: &str, security, strength, connected| Network {
        ssid: name.into(),
        name: name.into(),
        security,
        strength,
        saved: false,
        connected,
    };
    let mut fake = Fake::new(
        &dir,
        vec![
            (net("Home", Security::Psk, 75, true), Some("homepass1".into())),
            (net("Cafe", Security::Open, 55, false), None),
            (net("Venue", Security::Psk, 30, false), Some("letmein123".into())),
            (net("Neighbour", Security::Psk, 0, false), Some("neighbour1".into())),
        ],
    );
    // A couple of seconds of Connecting…
    fake.polls = 4;
    let worker = wifi::Worker::spawn(Box::new(fake), dir, Timing::default());
    // So that Settings names the network before the page is opened.
    worker.send(wifi::Command::Scan);
    Ok(worker)
}

fn run(a: Args) -> std::io::Result<()> {
    let mut server = Server::bind(&a.listen)?;
    println!("open http://{}", a.listen);
    let catalog = Catalog::load(&a.apps, &a.apps.join(".programs"), false);
    for (id, why) in &catalog.skipped {
        println!("{}: not an app: {why}", a.apps.join(id).display());
    }
    let state = State::load(&a.state);
    let boot = state.boot_app(catalog.apps.iter().map(|x| x.id.as_str()));
    let mut launcher = Launcher::new(Home::new(catalog, state, 0));
    launcher.home.info =
        vec![("Launcher".into(), env!("CARGO_PKG_VERSION").into()), ("Apps".into(), a.apps.display().to_string())];
    let mut app = boot.and_then(|id| launcher.home.catalog.index_of(&id)).map(|i| start(&mut launcher, i));
    let mut canvas = Canvas::new(FACE);

    let layout = Layout { apps: a.apps.clone(), programs: a.apps.join(".programs") };
    let paths = Paths::of(&layout);
    let trusted = trusted(&a.trust).map_err(std::io::Error::other)?;
    launcher.home.shelf.published = getapps::kept(&paths, &trusted);
    let fetch: Box<dyn Fetch + Send> = match &a.catalog {
        Some(folder) => Box::new(Folder(folder.clone())),
        None => Box::new(Https),
    };
    let worker = Worker::spawn(fetch, paths, layout.clone(), trusted, SystemTime::now);
    let wifi = wifi_worker()?;
    let mut changed = changed_at(&layout);
    let mut rechecked = Instant::now();
    loop {
        while let Some(report) = worker.try_recv() {
            launcher.report(report);
        }
        while let Some(report) = wifi.try_recv() {
            launcher.wifi_report(report);
        }
        if let Some(command) = launcher.due_fetch() {
            worker.send(command);
        }
        if rechecked.elapsed() >= Duration::from_secs(1) {
            rechecked = Instant::now();
            let now = changed_at(&layout);
            if now != changed {
                changed = now;
                launcher.reload(Catalog::load(&a.apps, &layout.programs, false));
            }
        }
        let inputs = server.poll();
        if let Some(s) = &mut app {
            let quit = inputs.into_iter().any(|i| s.input(i)) || s.tick();
            if quit {
                let ran = s.now_ms();
                let t = launcher.now_ms();
                launcher.home.returned(s.index, ran, Outcome::Quit, t);
                launcher.redraw();
                app = None;
            } else {
                s.draw(&mut canvas);
                server.show(&canvas);
            }
        } else {
            for input in inputs {
                launcher.input(input);
            }
            match launcher.take_action() {
                Some(Action::Launch(i)) => {
                    app = Some(start(&mut launcher, i));
                    continue;
                }
                Some(Action::Work(command)) => worker.send(command),
                Some(Action::Wifi(command)) => wifi.send(command),
                None => {}
            }
            if launcher.step() {
                server.show(&launcher.canvas);
            }
            launcher.take_sounds();
        }
        if launcher.home.take_save() {
            if let Err(e) = launcher.home.state.save(&a.state) {
                eprintln!("{}: {e}", a.state.display());
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

//! The launcher in a browser, in place of the unit's display: the mouse
//! wheel or the arrow keys turn the ring, a mouse button or the space bar
//! is the click.
//!
//!     cargo run -p launcher --bin launcher-sim -- [--apps DIR]
//!         [--state FILE] [--listen 127.0.0.1:8480]
//!
//! then open http://127.0.0.1:8480. The apps come from --apps (by default
//! the examples in crates/launcher/sim-apps). Their programs are the
//! unit's, so an app started here is a stand-in: its name, and a long hold
//! to quit back to the list, as a real app does. Like the unit, it starts
//! the app last used; the state is kept in --state (by default in the
//! system's temporary folder).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use launcher::catalog::Catalog;
use launcher::home::{Action, Home, Outcome};
use launcher::state::State;
use launcher::Launcher;
use nest_ui::canvas::{Canvas, Weight, FACE};
use nest_ui::input::{Button, Event, Input};
use nest_ui::look::{exit_arc, exit_progress, BG, C, DIM, FG};
use nest_ui::sim::Server;

struct Args {
    apps: PathBuf,
    state: PathBuf,
    listen: String,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        apps: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("sim-apps"),
        state: std::env::temp_dir().join("launcher-sim-state.json"),
        listen: "127.0.0.1:8480".into(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--apps" => a.apps = value()?.into(),
            "--state" => a.state = value()?.into(),
            "--listen" => a.listen = value()?,
            s => {
                return Err(format!(
                    "unknown option {s}; usage: launcher-sim [--apps DIR] [--state FILE] [--listen ADDR]"
                ))
            }
        }
    }
    Ok(a)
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
    loop {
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
            if let Some(Action::Launch(i)) = launcher.take_action() {
                app = Some(start(&mut launcher, i));
                continue;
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

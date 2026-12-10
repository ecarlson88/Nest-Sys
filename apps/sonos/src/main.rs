//! The Sonos app (apps/sonos/DESIGN.md). In a browser:
//!
//!     cargo run -p sonos
//!
//! then open http://127.0.0.1:8480. In a browser it runs against a made-up
//! household of three rooms on this computer (`sonos::fake`), through the
//! same network thread a unit uses; `-- --real` looks for the speakers on
//! this computer's network instead. On a unit, the launcher runs it.

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use sonos::app::{App, Light};
use sonos::net::Sent;
use sonos::settings::{self, Settings};
use sonos::worker::{Config, Worker};
use sonos::{draw, fake};
use std::net::Ipv4Addr;
use std::path::PathBuf;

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

/// The app with its network thread and its folder, run the same way in a
/// browser and on a unit.
struct Runner {
    front: Front,
    worker: Worker,
    canvas: Canvas,
    last: Option<draw::Shown>,
    dir: Option<PathBuf>,
}

impl Runner {
    fn new(app: App, worker: Worker, dir: Option<PathBuf>) -> Runner {
        Runner { front: Front { app, button: Button::default() }, worker, canvas: Canvas::new(FACE), last: None, dir }
    }

    /// One round: true if the screen needs showing again.
    fn round(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool {
        for reply in self.worker.replies() {
            self.front.app.reply(reply, now_ms);
        }
        self.front.step(inputs, now_ms);
        for sent in self.front.app.out.drain(..) {
            self.worker.send(Sent { ..sent });
        }
        if let Some(s) = self.front.app.take_settings_to_save() {
            if let Some(dir) = &self.dir {
                if let Err(e) = settings::save(dir, &s) {
                    eprintln!("sonos: {}: {e}", settings::FILE);
                }
            }
        }
        let app = &self.front.app;
        if app.light(now_ms) == Light::Off {
            return false;
        }
        let now = draw::shown(app, now_ms);
        let draw = self.last.as_ref() != Some(&now) || app.held_ms.is_some();
        if draw {
            draw::draw(app, &mut self.canvas, now_ms);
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

/// In a browser, on any computer.
fn simulate(real: bool) -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let (worker, settings) = if real {
        (Worker::spawn(Config::default()), Settings::default())
    } else {
        let house = fake::Household::start(&["Living Room", "Kitchen", "Office"])?;
        house.room(2).radio = true;
        let port = house.rooms[0].0.port();
        // The household lives as long as the simulator.
        std::mem::forget(house);
        let settings = Settings { hosts: vec![Ipv4Addr::LOCALHOST], ..Settings::default() };
        (Worker::spawn(Config { port, ssdp: false, sweep: false }), settings)
    };
    let start = std::time::Instant::now();
    let mut run = Runner::new(App::new(settings, Some(60_000), 0), worker, None);
    while !run.front.app.quit {
        let now = start.elapsed().as_millis() as u64;
        if run.round(server.poll(), now) {
            server.show(&run.canvas);
        }
        run.front.app.sounds.clear();
        std::thread::sleep(std::time::Duration::from_millis(run.wait_ms()));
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
    let app = App::new(settings::load(&dir), screen_off_ms, 0);
    let mut run = Runner::new(app, Worker::spawn(Config::default()), Some(dir));
    eprintln!("sonos: started");
    let mut light = None;
    while !run.front.app.quit && !stop.load(Ordering::SeqCst) {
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
        if let Some(b) = &beeper {
            for sound in run.front.app.sounds.drain(..) {
                if let Some(tone) = tones.of(sound) {
                    b.play(tone);
                }
            }
        } else {
            run.front.app.sounds.clear();
        }
    }
    eprintln!("sonos: stopping");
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
    simulate(std::env::args().any(|a| a == "--real"))
}

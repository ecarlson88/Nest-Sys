//! The Macropad app (apps/macropad/DESIGN.md). In a browser:
//!
//!     cargo run -p macropad
//!
//! then open http://127.0.0.1:8480: the reports print instead of going to a
//! computer, and the drive is a file in the system's temporary folder. On a
//! unit, the launcher runs it.

use macropad::app::{App, Cue, Flash, Screen, Usb};
use macropad::drive::Store;
use macropad::hid::{Hid, Port};
use macropad::usb::{self, Ask, Note, Paths, Setup};
use macropad::{draw, settings};
use nest_ui::canvas::{Canvas, FACE};
use nest_ui::input::{Button, Event, Input};
use nest_ui::look::Motion;
use nest_ui::Sound;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// What a frame shows that can change with time, to draw only when it does.
#[derive(PartialEq)]
struct Shown {
    screen: Screen,
    profile: usize,
    profiles: usize,
    usb: Usb,
    connected: bool,
    message: Option<String>,
    flash: Option<Flash>,
    dial: i32,
    button: bool,
}

fn shown(app: &App) -> Shown {
    Shown {
        screen: app.screen,
        profile: app.profile,
        profiles: app.profiles.len(),
        usb: app.usb.clone(),
        connected: app.connected,
        message: app.message.as_ref().map(|(m, _)| m.clone()),
        flash: app.flash.as_ref().map(|(f, _)| f.clone()),
        dial: app.dial_tenths,
        button: app.button_down,
    }
}

/// The app with the ring, its USB thread and its HID writer, run the same
/// way in a browser and on a unit.
struct Runner {
    app: App,
    button: Button,
    motion: Motion,
    canvas: Canvas,
    saver: settings::Saver,
    hid: Hid,
    notes: Receiver<Note>,
    asks: Sender<Ask>,
    last: Option<Shown>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Round {
    draw: bool,
    awake: bool,
    sounds: Vec<Sound>,
}

impl Runner {
    fn new(dir: PathBuf, paths: Paths, setup: Option<Setup>, port: impl Port, now_ms: u64) -> Runner {
        let off = nest_ui::env::screen_off_from_env().map(|s| s * 1000);
        let app = App::new(settings::load(&dir), off, now_ms);
        let (tx, notes) = channel();
        let asks = usb::spawn(paths, setup, tx);
        Runner {
            app,
            button: Button::default(),
            motion: Motion::new(),
            canvas: Canvas::new(FACE),
            saver: settings::Saver::spawn(dir),
            hid: Hid::spawn(port),
            notes,
            asks,
            last: None,
        }
    }

    fn round(&mut self, inputs: Vec<Input>, now_ms: u64) -> Round {
        let app = &mut self.app;
        for note in self.notes.try_iter() {
            match note {
                Note::Macros(loaded, problem) => {
                    app.set_macros(loaded);
                    if let Some(p) = problem {
                        app.say(p, now_ms);
                    }
                }
                Note::Gadget(Ok(())) => app.set_usb(Usb::Up),
                Note::Gadget(Err(why)) => {
                    eprintln!("macropad: {why}");
                    app.set_usb(Usb::Failed(why));
                }
                Note::Connected(c) => {
                    eprintln!("macropad: {}", if c { "connected" } else { "not connected" });
                    app.set_connected(c);
                }
                Note::Loaded(loaded) => {
                    let summary = loaded.summary();
                    eprintln!("macropad: {summary}");
                    app.set_macros(loaded);
                    app.say(summary, now_ms);
                }
                Note::Problem(why) => {
                    eprintln!("macropad: {why}");
                    app.say(why, now_ms);
                }
            }
        }
        if self.hid.take_dropped() {
            app.say("The computer was not taking keys; what was waiting was dropped", now_ms);
        }
        let mut events = Vec::new();
        for input in inputs {
            match input {
                Input::Turn(n) => events.push(Event::Turn(n)),
                Input::Down => events.extend(self.button.down(now_ms)),
                Input::Up => events.extend(self.button.up(now_ms)),
            }
        }
        events.extend(self.button.tick(now_ms));
        let any = !events.is_empty();
        for ev in events {
            app.handle(ev, now_ms);
        }
        app.tick(now_ms);
        if let Some(s) = app.save.take() {
            self.saver.keep(s);
        }
        let mut sounds = Vec::new();
        for cue in app.out.drain(..) {
            match cue {
                Cue::Sound(s) => sounds.push(s),
                Cue::Hid(job) => self.hid.send(job),
                Cue::Reload => {
                    let _ = self.asks.send(Ask::Reload);
                }
            }
        }
        let awake = app.awake(now_ms);
        let now = shown(app);
        let changed = self.last.as_ref() != Some(&now);
        let draw = awake && (any || changed || self.motion.moving || app.held_ms.is_some());
        if draw {
            draw::draw(app, &mut self.canvas, &mut self.motion, now_ms);
        }
        self.last = Some(now);
        Round { draw, awake, sounds }
    }

    fn wait_ms(&self) -> i32 {
        if self.app.held_ms.is_some() || self.motion.moving {
            8
        } else {
            30
        }
    }

    /// Lets go of everything at the computer, waiting at most a moment.
    fn finish(self) {
        drop(self.saver);
        self.hid.finish(Duration::from_millis(500));
    }
}

/// In a browser, on any computer: the drive's files stand in for the
/// gadget's, and the computer is always connected.
fn simulate() -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let dir = std::env::temp_dir().join("macropad-sim");
    std::fs::create_dir_all(&dir)?;
    let paths = Paths {
        store: Store { dir: dir.clone(), image: dir.join("drive.img") },
        lun: dir.join("lun"),
        udc_state: dir.join("state"),
    };
    std::fs::write(&paths.udc_state, "configured\n")?;
    std::fs::write(&paths.lun, format!("{}\n", paths.store.image.display()))?;
    println!("the drive is {}; empty {} to eject it", paths.store.image.display(), paths.lun.display());
    let start = std::time::Instant::now();
    let mut run = Runner::new(dir, paths, None, macropad::hid::Print, 0);
    while !run.app.quit {
        let now = start.elapsed().as_millis() as u64;
        let round = run.round(server.poll(), now);
        if round.draw {
            server.show(&run.canvas);
        }
        std::thread::sleep(Duration::from_millis(run.wait_ms() as u64));
    }
    run.finish();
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

/// Where the drive's image is kept: scratch has room, and its cleanup
/// skips dot-names.
#[cfg(target_os = "linux")]
const IMAGE: &str = "/media/scratch/.macropad/drive.img";

/// On the unit's own display, ring, backlight, piezo and USB.
#[cfg(target_os = "linux")]
fn unit(dir: PathBuf) -> std::io::Result<()> {
    use macropad::gadget;
    use nest_ui::device::{stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tones};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    let stop = stop_flag();
    let normal = launcher_level().unwrap_or(0.7);
    let mut backlight = Backlight::open();
    let mut fb = Framebuffer::open(Path::new("/dev/fb0"))?;
    let _console = Console::graphics();
    let mut inputs = Inputs::open(Path::new("/dev/input"))?;
    let (beeper, tones) = (Beeper::open(), Tones::from_env());
    // The module is packed beside the program.
    let module = std::env::current_exe()?.with_file_name("usb_f_hid.ko");
    let setup: Setup = Box::new(move |image| gadget::set_up(&module, image).map_err(|f| f.message()));
    let paths = Paths {
        store: Store { dir: dir.clone(), image: PathBuf::from(IMAGE) },
        lun: gadget::lun(),
        udc_state: gadget::udc_state(),
    };
    let start = std::time::Instant::now();
    let mut run = Runner::new(dir, paths, Some(setup), macropad::hid::Device::new(gadget::HIDG), 0);
    eprintln!("macropad: started on {}", run.app.mode.label());
    let mut lit = None;
    while !run.app.quit && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms());
        let now = start.elapsed().as_millis() as u64;
        let round = run.round(got, now);
        if lit != Some(round.awake) {
            if let Some(b) = &mut backlight {
                b.set(if round.awake { normal } else { 0.0 });
            }
            lit = Some(round.awake);
        }
        if round.draw {
            fb.show(&run.canvas);
        }
        if let Some(b) = &beeper {
            for sound in round.sounds {
                if let Some(tone) = tones.of(sound) {
                    b.play(tone);
                }
            }
        }
    }
    eprintln!("macropad: stopping");
    run.finish();
    fb.keep_shown();
    Ok(())
}

fn main() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("NEST_APP_DIR") {
        return unit(PathBuf::from(dir));
    }
    simulate()
}

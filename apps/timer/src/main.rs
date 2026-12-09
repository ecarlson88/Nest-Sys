//! The Timer app (apps/timer/DESIGN.md). In a browser:
//!
//!     cargo run -p timer -- --fast
//!
//! then open http://127.0.0.1:8480 (`--fast`: a timer's minute lasts a
//! second). `TZ` and `NEST_SCREEN_OFF` are read as the launcher sets them.
//! On a unit, the launcher runs it.

use nest_ui::canvas::{Canvas, FACE};
use nest_ui::clock::{is_set, Local, Zone};
use nest_ui::input::{Button, Event, Input};
use nest_ui::look::Motion;
use nest_ui::Sound;
use std::path::PathBuf;
use std::time::SystemTime;
use timer::app::{App, Cue, Light, Screen};
use timer::chime::{Chimer, Note};
use timer::{draw, settings};

/// The ring, the click and time made into events for the app.
struct Front {
    app: App,
    button: Button,
}

impl Front {
    /// One round; true if there was input.
    fn step(&mut self, inputs: Vec<Input>, now_ms: u64, local: Option<Local>) -> bool {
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
        self.app.tick(now_ms, local);
        any
    }
}

/// The local time now, or None while the clock is not set.
fn local_now(zone: &Zone) -> Option<Local> {
    let utc_s = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() as i64;
    is_set(utc_s).then(|| zone.local(utc_s))
}

/// What a frame shows that changes with time, to draw only when it moves.
#[derive(PartialEq)]
struct Shown {
    screen: Screen,
    face: bool,
    alerts: usize,
    paused: bool,
    /// The second a timer or an alert shows.
    second: u64,
    /// The minute the clock shows.
    minute: Option<(u8, u8)>,
}

fn shown(app: &App, local: Option<Local>, now_ms: u64) -> Shown {
    let second = match app.alerts.front() {
        Some((_, since)) => now_ms.saturating_sub(*since) / 1000,
        None => app.timer.map_or(0, |t| t.left_ms(now_ms).div_ceil(1000)),
    };
    Shown {
        screen: app.screen,
        face: app.face,
        alerts: app.alerts.len(),
        paused: app.timer.is_some_and(|t| t.is_paused()),
        second,
        minute: local.map(|l| (l.hour, l.minute)),
    }
}

/// What one round of the loop asks of the screen and the speaker.
struct Round {
    draw: bool,
    light: Light,
    notes: Vec<Note>,
    sounds: Vec<Sound>,
}

/// The app, its settings and its chime, run the same way in a browser and
/// on a unit.
struct Runner {
    front: Front,
    zone: Zone,
    motion: Motion,
    chimer: Chimer,
    canvas: Canvas,
    saver: settings::Saver,
    last: Option<Shown>,
}

impl Runner {
    fn new(dir: PathBuf, now_ms: u64) -> Runner {
        let face_after_s = nest_ui::env::screen_off_from_env().unwrap_or(nest_ui::env::SCREEN_OFF_DEFAULT_S);
        let app = App::new(settings::load(&dir), face_after_s * 1000, now_ms);
        let front = Front { app, button: Button::default() };
        let saver = settings::Saver::spawn(dir);
        Runner {
            front,
            zone: nest_ui::env::zone_from_env(),
            motion: Motion::new(),
            chimer: Chimer::default(),
            canvas: Canvas::new(FACE),
            saver,
            last: None,
        }
    }

    fn round(&mut self, inputs: Vec<Input>, now_ms: u64) -> Round {
        let local = local_now(&self.zone);
        let any = self.front.step(inputs, now_ms, local);
        let app = &mut self.front.app;
        if std::mem::take(&mut app.save) {
            self.saver.keep(app.settings.clone());
        }
        let mut sounds = Vec::new();
        for cue in app.out.drain(..) {
            match cue {
                Cue::Sound(s) => sounds.push(s),
                Cue::Chime => self.chimer.start(now_ms),
            }
        }
        let notes = self.chimer.due(now_ms).into_iter().collect();
        let now = shown(app, local, now_ms);
        let changed = self.last.as_ref() != Some(&now);
        let draw = any || changed || self.motion.moving || app.held_ms.is_some();
        if draw {
            draw::draw(app, local, &mut self.canvas, &mut self.motion, now_ms);
        }
        self.last = Some(now);
        Round { draw, light: app.light(now_ms), notes, sounds }
    }

    /// How long the loop may wait for input before the next round.
    fn wait_ms(&self) -> i32 {
        if self.front.app.held_ms.is_some() || self.chimer.busy() || self.motion.moving {
            8
        } else {
            30
        }
    }
}

/// In a browser, on any computer.
fn simulate(fast: bool) -> std::io::Result<()> {
    let mut server = nest_ui::sim::Server::bind("127.0.0.1:8480")?;
    println!("open http://127.0.0.1:8480");
    let dir = std::env::temp_dir().join("timer-sim");
    std::fs::create_dir_all(&dir)?;
    let start = std::time::Instant::now();
    let mut run = Runner::new(dir, 0);
    if fast {
        run.front.app.minute_ms = 1_000;
    }
    let mut light = None;
    while !run.front.app.quit {
        let now = start.elapsed().as_millis() as u64;
        let round = run.round(server.poll(), now);
        if round.draw {
            server.show(&run.canvas);
        }
        if light != Some(round.light) {
            println!("light: {:?}", round.light);
            light = Some(round.light);
        }
        for note in round.notes {
            println!("chime: {} Hz", note.hz);
        }
        std::thread::sleep(std::time::Duration::from_millis(run.wait_ms() as u64));
    }
    Ok(())
}

/// The backlight's level as the launcher left it, as a fraction of full:
/// the first backlight there is, as device::Backlight picks it.
#[cfg(target_os = "linux")]
fn launcher_level() -> Option<f32> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).min()?;
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok()?.trim().parse::<f32>().ok();
    let (now, max) = (read("brightness")?, read("max_brightness")?);
    (max > 0.0 && now > 0.0).then(|| (now / max).min(1.0))
}

/// The clock face's level: low, but readable at a glance.
#[cfg(target_os = "linux")]
const DIM_LEVEL: f32 = 0.10;

/// On the unit's own display, ring, backlight and piezo.
#[cfg(target_os = "linux")]
fn unit(dir: PathBuf) -> std::io::Result<()> {
    use nest_ui::device::{stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tone, Tones};
    use std::path::Path;
    use std::sync::atomic::Ordering;

    // SIGTERM: the launcher is stopping; it waits 3 s.
    let stop = stop_flag();
    let normal = launcher_level().unwrap_or(0.7);
    let mut backlight = Backlight::open();
    let mut fb = Framebuffer::open(Path::new("/dev/fb0"))?;
    let _console = Console::graphics();
    let mut inputs = Inputs::open(Path::new("/dev/input"))?;
    let (beeper, tones) = (Beeper::open(), Tones::from_env());
    let start = std::time::Instant::now();
    let mut run = Runner::new(dir, 0);
    eprintln!("timer: started; face after {} s", run.front.app.face_after_ms / 1000);
    let mut light = None;
    while !run.front.app.quit && !stop.load(Ordering::SeqCst) {
        let got = inputs.wait(run.wait_ms());
        let now = start.elapsed().as_millis() as u64;
        let round = run.round(got, now);
        if light != Some(round.light) {
            let level = match round.light {
                Light::Normal => normal,
                Light::Dim => DIM_LEVEL.min(normal),
            };
            if let Some(b) = &mut backlight {
                b.set(level);
            }
            light = Some(round.light);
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
            for note in round.notes {
                b.play(Tone { hz: note.hz, ms: note.ms });
            }
        }
    }
    eprintln!("timer: stopping");
    // What is shown stays until the launcher draws over it.
    fb.keep_shown();
    Ok(())
}

fn main() -> std::io::Result<()> {
    // The launcher says where the app's folder is; only it does.
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("NEST_APP_DIR") {
        return unit(PathBuf::from(dir));
    }
    simulate(std::env::args().any(|a| a == "--fast"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use timer::settings::Settings;

    #[test]
    fn a_long_hold_quits_from_the_face() {
        let mut f = Front { app: App::new(Settings::default(), 30_000, 0), button: Button::default() };
        f.step(vec![], 30_000, None);
        assert!(f.app.face);
        f.step(vec![Input::Down], 31_000, None);
        f.step(vec![], 31_700, None);
        f.step(vec![], 34_000, None);
        assert!(f.app.quit);
    }
}

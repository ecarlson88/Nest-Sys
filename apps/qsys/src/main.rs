//! The Q-SYS app: the unit's own screen and ring when the launcher runs it
//! (NEST_APP_DIR set), else the simulator, in a browser.
//!
//! On the unit:
//!
//!     qsys [CORE_HOST] [--config DIR/config.json]
//!         [--port 1710] [--user U --password P] [--prefix NEST_]
//!         [--settings DIR/settings.json]
//!         [--fb /dev/fb0] [--input /dev/input] [--no-backlight]
//!     qsys --diag [--fb /dev/fb0] [--input /dev/input]
//!
//! DIR is the app's folder, NEST_APP_DIR (/media/data/apps/qsys when
//! --diag is run by hand). A long hold on the Controls list quits back to
//! the launcher's list.
//!
//! --no-backlight leaves the backlight alone, for running it by hand while
//! nlclient keeps the display lit at its own brightness.
//!
//! With no Core's address given, Cores are looked for on the network and
//! chosen on the screen (qsys::link). An address and the rest come from
//! the config file, a JSON
//! object {"core": "192.168.1.20", "port": 1710, "user": "...",
//! "password": "...", "prefix": "NEST_"}; options given override it. It
//! runs until SIGTERM or SIGINT, then puts back what the display showed.
//!
//! The piezo's sounds for the ring (a tick a step, a click, a turn against
//! an end) can be tuned there too, each as [pitch in Hz, length in ms], or
//! [0, 0] or null for none: {"sounds": {"tick": [70, 10], "click": null,
//! "end": [90, 12]}} (those are the defaults). --diag ticks with them.
//!
//! --diag needs no Core: it prints what the framebuffer, backlight and
//! input devices report, shows a test pattern through the same panel path
//! as the screen (qsys::diag) and times it, then logs and counts every
//! turn of the ring and press of the click until stopped.
//!
//! The simulator, against a Core or Designer's emulation, or looking for
//! one on the network: the mouse wheel or the arrow keys turn the ring, a
//! mouse button or the space bar is the click.
//!
//!     cargo run -p qsys -- [CORE_HOST] [--port 1710]
//!         [--user U --password P] [--prefix NEST_] [--listen 127.0.0.1:8480]
//!         [--settings qsys-settings.json]
//!
//! then open http://127.0.0.1:8480. Settings chosen on the screen are kept
//! in the --settings file. When the Core goes away (Designer leaving
//! emulation, say), it shows "Connecting…" and tries again every two
//! seconds, discovering the design afresh when it is back.

use std::process::ExitCode;

#[cfg(target_os = "linux")]
mod unit {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    use std::time::Instant;

    use qsys::canvas::{Canvas, FACE};
    use qsys::device::{
        describe, describe_backlights, stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tone, Tones,
    };
    use qsys::diag::Diag;
    use qsys::input::{Button, Event};
    use qsys::runner::{Config, Input, Runner};
    use serde_json::Value;

    /// The app's folder on the unit, for --diag run by hand.
    const DATA: &str = "/media/data/apps/qsys";

    /// The folder of the config and Settings files: the app's, from
    /// NEST_APP_DIR (`app_dir`), else DATA.
    pub fn data_dir(app_dir: Option<&str>) -> String {
        app_dir.filter(|d| !d.is_empty()).unwrap_or(DATA).trim_end_matches('/').to_owned()
    }

    pub struct Args {
        config: Config,
        fb: PathBuf,
        input: PathBuf,
        diag: bool,
        /// Whether to drive the backlight (the launcher's brightness, dimming at
        /// home, screen off).
        backlight: bool,
        /// The piezo's sounds.
        tones: Tones,
    }

    /// The config file's fields into config, where the command line has
    /// not set them.
    fn read_config(path: &str, config: &mut Config, tones: &mut Tones) -> Result<(), String> {
        let text = match std::fs::read(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{path}: {e}")),
        };
        let v: Value = serde_json::from_slice(&text).map_err(|e| format!("{path}: {e}"))?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        // A mistyped address is not a wish to look for a Core.
        if let Some(core) = v.get("core") {
            match core.as_str().map(str::trim) {
                Some(core) if !core.is_empty() => config.host = core.to_owned(),
                _ => return Err(format!("{path}: core: expected an address, or leave it out to look for Cores")),
            }
        }
        if let Some(port) = v.get("port").and_then(Value::as_u64) {
            config.port = u16::try_from(port).map_err(|_| format!("{path}: port {port}"))?;
        }
        if let Some(user) = s("user") {
            config.user = Some(user);
        }
        if let Some(password) = s("password") {
            config.password = password;
        }
        if let Some(prefix) = s("prefix") {
            config.prefix = prefix;
        }
        if let Some(sounds) = v.get("sounds") {
            for (name, tone) in [("tick", &mut tones.tick), ("click", &mut tones.click), ("end", &mut tones.end)] {
                let Some(pair) = sounds.get(name) else { continue };
                let (hz, ms) = (pair.get(0).and_then(Value::as_i64), pair.get(1).and_then(Value::as_u64));
                *tone = match (hz, ms) {
                    _ if pair.is_null() => None,
                    (Some(0), _) | (_, Some(0)) => None,
                    (Some(hz @ 1..=20_000), Some(ms @ 1..=500)) => Some(Tone { hz: hz as i32, ms }),
                    _ => {
                        let want = "[Hz 1-20000, ms 1-500], or [0, 0] or null for none";
                        return Err(format!("{path}: sounds.{name}: expected {want}, got {pair}"));
                    }
                };
            }
        }
        Ok(())
    }

    pub fn parse() -> Result<Args, String> {
        let argv: Vec<String> = std::env::args().skip(1).collect();
        let app_dir = std::env::var("NEST_APP_DIR").ok().filter(|d| !d.is_empty());
        let data = data_dir(app_dir.as_deref());
        // The config file first, so that options given override it.
        let file = argv
            .windows(2)
            .find(|w| w[0] == "--config")
            .map_or_else(|| format!("{data}/config.json"), |w| w[1].clone());
        let mut config = super::from_launcher(Config::new("", &format!("{data}/settings.json")));
        if app_dir.is_some() {
            config.leaving = "Back to the apps".into();
        }
        let mut tones = Tones::default();
        read_config(&file, &mut config, &mut tones)?;
        let mut a =
            Args { config, fb: "/dev/fb0".into(), input: "/dev/input".into(), diag: false, backlight: true, tones };
        let mut it = argv.into_iter();
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or(format!("{arg} needs a value"));
            if a.config.option(&arg, &mut value)? {
                continue;
            }
            match arg.as_str() {
                "--config" => {
                    value()?;
                }
                "--fb" => a.fb = value()?.into(),
                "--input" => a.input = value()?.into(),
                "--diag" => a.diag = true,
                "--no-backlight" => {
                    a.backlight = false;
                    a.config.backlight = false;
                }
                s if s.starts_with('-') => return Err(format!("unknown option {s}")),
                s => a.config.host = s.into(),
            }
        }
        Ok(a)
    }

    /// e, saying which path it came from.
    fn at(path: &std::path::Path, e: std::io::Error) -> std::io::Error {
        std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
    }

    /// The backlight's level as the launcher left it, as a part of full:
    /// the first backlight there is, as Backlight picks it. None if it is
    /// off or there is none.
    fn launcher_level() -> Option<f32> {
        let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).min()?;
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok()?.trim().parse::<f32>().ok();
        let (now, max) = (read("brightness")?, read("max_brightness")?);
        (max > 0.0 && now > 0.0).then(|| (now / max).min(1.0))
    }

    /// The launcher's default brightness, for a backlight found off.
    const LAUNCHER_DEFAULT: f32 = 0.7;

    pub fn run(mut a: Args) -> std::io::Result<()> {
        if a.diag {
            return diag(a);
        }
        let stop = stop_flag();
        // Before the framebuffer lights a dark backlight up.
        a.config.brightness = launcher_level().unwrap_or(LAUNCHER_DEFAULT);
        // Before the framebuffer, which lights a dark backlight up: what
        // was there is put back on the way out.
        let mut backlight = if a.backlight { Backlight::open() } else { None };
        if !a.backlight {
            println!("qsys: leaving the backlight to nlclient");
        }
        let mut fb = Framebuffer::open(&a.fb).map_err(|e| at(&a.fb, e))?;
        let _console = Console::graphics();
        let mut inputs = Inputs::open(&a.input).map_err(|e| at(&a.input, e))?;
        let host = if a.config.host.is_empty() { "to be found" } else { &a.config.host };
        println!("qsys: {:?} panel, Core {host}:{}", fb.panel(), a.config.port);
        let beeper = Beeper::open();
        let mut runner = Runner::new(a.config);
        let mut checked = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            // Quick rounds while something moves, else wait on the ring.
            let wait = if runner.animating() { 8 } else { 30 };
            for input in inputs.wait(wait) {
                runner.input(input);
            }
            if runner.step() {
                fb.show(&runner.canvas);
            }
            for sound in runner.take_sounds() {
                if let (Some(b), Some(tone)) = (&beeper, a.tones.of(sound)) {
                    b.play(tone);
                }
            }
            if runner.quit() {
                println!("qsys: left by a long hold");
                runner.draw_exiting();
                fb.show(&runner.canvas);
                fb.keep_shown();
                break;
            }
            if let Some(b) = &mut backlight {
                b.set(runner.backlight());
                if checked.elapsed() >= std::time::Duration::from_secs(2) {
                    checked = Instant::now();
                    b.check();
                }
            }
        }
        // fb and _console put the display back as they go.
        Ok(())
    }

    /// Prints a heading, and text indented under it.
    fn section(heading: &str, text: &str) {
        println!("{heading}:");
        for line in text.lines() {
            println!("  {line}");
        }
    }

    /// Times in milliseconds, summed up.
    fn spread(ms: &[f64]) -> String {
        let (min, max) = ms.iter().fold((f64::MAX, 0.0f64), |(lo, hi), &x| (lo.min(x), hi.max(x)));
        let mean = ms.iter().sum::<f64>() / ms.len().max(1) as f64;
        format!("{mean:.1} ms on average ({min:.1} to {max:.1})")
    }

    fn diag(a: Args) -> std::io::Result<()> {
        let stop = stop_flag();
        println!("qsys --diag, version {}", env!("CARGO_PKG_VERSION"));
        let beeper = Beeper::open();
        let t = &a.tones;
        let say = |tone: Option<Tone>| tone.map_or("none".to_owned(), |t| format!("{} Hz {} ms", t.hz, t.ms));
        println!(
            "sounds: {}; tick {}, click {}, end (a long hold here) {}",
            if beeper.is_some() { "pwm-beeper" } else { "no pwm-beeper" },
            say(t.tick),
            say(t.click),
            say(t.end)
        );
        match describe(&a.fb) {
            Ok(d) => section(&format!("{} as found", a.fb.display()), &d),
            Err(e) => println!("{}: {e}", a.fb.display()),
        }
        section("backlight", &describe_backlights());
        let inputs = Inputs::open(&a.input);
        match &inputs {
            Ok(i) => {
                let list: Vec<String> = i.names.iter().map(|(file, what)| format!("{file}: {what}")).collect();
                section(&a.input.display().to_string(), &list.join("\n"));
            }
            Err(e) => println!("{}: {e}", a.input.display()),
        }
        // Without a display it can show nothing, but the ring is still worth
        // reading, and the other way round.
        let mut fb = match Framebuffer::open(&a.fb) {
            Ok(fb) => Some(fb),
            Err(e) if inputs.is_ok() => {
                println!("{}: {e}; no test pattern, only the ring and click", a.fb.display());
                None
            }
            Err(e) => return Err(at(&a.fb, e)),
        };
        let _console = fb.is_some().then(Console::graphics);
        let mut canvas = Canvas::new(FACE);
        let mut d = Diag::default();
        if let Some(fb) = &mut fb {
            let heading = format!("{} in use: {:?} panel, {} page(s)", a.fb.display(), fb.panel(), fb.pages());
            section(&heading, &fb.describe().unwrap_or_else(|e| e.to_string()));
            // How long a frame takes to draw, and to lay out and show.
            let (mut draw, mut show) = (Vec::new(), Vec::new());
            for _ in 0..30 {
                let t = Instant::now();
                d.draw(&mut canvas);
                draw.push(t.elapsed().as_secs_f64() * 1000.0);
                let t = Instant::now();
                fb.show(&canvas);
                show.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            println!("drawing the pattern: {}", spread(&draw));
            println!("laying it out and showing it: {}", spread(&show));
        }

        let Ok(mut inputs) = inputs else {
            println!("showing the pattern without the ring; Ctrl-C to stop");
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            return Ok(());
        };
        inputs.raw = Some(Vec::new());
        println!("turn the ring and press it; Ctrl-C to stop");
        let start = Instant::now();
        let mut button = Button::default();
        while !stop.load(Ordering::SeqCst) {
            let got = inputs.wait(30);
            let now = start.elapsed();
            let t = now.as_millis() as u64;
            let stamp = format!("[{:8.3}]", now.as_secs_f64());
            for (device, raw) in inputs.raw.as_mut().map(std::mem::take).unwrap_or_default() {
                println!("{stamp} {}: {raw}", inputs.names[device].0);
            }
            let mut events = Vec::new();
            for input in got {
                match input {
                    Input::Turn(n) => events.push(Event::Turn(n)),
                    Input::Down => events.extend(button.down(t)),
                    Input::Up => events.extend(button.up(t)),
                }
            }
            events.extend(button.tick(t));
            if events.is_empty() {
                continue;
            }
            for ev in events {
                println!("{stamp}   {}", d.handle(ev));
                // The sounds as the screen plays them, to tune by ear.
                let tone = match ev {
                    Event::Turn(_) => a.tones.tick,
                    Event::Click => a.tones.click,
                    Event::LongHold => a.tones.end,
                    _ => None,
                };
                if let (Some(b), Some(tone)) = (&beeper, tone) {
                    b.play(tone);
                }
            }
            if let Some(fb) = &mut fb {
                d.draw(&mut canvas);
                fb.show(&canvas);
            }
        }
        println!(
            "stopped: {} detents ({} clockwise, {} anticlockwise), {} clicks, {} holds",
            d.detents, d.clockwise, d.anticlockwise, d.clicks, d.holds
        );
        Ok(())
    }
}

/// The simulator: the screen in a browser in place of the unit's display.
mod sim {
    use std::time::Duration;

    use nest_ui::sim::Server;
    use qsys::runner::{Config, Runner};

    pub struct Args {
        config: Config,
        listen: String,
    }

    pub fn parse() -> Result<Args, String> {
        let config = super::from_launcher(Config::new("", "qsys-settings.json"));
        let mut a = Args { config, listen: "127.0.0.1:8480".into() };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or(format!("{arg} needs a value"));
            if a.config.option(&arg, &mut value)? {
                continue;
            }
            match arg.as_str() {
                "--listen" => a.listen = value()?,
                s if s.starts_with('-') => return Err(format!("unknown option {s}")),
                s => a.config.host = s.into(),
            }
        }
        Ok(a)
    }

    pub fn run(a: Args) -> std::io::Result<()> {
        let mut server = Server::bind(&a.listen)?;
        println!("open http://{}", a.listen);
        let mut runner = Runner::new(a.config);
        loop {
            for input in server.poll() {
                runner.input(input);
            }
            if runner.step() {
                server.show(&runner.canvas);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// config with what the launcher hands every app: its time zone (`TZ`),
/// screen-off delay (`NEST_SCREEN_OFF`) and Sounds (`NEST_SOUNDS`). Its
/// brightness is read from the backlight on the unit.
fn from_launcher(mut config: qsys::runner::Config) -> qsys::runner::Config {
    config.zone = nest_ui::env::zone_from_env();
    config.screen_off_s = nest_ui::env::screen_off_from_env();
    config.sounds = nest_ui::env::sounds_from_env();
    config
}

/// Whether to run on the unit's screen: the launcher says where the app's
/// folder is, and only it does; --diag is the unit's too.
#[cfg(target_os = "linux")]
fn on_unit() -> bool {
    std::env::var_os("NEST_APP_DIR").is_some_and(|d| !d.is_empty()) || std::env::args().any(|a| a == "--diag")
}

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if on_unit() {
        let args = match unit::parse() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("qsys: {e}");
                return ExitCode::from(2);
            }
        };
        return match unit::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("qsys: {e}");
                ExitCode::from(1)
            }
        };
    }
    let args = match sim::parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("qsys: {e}");
            return ExitCode::from(2);
        }
    };
    match sim::run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("qsys: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::unit::data_dir;

    #[test]
    fn keeps_its_files_in_the_app_folder() {
        assert_eq!(data_dir(Some("/media/data/apps/qsys/")), "/media/data/apps/qsys");
        assert_eq!(data_dir(None), "/media/data/apps/qsys");
        assert_eq!(data_dir(Some("")), "/media/data/apps/qsys");
    }
}

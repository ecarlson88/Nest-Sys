//! The launcher on the unit: the framebuffer and the ring, the apps in
//! /media/data/apps, run in place of the thermostat at boot.
//!
//!     nest-launcher [--apps /media/data/apps]
//!         [--programs /media/scratch/.nest-apps]
//!         [--state /media/data/launcher/state.json]
//!         [--fb /dev/fb0] [--input /dev/input] [--no-boot-app]
//!
//! At boot it starts the app last used (catalog, state), unless
//! --no-boot-app. To start an app it shows "Starting …", lets go of the
//! framebuffer and the input devices, runs the app until it ends, then
//! takes them back and shows the list. The console stays in graphics mode
//! and the backlight stays the launcher's throughout; while an app runs,
//! the app sets it, and the launcher's level is put back after.
//!
//! The list is read again when `.changed` in the apps folder changes (an
//! install or remove), checked once a second while the list shows and
//! once after an app returns.
//!
//! Get apps fetches the catalog and installs from it on a thread of its own
//! (launcher::getapps::Worker), so the ring never waits on the network.
//!
//! It runs until SIGTERM or SIGINT, stopping a running app first, then
//! puts back what the display showed.
//!
//! On any unix it also installs and removes apps from the shell:
//!
//!     nest-launcher install FILE|- [--require-signature] [--trust PUBKEYFILE]
//!         [--apps DIR] [--programs DIR]
//!     nest-launcher remove ID [--keep-data] [--apps DIR] [--programs DIR]
//!     nest-launcher list [--trust PUBKEYFILE] [--apps DIR] [--programs DIR]
//!     nest-launcher catalog [--trust PUBKEYFILE] [--apps DIR] [--programs DIR]
//!     nest-launcher get ID [--trust PUBKEYFILE] [--apps DIR] [--programs DIR]
//!
//! `--trust` (repeatable) adds the public key in the file to the built-in
//! trusted keys for that call only. `catalog` fetches the published catalog
//! (the kept one if that fails) and prints each entry's id, channel,
//! version, the version installed here (or `-`) and what that entry offers;
//! `get` installs an app from it, as Get apps does.
//!
//! Not yet here (tools/launcher/PLAN.md, phase 4): keeping the unit awake,
//! and keeping nlclient from starting; both are settled on hardware first.

use std::process::ExitCode;

#[cfg(unix)]
mod shell {
    use std::process::ExitCode;
    use std::time::SystemTime;

    use launcher::getapps::{self, Https, Offer, Paths};
    use launcher::package::store::{self, Layout};
    use launcher::package::{keys, Version};

    /// What the subcommands' options say.
    struct Options {
        layout: Layout,
        positional: Vec<String>,
        require_signature: bool,
        keep_data: bool,
        trust: Vec<String>,
    }

    fn options(args: impl Iterator<Item = String>, allowed: &[&str]) -> Result<Options, String> {
        let mut o = Options {
            layout: Layout::unit(),
            positional: Vec::new(),
            require_signature: false,
            keep_data: false,
            trust: Vec::new(),
        };
        let mut it = args;
        while let Some(arg) = it.next() {
            if arg != "-" && arg.starts_with('-') && !allowed.contains(&arg.as_str()) {
                return Err(format!("unknown option {arg}"));
            }
            let mut value = || it.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--apps" => o.layout.apps = value()?.into(),
                "--programs" => o.layout.programs = value()?.into(),
                "--trust" => o.trust.push(value()?),
                "--require-signature" => o.require_signature = true,
                "--keep-data" => o.keep_data = true,
                _ => o.positional.push(arg),
            }
        }
        Ok(o)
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

    /// Runs `command` if it is a subcommand, else `None`.
    pub fn dispatch(command: &str, args: impl Iterator<Item = String>) -> Option<ExitCode> {
        let allowed: &[&str] = match command {
            "install" => &["--apps", "--programs", "--trust", "--require-signature"],
            "remove" => &["--apps", "--programs", "--keep-data"],
            "list" | "catalog" => &["--apps", "--programs", "--trust"],
            "get" => &["--apps", "--programs", "--trust"],
            _ => return None,
        };
        let wanted = usize::from(!matches!(command, "list" | "catalog"));
        let o = match options(args, allowed) {
            Ok(o) if o.positional.len() == wanted => o,
            Ok(_) => return Some(usage(&format!("{command}: wrong number of arguments"))),
            Err(e) => return Some(usage(&e)),
        };
        Some(match run(command, &o) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("nest-launcher: {e}");
                ExitCode::from(1)
            }
        })
    }

    /// The installed packages' ids and versions.
    fn installed_versions(layout: &Layout, trusted: &[ed25519_dalek::VerifyingKey]) -> Vec<(String, Version)> {
        store::list(layout, trusted)
            .into_iter()
            .filter_map(|app| Some((app.id, Version::parse(app.version.as_deref()?).ok()?)))
            .collect()
    }

    fn usage(message: &str) -> ExitCode {
        eprintln!("nest-launcher: {message}");
        ExitCode::from(2)
    }

    fn run(command: &str, o: &Options) -> Result<(), String> {
        match command {
            "install" => {
                let trusted = trusted(&o.trust)?;
                let file = &o.positional[0];
                let installed = if file == "-" {
                    store::install(&o.layout, std::io::stdin().lock(), &trusted, o.require_signature)
                } else {
                    let source = std::fs::File::open(file).map_err(|e| format!("{file}: {e}"))?;
                    store::install(&o.layout, source, &trusted, o.require_signature)
                }
                .map_err(|e| e.to_string())?;
                let was = installed.previous.map(|old| format!(" (was {old})")).unwrap_or_default();
                let signed = match installed.signer {
                    Some(n) => format!("signed by key {n}"),
                    None => "unsigned".to_owned(),
                };
                println!("installed {} {}{was}, {signed}", installed.id, installed.version);
            }
            "remove" => {
                let id = &o.positional[0];
                store::remove(&o.layout, id, o.keep_data).map_err(|e| e.to_string())?;
                println!("removed {id}");
            }
            "catalog" => {
                let trusted = trusted(&o.trust)?;
                let paths = Paths::of(&o.layout);
                let catalog = match getapps::refresh(&Https, &paths, &trusted, SystemTime::now()) {
                    Ok(catalog) => catalog,
                    Err(e) => {
                        eprintln!("nest-launcher: {}: {e}; showing the one kept", paths.catalog_url());
                        getapps::kept(&paths, &trusted).ok_or("no catalog kept")?
                    }
                };
                let installed = installed_versions(&o.layout, &trusted);
                println!("serial {}", catalog.serial);
                for entry in &catalog.apps {
                    let have = installed.iter().find(|(id, _)| id == entry.id.as_str()).map(|(_, v)| v);
                    let offer = match getapps::offer(entry, have) {
                        Offer::Install => "install".to_owned(),
                        Offer::Update => "update".to_owned(),
                        Offer::Current => "installed".to_owned(),
                        Offer::NeedsLauncher(min) => format!("needs launcher {min}"),
                        Offer::NotHere => "not for this unit".to_owned(),
                    };
                    let have = have.map_or_else(|| "-".to_owned(), ToString::to_string);
                    println!("{}\t{}\t{}\t{have}\t{offer}", entry.id, entry.channel.as_str(), entry.version);
                }
                for why in &catalog.skipped {
                    println!("skipped: {why}");
                }
            }
            "get" => {
                let trusted = trusted(&o.trust)?;
                let paths = Paths::of(&o.layout);
                let catalog =
                    getapps::refresh(&Https, &paths, &trusted, SystemTime::now()).map_err(|e| e.to_string())?;
                let id = &o.positional[0];
                // Asked for by name, so the newest of stable and beta.
                let entry = catalog.offered(id, true).ok_or(format!("{id} is not in the catalog"))?;
                let installed =
                    getapps::get(&Https, &paths, &o.layout, entry, &trusted, &mut |_| {}).map_err(|e| e.to_string())?;
                let was = installed.previous.map(|old| format!(" (was {old})")).unwrap_or_default();
                println!("installed {} {}{was} from {}", installed.id, installed.version, entry.url);
            }
            _ => {
                let mut apps = store::list(&o.layout, &trusted(&o.trust)?);
                apps.sort_by(|a, b| a.id.cmp(&b.id));
                for app in apps {
                    let signed = match app.signed {
                        Some(true) => "signed",
                        Some(false) => "unsigned",
                        None => "-",
                    };
                    println!(
                        "{}\t{}\t{}\t{signed}\t{}",
                        app.id,
                        app.name,
                        app.version.as_deref().unwrap_or("-"),
                        app.problem.as_deref().unwrap_or("")
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod unit {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant, SystemTime};

    use launcher::catalog::Catalog;
    use launcher::getapps::{self, Https, Paths, Report, Worker};
    use launcher::home::{Action, Home};
    use launcher::package::keys;
    use launcher::package::store::{self, Layout};
    use launcher::state::State;
    use launcher::time::{self, Found, From};
    use launcher::Launcher;
    use nest_ui::device::{stop_flag, Backlight, Beeper, Console, Framebuffer, Inputs, Tones};
    use nest_ui::look::status;

    pub struct Args {
        apps: PathBuf,
        programs: PathBuf,
        state: PathBuf,
        fb: PathBuf,
        input: PathBuf,
        boot_app: bool,
    }

    pub fn parse() -> Result<Args, String> {
        let mut a = Args {
            apps: "/media/data/apps".into(),
            programs: "/media/scratch/.nest-apps".into(),
            state: "/media/data/launcher/state.json".into(),
            fb: "/dev/fb0".into(),
            input: "/dev/input".into(),
            boot_app: true,
        };
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--apps" => a.apps = value()?.into(),
                "--programs" => a.programs = value()?.into(),
                "--state" => a.state = value()?.into(),
                "--fb" => a.fb = value()?.into(),
                "--input" => a.input = value()?.into(),
                "--no-boot-app" => a.boot_app = false,
                s => return Err(format!("unknown option {s}")),
            }
        }
        Ok(a)
    }

    fn at(path: &Path, e: std::io::Error) -> std::io::Error {
        std::io::Error::new(e.kind(), format!("{}: {e}", path.display()))
    }

    /// The display and the ring, while the launcher has them.
    struct Screen {
        fb: Framebuffer,
        inputs: Inputs,
    }

    impl Screen {
        fn open(a: &Args) -> std::io::Result<Screen> {
            let fb = Framebuffer::open(&a.fb).map_err(|e| at(&a.fb, e))?;
            let inputs = Inputs::open(&a.input).map_err(|e| at(&a.input, e))?;
            Ok(Screen { fb, inputs })
        }

        /// Opened again after an app, which may take a moment to let go.
        fn reopen(a: &Args) -> std::io::Result<Screen> {
            let mut tries = 0;
            loop {
                match Screen::open(a) {
                    Ok(s) => return Ok(s),
                    Err(e) if tries >= 20 => return Err(e),
                    Err(_) => {
                        tries += 1;
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }

        /// Lets go, leaving `canvas` on the display for the app to draw over.
        fn hand_over(mut self, canvas: &nest_ui::canvas::Canvas) {
            self.fb.show(canvas);
            self.fb.keep_shown();
        }
    }

    /// The Info page's rows: the launcher's version, this unit's address,
    /// the Wi-Fi signal.
    fn info() -> Vec<(String, String)> {
        let mut rows = vec![("Launcher".to_owned(), env!("CARGO_PKG_VERSION").to_owned())];
        // The address the unit would reach the world from (nothing is sent).
        let address = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.connect("192.0.2.1:9").and(s.local_addr()))
            .map_or_else(|_| "No network".to_owned(), |a| a.ip().to_string());
        rows.push(("This unit".into(), address));
        if let Some(signal) = wifi_signal() {
            rows.push(("Wi-Fi signal".into(), signal));
        }
        rows
    }

    /// The Wi-Fi signal level from /proc/net/wireless, in dBm.
    fn wifi_signal() -> Option<String> {
        let text = std::fs::read_to_string("/proc/net/wireless").ok()?;
        let line = text.lines().skip(2).find(|l| l.contains(':'))?;
        let (name, rest) = line.split_once(':')?;
        let level = rest.split_whitespace().nth(2)?.trim_end_matches('.');
        Some(format!("{} dBm ({})", level, name.trim()))
    }

    /// When the apps last changed: the time of `.changed`, if it is there.
    fn changed_at(layout: &Layout) -> Option<SystemTime> {
        std::fs::metadata(layout.changed()).and_then(|m| m.modified()).ok()
    }

    /// The apps, logging the folders that are not.
    fn load(layout: &Layout) -> Catalog {
        let catalog = Catalog::load(&layout.apps, &layout.programs, true);
        for (id, why) in &catalog.skipped {
            println!("nest-launcher: {}: not an app: {why}", layout.apps.join(id).display());
        }
        catalog
    }

    /// Reads the list again if the apps changed since `seen`.
    fn reread(launcher: &mut Launcher, layout: &Layout, seen: &mut Option<SystemTime>) {
        let now = changed_at(layout);
        if now != *seen {
            *seen = now;
            launcher.reload(load(layout));
        }
    }

    pub fn run(a: Args) -> std::io::Result<()> {
        let stop = stop_flag();
        let layout = Layout { apps: a.apps.clone(), programs: a.programs.clone() };
        // An install running holds the lock and is not to be undone.
        match store::lock(&layout) {
            Ok(_lock) => {
                for line in store::recover(&layout) {
                    println!("nest-launcher: {line}");
                }
            }
            Err(e) => println!("nest-launcher: not putting installs right this start: {e}"),
        }
        let mut changed = changed_at(&layout);
        let catalog = load(&layout);
        println!("nest-launcher {}: {} app(s) in {}", env!("CARGO_PKG_VERSION"), catalog.apps.len(), a.apps.display());
        let state = State::load(&a.state);
        let boot = if a.boot_app { state.boot_app(catalog.apps.iter().map(|x| x.id.as_str())) } else { None };
        // Before the framebuffer, which lights a dark backlight up.
        let mut backlight = Backlight::open();
        let _console = Console::graphics();
        let mut screen = Some(Screen::open(&a)?);
        let beeper = Beeper::open();
        let tones = Tones::default();
        let mut launcher = Launcher::new(Home::new(catalog, state, 0));
        launcher.home.info = info();
        if let Some(found) = time::from_localtime(Path::new("/etc/localtime")) {
            launcher.home.found(found);
        }
        // The unit's own zone, or one picked, needs no lookup.
        let zone_from = launcher.home.state.zone().map(|z| z.from);
        let zones = matches!(zone_from, None | Some(From::Network)).then(look_up_zone);
        let paths = Paths::of(&layout);
        launcher.home.shelf.published = getapps::kept(&paths, &keys::trusted());
        let worker = Worker::spawn(Box::new(Https), paths, layout.clone(), keys::trusted(), SystemTime::now);
        let mut pending = boot.and_then(|id| launcher.home.catalog.index_of(&id)).map(Action::Launch);
        let mut checked = Instant::now();
        let mut refreshed = Instant::now();
        let mut rechecked = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            let action = pending.take().or_else(|| launcher.take_action());
            if let Some(Action::Work(command)) = action {
                worker.send(command);
                continue;
            }
            if let Some(Action::Launch(i)) = action {
                let Some(app) = launcher.home.catalog.apps.get(i).cloned() else { continue };
                launcher.home.starting(i);
                save(&mut launcher, &a.state);
                println!("nest-launcher: starting {} ({})", app.name, app.exec.display());
                if let Some(b) = &mut backlight {
                    b.set(launcher.home.state.brightness as f32 / 100.0);
                }
                status(&mut launcher.canvas, &format!("Starting {}…", app.name), "");
                if let Some(s) = screen.take() {
                    s.hand_over(&launcher.canvas);
                }
                let ended = launcher::run::run(&app, stop, &launcher.home.state.app_env());
                println!("nest-launcher: {} ended after {} ms: {:?}", app.name, ended.ran_ms, ended.outcome);
                let t = launcher.now_ms();
                launcher.home.returned(i, ended.ran_ms, ended.outcome, t);
                save(&mut launcher, &a.state);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                screen = Some(Screen::reopen(&a)?);
                if let Some(b) = &mut backlight {
                    // The app set it as it liked: the launcher's again.
                    b.check();
                }
                launcher.home.info = info();
                launcher.redraw();
                reread(&mut launcher, &layout, &mut changed);
                continue;
            }
            let Some(s) = &mut screen else { break };
            let wait = if launcher.animating() { 8 } else { 30 };
            for input in s.inputs.wait(wait) {
                launcher.input(input);
            }
            if launcher.step() {
                s.fb.show(&launcher.canvas);
            }
            // Taken either way, so that turning Sounds back on plays none
            // left from while it was off.
            let sounds = launcher.take_sounds();
            if launcher.home.state.sounds {
                for sound in sounds {
                    if let (Some(b), Some(tone)) = (&beeper, tones.of(sound)) {
                        b.play(tone);
                    }
                }
            }
            if let Some(found) = zones.as_ref().and_then(|rx| rx.try_recv().ok()) {
                launcher.home.found(found);
            }
            while let Some(report) = worker.try_recv() {
                match &report {
                    Report::Done { id, result } => println!("nest-launcher: get apps: {id}: {result:?}"),
                    Report::Catalog(Ok(catalog)) => println!("nest-launcher: get apps: catalog {}", catalog.serial),
                    Report::Catalog(Err(e)) => println!("nest-launcher: get apps: no catalog: {e}"),
                    _ => {}
                }
                launcher.report(report);
            }
            if let Some(command) = launcher.due_fetch() {
                worker.send(command);
            }
            save(&mut launcher, &a.state);
            if let Some(b) = &mut backlight {
                b.set(launcher.home.backlight());
                if checked.elapsed() >= Duration::from_secs(2) {
                    checked = Instant::now();
                    b.check();
                }
            }
            if rechecked.elapsed() >= Duration::from_secs(1) {
                rechecked = Instant::now();
                reread(&mut launcher, &layout, &mut changed);
            }
            if refreshed.elapsed() >= Duration::from_secs(5) {
                refreshed = Instant::now();
                launcher.home.info = info();
            }
        }
        // screen, _console and backlight put the display back as they go.
        Ok(())
    }

    /// How long the zone lookup waits to connect, and for its reply.
    const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);
    /// How long after a failed lookup it tries again.
    const LOOKUP_RETRY: Duration = Duration::from_secs(300);

    /// Asks the network for the zone on a thread of its own, until it
    /// answers once, so nothing waits on it.
    fn look_up_zone() -> std::sync::mpsc::Receiver<Found> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || loop {
            match time::lookup(LOOKUP_TIMEOUT) {
                Ok(name) => {
                    println!("nest-launcher: time zone {name} (network)");
                    let Some(rule) = launcher::zones::rule_of(&name) else { return };
                    let _ = tx.send(Found { name: Some(name), rule: rule.to_owned(), from: From::Network });
                    return;
                }
                Err(e) => {
                    println!("nest-launcher: no time zone from the network yet: {e}");
                    std::thread::sleep(LOOKUP_RETRY);
                }
            }
        });
        rx
    }

    fn save(launcher: &mut Launcher, path: &Path) {
        if launcher.home.take_save() {
            if let Err(e) = launcher.home.state.save(path) {
                eprintln!("nest-launcher: {}: {e}", path.display());
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if let Some(code) = args.next().and_then(|command| shell::dispatch(&command, args)) {
        return code;
    }
    let args = match unit::parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("nest-launcher: {e}");
            return ExitCode::from(2);
        }
    };
    match unit::run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nest-launcher: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    #[cfg(unix)]
    {
        let mut args = std::env::args().skip(1);
        if let Some(code) = args.next().and_then(|command| shell::dispatch(&command, args)) {
            return code;
        }
    }
    eprintln!("nest-launcher runs on the unit; on a computer, use the simulator (launcher-sim)");
    ExitCode::from(2)
}

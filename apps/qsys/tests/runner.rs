//! The runner against a fake Core (tests/mock):
//! connecting, losing the Core and coming back, keeping the settings, and
//! never holding up the ring while the network is slow.

#[path = "../../qsys/tests/mock/mod.rs"]
mod mock;

use std::net::{IpAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use mock::{MockCore, Wrong};
use qsys::app::{Mode, SettingsRow};
use qsys::link::{self, Saved, View, DONE};
use qsys::qrc::discover::{parse, Announced};
use qsys::runner::{load_settings, Config, Input, Runner};

/// A settings file of the test's own, gone before it starts.
fn settings_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("surface-runner-{}", std::process::id()));
    let path = dir.join(format!("{name}.json"));
    let _ = std::fs::remove_file(&path);
    path
}

fn runner(port: u16, settings: &Path) -> Runner {
    let mut config = Config::new("127.0.0.1", settings.to_str().unwrap());
    config.port = port;
    Runner::new(config)
}

/// Steps the runner, as a front end's loop would, until `done` or 10 s.
fn step_until(r: &mut Runner, what: &str, done: impl Fn(&Runner) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done(r) {
        assert!(Instant::now() < until, "timed out waiting until {what}");
        r.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Inputs, each followed by a step, as the ring and click give them.
fn inputs(r: &mut Runner, inputs: &[Input]) {
    for &i in inputs {
        r.input(i);
        r.step();
    }
}

/// Holds the click long enough to count as a hold.
fn hold(r: &mut Runner) {
    r.input(Input::Down);
    r.step();
    std::thread::sleep(Duration::from_millis(qsys::input::HOLD_MS + 50));
    r.step();
    r.input(Input::Up);
    r.step();
}

fn screen_name(r: &Runner) -> Option<String> {
    r.app().and_then(|a| a.current()).map(|s| s.component.name.clone())
}

#[test]
fn connects_and_shows_the_design() {
    let core = MockCore::start();
    let mut r = runner(core.port, &settings_file("connects"));
    assert!(r.step(), "the first step draws Connecting…");
    step_until(&mut r, "connected", Runner::connected);
    let app = r.app().unwrap();
    let names: Vec<&str> = app.screens.iter().map(|s| s.component.name.as_str()).collect();
    assert_eq!(names, ["NEST_Panel", "NEST_Zone1", "Nest_Combo"]);
}

#[test]
fn follows_changes_made_on_the_core() {
    let core = MockCore::start();
    let mut r = runner(core.port, &settings_file("follows"));
    step_until(&mut r, "connected", Runner::connected);
    core.change("NEST_Zone1", "mute", serde_json::json!(true));
    step_until(&mut r, "the mute shows", |r| {
        let zone = r.app().unwrap().screens.iter().find(|s| s.component.name == "NEST_Zone1").unwrap();
        zone.items.iter().any(|i| i.control.name == "mute" && i.control.is_on())
    });
}

#[test]
fn comes_back_to_the_same_screen_when_the_core_returns() {
    let core = MockCore::start();
    let mut r = runner(core.port, &settings_file("reconnects"));
    step_until(&mut r, "connected", Runner::connected);
    // The list, one down (two detents a step), opened: the second screen.
    hold(&mut r);
    inputs(&mut r, &[Input::Turn(2), Input::Down, Input::Up]);
    assert_eq!(screen_name(&r).as_deref(), Some("NEST_Zone1"));

    core.drop_connections();
    step_until(&mut r, "the loss is seen", |r| !r.connected());
    step_until(&mut r, "connected again", Runner::connected);
    assert_eq!(screen_name(&r).as_deref(), Some("NEST_Zone1"));
}

#[test]
fn keeps_settings_chosen_on_the_screen() {
    let core = MockCore::start();
    let file = settings_file("settings");
    let mut r = runner(core.port, &file);
    step_until(&mut r, "connected", Runner::connected);
    assert!(load_settings(file.to_str().unwrap()).hints, "helper text is on until switched off");
    // The list, on to its end (three steps of two detents), Settings, its
    // first row: helper text off.
    hold(&mut r);
    inputs(&mut r, &[Input::Turn(6), Input::Down, Input::Up]);
    assert_eq!(r.app().unwrap().mode, Mode::Settings { focus: 0 });
    inputs(&mut r, &[Input::Down, Input::Up]);
    assert!(!load_settings(file.to_str().unwrap()).hints, "saved as soon as chosen");

    // A runner started afresh takes them up.
    drop(r);
    let mut again = runner(core.port, &file);
    step_until(&mut again, "connected", Runner::connected);
    assert!(!again.app().unwrap().settings.hints);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn keeps_stepping_while_a_core_does_not_answer() {
    // Takes the connection (the kernel does, unasked) but never answers:
    // discovery waits out its 3 s timeout.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut r = runner(silent.local_addr().unwrap().port(), &settings_file("silent"));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        let t = Instant::now();
        r.input(Input::Turn(1));
        r.step();
        assert!(t.elapsed() < Duration::from_millis(100), "a step took {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!r.connected());
}

#[test]
fn turning_a_level_does_not_wait_on_a_slow_core() {
    let core = MockCore::start();
    let mut r = runner(core.port, &settings_file("slow"));
    step_until(&mut r, "connected", Runner::connected);
    // The list, one down: Zone1's volume.
    hold(&mut r);
    inputs(&mut r, &[Input::Turn(2), Input::Down, Input::Up]);
    assert_eq!(screen_name(&r).as_deref(), Some("NEST_Zone1"));
    let gain = |r: &Runner| {
        let zone = r.app().unwrap().current().unwrap();
        zone.items.iter().find(|i| i.control.name == "gain").unwrap().control.value.as_f64().unwrap()
    };
    let before = gain(&r);

    // Each answer now takes 300 ms, as a slow Wi-Fi round trip would.
    core.slow_down(Duration::from_millis(300));
    for _ in 0..10 {
        let t = Instant::now();
        r.input(Input::Turn(1));
        r.step();
        // Under one answer's 300 ms, with room for drawing on a slow
        // machine (a debug build under qemu takes ~100 ms a frame).
        assert!(t.elapsed() < Duration::from_millis(200), "a step took {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(30));
    }
    let after = gain(&r);
    assert!(after > before, "the level moved at once on screen: {before} -> {after}");
    // The Core gets the latest value, and its late echoes of the earlier
    // ones never pull the level back on screen.
    step_until(&mut r, "the Core has the level", |_| core.value("NEST_Zone1", "gain").as_f64() == Some(after));
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        r.step();
        assert_eq!(gain(&r), after);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A pixel at the top of the edge, where a hold's exit arc fills first.
fn top_edge(r: &Runner) -> u32 {
    r.canvas.get(qsys::canvas::FACE / 2 + 6, 20)
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn connecting_says_how_to_exit() {
    let mut r = runner(closed_port(), &settings_file("exit-hint"));
    r.step();
    // The hint's row of text, below the message.
    let lit = (100..380).filter(|&x| (390..412).any(|y| r.canvas.get(x, y) != 0)).count();
    assert!(lit > 40, "no hint drawn ({lit} columns lit)");
}

#[test]
fn a_hold_while_connecting_fills_the_exit_arc_and_leaves() {
    let mut r = runner(closed_port(), &settings_file("exit-arc"));
    r.step();
    assert_eq!(top_edge(&r), 0);
    r.input(Input::Down);
    r.step();
    std::thread::sleep(Duration::from_millis(qsys::input::HOLD_MS + 50));
    r.step();
    std::thread::sleep(Duration::from_millis(400));
    r.step();
    assert_ne!(top_edge(&r), 0, "the arc shows how far the hold has got");
    assert!(!r.quit());
    step_until(&mut r, "it leaves", |r| r.quit());
}

#[test]
fn letting_go_while_connecting_clears_the_exit_arc() {
    let mut r = runner(closed_port(), &settings_file("exit-let-go"));
    r.input(Input::Down);
    r.step();
    std::thread::sleep(Duration::from_millis(qsys::input::HOLD_MS + 50));
    r.step();
    std::thread::sleep(Duration::from_millis(400));
    r.step();
    assert_ne!(top_edge(&r), 0);
    r.input(Input::Up);
    r.step();
    assert_eq!(top_edge(&r), 0);
    assert!(!r.quit());
}

// With no Core configured: found, chosen and logged in to (qsys::link),
// what is announced coming from the test.

fn announced(name: &str) -> (Announced, IpAddr) {
    let xml = format!("<QDP><device><type>core</type><name>{name}</name></device></QDP>");
    (parse(xml.as_bytes()).unwrap(), "127.0.0.1".parse().unwrap())
}

/// A folder of the test's own for what is kept, new each time.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("surface-runner-{}-{name}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::remove_file(dir.join("core.json"));
    dir
}

fn finding(port: u16, dir: &Path) -> (Runner, Sender<(Announced, IpAddr)>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut config = Config::new("", dir.join("settings.json").to_str().unwrap());
    config.port = port;
    (Runner::with_source(config, rx), tx)
}

fn kept(dir: &Path) -> Option<Saved> {
    link::load(dir.join("core.json").to_str().unwrap())
}

fn keep(dir: &Path, name: &str, user: &str, pin: &str) {
    let s = Saved { name: name.into(), user: user.into(), pin: pin.into() };
    link::save(dir.join("core.json").to_str().unwrap(), &s).unwrap();
}

fn view(r: &Runner) -> View {
    r.link().unwrap().view()
}

/// Steps, announcing these Cores all along, until `done` or 15 s.
fn until(r: &mut Runner, tx: &Sender<(Announced, IpAddr)>, cores: &[&str], what: &str, done: impl Fn(&Runner) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !done(r) {
        assert!(Instant::now() < end, "timed out waiting until {what}: {:?}", view(r));
        for c in cores {
            tx.send(announced(c)).unwrap();
        }
        r.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(r: &mut Runner) {
    inputs(r, &[Input::Down, Input::Up]);
}

/// Enters text on the wheel, two detents a step, and "done".
fn enter(r: &mut Runner, text: &str) {
    for c in text.chars().chain([DONE]) {
        let mut turns = 0;
        while !matches!(view(r), View::Name { key, .. } | View::Pin { key, .. } if key == c) {
            turns += 1;
            assert!(turns < 200, "no {c:?}: {:?}", view(r));
            inputs(r, &[Input::Turn(2)]);
        }
        click(r);
    }
}

#[test]
fn finds_the_only_core_connects_and_remembers_it() {
    let (core, dir) = (MockCore::start(), folder("only"));
    let (mut r, tx) = finding(core.port, &dir);
    let began = Instant::now();
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
    assert!(began.elapsed() >= Duration::from_secs(5), "another could have come");
    assert_eq!(kept(&dir).map(|s| s.name).as_deref(), Some("A"));
    assert_eq!(r.app().unwrap().core.as_deref(), Some("A"));
    assert!(r.app().unwrap().network.contains(&("Core".into(), "A".into())));
    // The next time, at once.
    let (mut r, tx) = finding(core.port, &dir);
    let began = Instant::now();
    until(&mut r, &tx, &["A", "B"], "connected", Runner::connected);
    assert!(began.elapsed() < Duration::from_secs(4));
}

#[test]
fn the_remembered_core_is_waited_for_and_come_back_to() {
    let (core, dir) = (MockCore::start(), folder("wait"));
    keep(&dir, "A", "", "");
    let (mut r, tx) = finding(core.port, &dir);
    let end = Instant::now() + Duration::from_secs(7);
    until(&mut r, &tx, &["B"], "7 s pass", |_| Instant::now() >= end);
    assert_eq!(view(&r), View::Waiting("A".into()));
    until(&mut r, &tx, &["A", "B"], "connected", Runner::connected);
    core.drop_connections();
    until(&mut r, &tx, &["B"], "lost", |r| !r.connected());
    until(&mut r, &tx, &["A", "B"], "back", Runner::connected);
    assert_eq!(kept(&dir).map(|s| s.name).as_deref(), Some("A"));
}

#[test]
fn asks_for_the_login_and_again_when_it_is_wrong_however_the_core_says_so() {
    for how in [Wrong::Error, Wrong::ErrorLater, Wrong::HangUp, Wrong::HangUpLater, Wrong::Silent] {
        let (core, dir) = (MockCore::start(), folder("login"));
        core.require_password("42");
        core.answer_wrong_logins(how);
        keep(&dir, "A", "", "");
        let (mut r, tx) = finding(core.port, &dir);
        until(&mut r, &tx, &["A"], "asked", |r| matches!(view(r), View::Name { .. }));
        assert_eq!(core.logons(), 0);
        enter(&mut r, "bo");
        enter(&mut r, "7");
        until(&mut r, &tx, &["A"], "refused", |r| matches!(view(r), View::Pin { refused: true, .. }));
        // One try, and none of its own after.
        let end = Instant::now() + Duration::from_secs(5);
        until(&mut r, &tx, &["A"], "5 s pass", |_| Instant::now() >= end);
        assert_eq!(core.logons(), 1);
        assert_eq!(kept(&dir).unwrap().pin, "", "a wrong one is not kept");
        enter(&mut r, "42");
        until(&mut r, &tx, &["A"], "connected", Runner::connected);
        let s = kept(&dir).unwrap();
        assert_eq!((s.user.as_str(), s.pin.as_str()), ("bo", "42"));
    }
}

#[test]
fn a_kept_login_is_used_and_forgotten_once_refused() {
    let (core, dir) = (MockCore::start(), folder("kept"));
    core.require_password("42");
    keep(&dir, "A", "bo", "42");
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
    assert_eq!(core.logons(), 1);
    // The PIN is changed on the Core, and the connection lost, after a while.
    let end = Instant::now() + Duration::from_millis(5_500);
    until(&mut r, &tx, &[], "a while passes", |_| Instant::now() >= end);
    core.require_password("43");
    core.drop_connections();
    until(&mut r, &tx, &["A"], "refused", |r| matches!(view(r), View::Pin { refused: true, .. }));
    assert_eq!((core.logons(), kept(&dir).unwrap().pin.as_str()), (2, ""));
    // Nor after a restart.
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "asked", |r| matches!(view(r), View::Name { .. }));
    assert_eq!(core.logons(), 2);
}

#[test]
fn a_backup_core_is_tried_again_and_its_login_kept() {
    let (core, dir) = (MockCore::start(), folder("standby"));
    core.set_standby(true);
    keep(&dir, "A", "bo", "42");
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "tried", |_| core.logons() == 1);
    let end = Instant::now() + Duration::from_secs(1);
    until(&mut r, &tx, &["A"], "answered", |_| Instant::now() >= end);
    assert_eq!(kept(&dir).unwrap().pin, "42");
    core.set_standby(false);
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
}

#[test]
fn another_is_chosen_from_settings() {
    let (core, dir) = (MockCore::start(), folder("choose"));
    keep(&dir, "A", "", "");
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
    let rows = r.app().unwrap().settings_rows();
    assert!(rows.contains(&SettingsRow::Core));
    let to_core = |r: &mut Runner| {
        hold(r);
        // To the list's end, Settings, and in; then to the Core row.
        for _ in 0..40 {
            if r.app().unwrap().mode == (Mode::Menu { focus: qsys::app::SETTINGS }) {
                break;
            }
            inputs(r, &[Input::Turn(2)]);
        }
        click(r);
        let at = rows.iter().position(|&x| x == SettingsRow::Core).unwrap();
        inputs(r, &vec![Input::Turn(2); at]);
        click(r);
    };
    to_core(&mut r);
    assert!(r.link().unwrap().choosing() && r.connected());
    until(
        &mut r,
        &tx,
        &["A", "B"],
        "both listed",
        |r| matches!(view(r), View::List { ref rows, at: 0 } if rows.len() == 2),
    );
    // The ring is the list's now, not the design's.
    inputs(&mut r, &[Input::Turn(2)]);
    assert!(matches!(view(&r), View::List { at: 1, .. }), "{:?}", view(&r));
    click(&mut r);
    until(&mut r, &tx, &["A", "B"], "connected to B", |r| r.app().is_some_and(|a| a.core.as_deref() == Some("B")));
    assert_eq!(kept(&dir).map(|s| s.name).as_deref(), Some("B"));
}

#[test]
fn a_configured_core_is_not_looked_for_and_a_refused_login_is_not_sent_again() {
    let core = MockCore::start();
    core.require_password("42");
    let mut config = Config::new("127.0.0.1", settings_file("configured").to_str().unwrap());
    config.port = core.port;
    config.user = Some("bo".into());
    config.password = "7".into();
    let mut r = Runner::new(config);
    assert!(r.link().is_none());
    let end = Instant::now() + Duration::from_secs(7);
    step_until(&mut r, "7 s pass", |_| Instant::now() >= end);
    assert_eq!(core.logons(), 1);
}

#[test]
fn a_core_hanging_up_does_not_lose_a_good_login() {
    // As one restarting does: what hangs up is the same as on a wrong PIN.
    for how in [Wrong::HangUp, Wrong::HangUpLater, Wrong::Silent] {
        let (core, dir) = (MockCore::start(), folder("restarting"));
        core.require_password("not yet");
        core.answer_wrong_logins(how);
        keep(&dir, "A", "bo", "42");
        let (mut r, tx) = finding(core.port, &dir);
        until(&mut r, &tx, &["A"], "tried", |_| core.logons() == 1);
        let end = Instant::now() + Duration::from_secs(5);
        until(&mut r, &tx, &["A"], "5 s pass", |_| Instant::now() >= end);
        assert_eq!((core.logons(), kept(&dir).unwrap().pin.as_str()), (1, "42"), "kept, and not sent again at once");
        assert_eq!(view(&r), View::Waiting("A".into()));
    }
}

#[test]
fn any_refusal_of_the_first_request_asks_for_a_login() {
    let (core, dir) = (MockCore::start(), folder("code"));
    core.require_password("42");
    core.refuse_with(-32001);
    keep(&dir, "A", "", "");
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "asked", |r| matches!(view(r), View::Name { .. }));
}

#[test]
fn a_press_that_lights_the_screen_is_not_the_apps_when_let_go() {
    let (core, dir) = (MockCore::start(), folder("waking"));
    keep(&dir, "A", "", "");
    // The launcher's screen off, a second.
    let (tx, rx) = std::sync::mpsc::channel();
    let mut config = Config::new("", dir.join("settings.json").to_str().unwrap());
    config.port = core.port;
    config.screen_off_s = Some(1);
    let mut r = Runner::with_source(config, rx);
    let end = Instant::now() + Duration::from_millis(1500);
    until(&mut r, &tx, &[], "the screen is off", |r| Instant::now() >= end && r.backlight() == 0.0);
    r.input(Input::Down);
    r.step();
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
    let before = (screen_name(&r), r.app().unwrap().focus, r.app().unwrap().mode);
    r.input(Input::Up);
    r.step();
    r.step();
    assert_eq!((screen_name(&r), r.app().unwrap().focus, r.app().unwrap().mode), before);
}

#[test]
fn a_hold_leaves_from_every_page() {
    for page in ["looking", "waiting", "list", "login"] {
        let (core, dir) = (MockCore::start(), folder("leave"));
        if page != "looking" && page != "list" {
            keep(&dir, "A", "", "");
        }
        core.require_password("42");
        let (mut r, tx) = finding(core.port, &dir);
        let cores: &[&str] = match page {
            "list" => &["A", "B"],
            "login" => &["A"],
            _ => &[],
        };
        until(&mut r, &tx, cores, page, |r| match page {
            "looking" => view(r) == View::Looking,
            "waiting" => matches!(view(r), View::Waiting(_)),
            "list" => matches!(view(r), View::List { .. }),
            _ => matches!(view(r), View::Name { .. }),
        });
        r.input(Input::Down);
        until(&mut r, &tx, cores, "left", Runner::quit);
    }
}

#[test]
fn every_page_of_finding_the_core_draws_and_a_pin_does_not_show() {
    use qsys::canvas::{Canvas, FACE};
    use qsys::link::Row;
    let mut c = Canvas::new(FACE);
    let mut draw = |v: &View| {
        qsys::render::Renderer::new().link(v, "", &mut c, 0);
        assert!(c.get(1, 1) == 0, "round");
        c.to_png()
    };
    let row = |n: &str| Row { name: n.into(), note: "Main Hall".into() };
    let keys = "\n\u{8}0123456789";
    let pin = |len, shown| View::Pin { len, shown, keys, at: 2, key: '0', refused: false };
    let pages = [
        View::Looking,
        View::Waiting("A".into()),
        View::Connecting("A".into()),
        View::List { rows: vec![row("A"), row("B")], at: 0 },
        View::List { rows: vec![row("A"), row("B")], at: 1 },
        View::Name { text: "nest".into(), keys, at: 0, key: DONE },
        pin(0, None),
        pin(2, None),
        pin(2, Some('7')),
    ];
    let drawn: Vec<_> = pages.iter().map(&mut draw).collect();
    for (i, a) in drawn.iter().enumerate() {
        assert!(drawn[..i].iter().all(|b| a != b), "page {i} looks like another");
    }
    draw(&View::List { rows: vec![], at: 0 });
    draw(&View::List { rows: vec![row("A")], at: 9 });
    draw(&View::Name { text: "W".repeat(32), keys, at: 11, key: '9' });
}

#[test]
fn the_core_connected_to_can_be_read_before_its_controls_show() {
    let (core, dir) = (MockCore::start(), folder("read"));
    keep(&dir, "A", "", "");
    let (mut r, tx) = finding(core.port, &dir);
    for again in [false, true] {
        until(&mut r, &tx, &["A"], "connecting", |r| view(r) == View::Connecting("A".into()) && !r.connected());
        let began = Instant::now();
        until(&mut r, &tx, &["A"], "connected", Runner::connected);
        let took = began.elapsed();
        assert!(took >= Duration::from_millis(1_400), "{took:?} (again: {again})");
        assert!(took < Duration::from_millis(2_500), "{took:?}");
        core.drop_connections();
        until(&mut r, &tx, &["A"], "lost", |r| !r.connected());
    }
}

#[test]
fn a_slow_connection_is_not_made_slower() {
    let (core, dir) = (MockCore::start(), folder("slow"));
    core.slow_down(Duration::from_millis(400));
    keep(&dir, "A", "", "");
    let (mut r, tx) = finding(core.port, &dir);
    until(&mut r, &tx, &["A"], "connected", |r| r.connected());
    // What it takes of itself, measured with no page to be read.
    let began = Instant::now();
    let mut config = Config::new("127.0.0.1", dir.join("settings.json").to_str().unwrap());
    config.port = core.port;
    let mut plain = Runner::new(config);
    step_until(&mut plain, "connected", Runner::connected);
    let of_itself = began.elapsed();
    assert!(of_itself > Duration::from_millis(1_600), "slow enough to tell: {of_itself:?}");
    let (mut r, tx) = finding(core.port, &dir);
    let began = Instant::now();
    until(&mut r, &tx, &["A"], "connected", Runner::connected);
    assert!(began.elapsed() < of_itself + Duration::from_millis(900), "{:?} {of_itself:?}", began.elapsed());
}

#[test]
fn the_home_screen_clock_is_in_the_launchers_zone() {
    use nest_ui::clock::Zone;
    use qsys::runner::clock_at;
    // 2026-11-13 21:07:00 UTC: Saturday morning in Tokyo, Friday afternoon in
    // Chicago (standard time again since 1 November).
    let utc_s = 1_794_604_020;
    let tokyo = clock_at(&Zone::parse("JST-9").unwrap(), utc_s);
    assert_eq!((tokyo.hour, tokyo.minute, tokyo.date.as_str()), (6, 7, "Saturday 14 November"));
    let chicago = clock_at(&Zone::parse("CST6CDT,M3.2.0,M11.1.0").unwrap(), utc_s);
    assert_eq!((chicago.hour, chicago.minute, chicago.date.as_str()), (15, 7, "Friday 13 November"));
}

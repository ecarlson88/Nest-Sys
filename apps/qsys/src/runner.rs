//! Running the screen against a Core, whatever shows it: connecting (on a
//! thread of its own, and trying again every RETRY_EVERY while the Core
//! cannot be reached), then talking to it from another thread (sending what
//! the ring sets, polling, keeping the connection alive), so that the ring
//! and the screen never wait on the network,
//! discovering the design, sending what the ring and click do, following
//! the Core's changes, keeping the clock and the settings, and drawing.
//!
//! A front end (the simulator's browser page, the unit's framebuffer) feeds
//! in the ring's turns and the click's presses and shows [`Runner::canvas`]
//! whenever [`Runner::step`] says it holds a new frame.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::qrc::discover::{listen, Announced, Heard};
use crate::qrc::{Change, Client, Qrc, Transport, DEFAULT_PORT, PREFIX};
use serde_json::Value;

use crate::app::{App, Clock, Set, Settings};
use crate::canvas::{Canvas, Weight, FACE};
use crate::input::{Button, Event, ListGear};
use crate::link::{self, Failed, Link, Saved, View};
use crate::render::{status, Renderer};
use nest_ui::clock::{self, Zone};
use nest_ui::look::{exit_arc, exit_progress, C, DIM};

const POLL_EVERY: Duration = Duration::from_millis(200);
const NOOP_EVERY: Duration = Duration::from_secs(20);
const RETRY_EVERY: Duration = Duration::from_secs(2);
/// For this long after the ring sets a control, the Core's reports of it
/// are not shown: they can be of a value set before, still on its way
/// (the unit's Wi-Fi round trip alone can be 100 ms), and would pull the
/// level back while it turns.
const ECHO_MS: u64 = 800;

/// Where the Core is and how to reach it, and where settings are kept. With
/// no host, Cores are looked for, and the one chosen kept in core_file.
#[derive(Clone, Debug)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: String,
    pub prefix: String,
    /// The file Settings are kept in.
    pub settings: String,
    /// The file the chosen Core is kept in: core.json beside Settings'.
    pub core_file: String,
    /// Whether the front end drives the backlight (app::App::owns_backlight).
    pub backlight: bool,
    /// The launcher's brightness, as a part of the backlight's full
    /// (app::App::brightness).
    pub brightness: f32,
    /// The launcher's screen-off delay in seconds, None for never
    /// (`NEST_SCREEN_OFF`).
    pub screen_off_s: Option<u64>,
    /// The launcher's time zone (`TZ`), for the home screen's clock.
    pub zone: Zone,
    /// The launcher's Sounds: ticks for the ring and click (`NEST_SOUNDS`).
    pub sounds: bool,
    /// What leaving by a long hold goes back to, said on the way out.
    pub leaving: String,
}

impl Config {
    pub fn new(host: &str, settings: &str) -> Config {
        Config {
            host: host.to_owned(),
            port: DEFAULT_PORT,
            user: None,
            password: String::new(),
            prefix: PREFIX.to_owned(),
            settings: settings.to_owned(),
            core_file: Config::core_beside(settings),
            backlight: true,
            brightness: 1.0,
            screen_off_s: Some(nest_ui::env::SCREEN_OFF_DEFAULT_S),
            zone: Zone::utc(),
            sounds: true,
            leaving: "Back to the thermostat".to_owned(),
        }
    }

    fn core_beside(settings: &str) -> String {
        std::path::Path::new(settings).with_file_name("core.json").to_string_lossy().into_owned()
    }

    /// Takes one command-line option shared by every front end (--port,
    /// --user, --password, --prefix, --settings) and its value; false if
    /// `arg` is not one of them.
    pub fn option(&mut self, arg: &str, value: &mut dyn FnMut() -> Result<String, String>) -> Result<bool, String> {
        match arg {
            "--port" => self.port = value()?.parse().map_err(|e| format!("--port: {e}"))?,
            "--user" => self.user = Some(value()?),
            "--password" => self.password = value()?,
            "--prefix" => self.prefix = value()?,
            "--settings" => {
                self.settings = value()?;
                self.core_file = Config::core_beside(&self.settings);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub use nest_ui::input::Input;

/// What the Core's thread reports to the main loop.
enum Report {
    Changes(Vec<Change>),
    /// The Core's EngineStatus params (design name, state, ...).
    Engine(Value),
    /// The connection is gone, and why; the thread has ended.
    Lost(String),
}

/// A connection to the Core and the screen built from what it reported.
/// The connection itself belongs to its thread (`talk`).
struct Session {
    app: App,
    /// Where the Core is.
    host: String,
    /// The Core's last EngineStatus params (design name, state, ...).
    engine: Value,
    /// This unit's address on the connection, for the Network page.
    local: Option<IpAddr>,
    /// Turns to steps where the ring moves through a list.
    gear: ListGear,
    /// Values for the Core's thread to send.
    sets: Sender<Vec<Set>>,
    reports: Receiver<Report>,
    /// When the ring last set each control, by (component, control).
    recent: HashMap<(String, String), u64>,
}

/// What the Network page shows.
fn network_rows(c: &Config, s: &Session) -> Vec<(String, String)> {
    let mut rows = vec![("Core".to_owned(), format!("{}:{}", s.host, c.port))];
    if let Some(name) = &s.app.core {
        rows.insert(0, ("Core".into(), name.clone()));
        rows[1].0 = "Address".into();
    }
    if let Some(local) = s.local {
        rows.push(("This unit".into(), local.to_string()));
    }
    if let Some(design) = s.engine.get("DesignName").and_then(Value::as_str) {
        let emulated = s.engine.get("IsEmulator").and_then(Value::as_bool) == Some(true);
        rows.push(("Design".into(), if emulated { format!("{design} (emulated)") } else { design.to_owned() }));
    }
    if let Some(state) = s.engine.get("State").and_then(Value::as_str) {
        rows.push(("Core state".into(), state.to_owned()));
    }
    rows
}

/// The latest EngineStatus among the Core's unasked messages, if any.
fn engine_status(q: &mut Qrc<TcpStream>) -> Option<Value> {
    q.client
        .take_notifications()
        .into_iter()
        .filter(|m| m.get("method").and_then(Value::as_str) == Some("EngineStatus"))
        .map(|m| m.get("params").cloned().unwrap_or(Value::Null))
        .next_back()
}

/// The time in `zone` as the home screen shows it.
pub fn clock_now(zone: &Zone) -> Clock {
    let utc_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    clock_at(zone, utc_s)
}

/// The time in `zone` at `utc_s`, as the home screen shows it.
pub fn clock_at(zone: &Zone, utc_s: i64) -> Clock {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let l: clock::Local = zone.local(utc_s);
    Clock {
        hour: l.hour.into(),
        minute: l.minute.into(),
        date: format!("{} {} {}", DAYS[l.weekday as usize % 7], l.day, MONTHS[(l.month.clamp(1, 12) - 1) as usize]),
    }
}

pub fn load_settings(path: &str) -> Settings {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map_or_else(Settings::default, |v| Settings::from_json(&v))
}

pub fn save_settings(path: &str, settings: &Settings) {
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&settings.to_json()).unwrap_or_default();
    if let Err(e) = std::fs::write(path, text + "\n") {
        eprintln!("{path}: {e}");
    }
}

/// Why a request failed, by how far it had got. QSC's documentation gives 10
/// (logon required) and -32604 (standby); what a wrong login is answered with
/// it does not say. No real Core with users has been tried: what one does
/// differently is for here alone.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Connecting,
    LoggingIn,
    /// The first request, with no login sent.
    First,
    /// The rest, with or without a login sent before.
    After {
        login: bool,
    },
}

fn failed(e: &crate::qrc::Error, step: Step) -> Failed {
    use crate::qrc::Error::Rpc;
    match (e, step) {
        (Rpc { code: -32604, .. }, _) => Failed::Standby,
        (Rpc { .. }, Step::LoggingIn) | (Rpc { code: 10, .. }, Step::After { login: true }) => Failed::Refused,
        (_, Step::LoggingIn | Step::After { login: true }) => Failed::Unclear,
        (Rpc { .. }, Step::First) | (Rpc { code: 10, .. }, _) => Failed::LoginNeeded,
        // Not its text: that is the Core's to choose.
        (Rpc { method, code, .. }, _) => Failed::Other(format!("{method}: error {code}")),
        (e, _) => Failed::Other(e.to_string()),
    }
}

/// How long the name of the Core being connected to shows at least, so that
/// it can be read however quick the connecting is.
const READ_MS: u64 = 1_500;
/// How long finding out what a design holds may take, all in all.
const CONNECT_MAX: Duration = Duration::from_secs(30);

/// Connects, discovers the design and follows its controls, then hands
/// the connection to a thread of its own.
fn connect(c: &Config, host: &str, login: Option<(String, String)>) -> Result<Session, Failed> {
    let after = Step::After { login: login.is_some() };
    let mut q =
        Qrc::new(Client::connect(host, c.port, Duration::from_secs(3)).map_err(|e| failed(&e, Step::Connecting))?);
    q.client.give_up_at(Some(Instant::now() + CONNECT_MAX));
    if let Some((user, pin)) = &login {
        q.client.logon(user, pin).map_err(|e| failed(&e, Step::LoggingIn))?;
    }
    let first = if login.is_some() { after } else { Step::First };
    q.client.components().map_err(|e| failed(&e, first))?;
    let app = App::new(q.list(&c.prefix).map_err(|e| failed(&e, after))?, &c.prefix);
    for (component, controls) in app.watched() {
        let names: Vec<&str> = controls.iter().map(String::as_str).collect();
        q.subscribe(&component, &names).map_err(|e| failed(&e, after))?;
    }
    // Only a Core that is followed is connected to.
    let changes = q.poll().map_err(|e| failed(&e, after))?;
    q.client.give_up_at(None);
    let engine = engine_status(&mut q).unwrap_or(Value::Null);
    let local = q.client.get_ref().local_addr().ok().map(|a| a.ip());
    let (sets, to_send) = mpsc::channel();
    let (report, reports) = mpsc::channel();
    let _ = report.send(Report::Changes(changes));
    std::thread::spawn(move || talk(q, to_send, report));
    let mut s = Session {
        app,
        host: host.to_owned(),
        engine,
        local,
        gear: ListGear::default(),
        sets,
        reports,
        recent: HashMap::new(),
    };
    s.app.network = network_rows(c, &s);
    Ok(s)
}

/// Whether an error means the connection is gone (rather than the Core
/// refusing one request).
fn lost(e: &crate::qrc::Error) -> bool {
    !matches!(e, crate::qrc::Error::Rpc { .. })
}

/// The Core's thread: sends the values it is given (the latest of each
/// control, when several wait), polls every POLL_EVERY and keeps the
/// connection alive, reporting what comes back. Ends when the connection
/// is lost, or when the session is dropped.
fn talk(mut q: Qrc<TcpStream>, to_send: Receiver<Vec<Set>>, report: Sender<Report>) {
    let mut last_poll = Instant::now() - POLL_EVERY;
    let mut last_noop = Instant::now();
    let result: crate::qrc::Result<()> = (|| loop {
        let mut pending: BTreeMap<(String, String), Set> = BTreeMap::new();
        match to_send.recv_timeout(POLL_EVERY.saturating_sub(last_poll.elapsed())) {
            Ok(sets) => {
                for set in sets.into_iter().chain(to_send.try_iter().flatten()) {
                    pending.insert((set.component.clone(), set.control.clone()), set);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        for set in pending.into_values() {
            if let Err(e) = q.set(&set.component, &set.control, set.value) {
                if lost(&e) {
                    return Err(e);
                }
                eprintln!("{}.{}: {e}", set.component, set.control);
            }
        }
        if last_poll.elapsed() >= POLL_EVERY {
            last_poll = Instant::now();
            let changes = q.poll()?;
            if !changes.is_empty() && report.send(Report::Changes(changes)).is_err() {
                return Ok(());
            }
        }
        if last_noop.elapsed() >= NOOP_EVERY {
            last_noop = Instant::now();
            q.client.noop()?;
        }
        if let Some(engine) = engine_status(&mut q) {
            if report.send(Report::Engine(engine)).is_err() {
                return Ok(());
            }
        }
    })();
    if let Err(e) = result {
        let _ = report.send(Report::Lost(e.to_string()));
    }
}

/// One round: the inputs, the values they set (handed to the Core's
/// thread), and what that thread reported. Err if the Core is lost.
fn exchange(c: &Config, s: &mut Session, events: Vec<Event>, t: u64) -> Result<bool, String> {
    let mut dirty = s.app.tick(t);
    // A dial's turns are sent as one value per round.
    let mut sets: BTreeMap<(String, String), Set> = BTreeMap::new();
    for mut ev in events {
        match ev {
            Event::Down => s.gear.clear(),
            Event::Turn(n) if s.app.turns_scroll_a_list() => match s.gear.feed(n) {
                0 => {
                    dirty = true;
                    continue;
                }
                steps => ev = Event::Turn(steps),
            },
            _ => {}
        }
        for set in s.app.handle(ev, t) {
            sets.insert((set.component.clone(), set.control.clone()), set);
        }
        dirty = true;
    }
    if !sets.is_empty() {
        for key in sets.keys() {
            s.recent.insert(key.clone(), t);
        }
        if s.sets.send(sets.into_values().collect()).is_err() {
            return Err("the connection to the Core ended".into());
        }
    }
    s.recent.retain(|_, at| t.saturating_sub(*at) < ECHO_MS);
    loop {
        match s.reports.try_recv() {
            Ok(Report::Changes(changes)) => {
                for ch in changes {
                    let key = (ch.component.clone().unwrap_or_default(), ch.name.clone());
                    if !s.recent.contains_key(&key) {
                        s.app.apply(&ch);
                        dirty = true;
                    }
                }
            }
            Ok(Report::Engine(engine)) => {
                s.engine = engine;
                s.app.network = network_rows(c, s);
                dirty = true;
            }
            Ok(Report::Lost(why)) => return Err(why),
            Err(TryRecvError::Empty) => return Ok(dirty),
            Err(TryRecvError::Disconnected) => return Err("the connection to the Core ended".into()),
        }
    }
}

pub struct Runner {
    config: Config,
    start: Instant,
    button: Button,
    events: Vec<Event>,
    /// When the ring or click was last used, for the backlight while no
    /// session is up (the app keeps its own).
    last_input_ms: u64,
    session: Option<Session>,
    /// A connection being made, on its own thread.
    connecting: Option<Receiver<Result<Session, Failed>>>,
    /// Which Core to connect to, when none is configured.
    link: Option<Link>,
    heard: Heard,
    /// What the Cores announce, while that is wanted.
    source: Option<Receiver<(Announced, IpAddr)>>,
    /// Ends the listening; None when the source is not ours to end.
    listening: Option<Arc<AtomicBool>>,
    own_source: bool,
    /// When connecting to a Core that was found began.
    connecting_ms: u64,
    link_gear: ListGear,
    /// The page last drawn.
    shown: Option<View>,
    /// A press that only lit the screen up is not acted on when let go.
    waking: bool,
    sounds: Vec<crate::app::Sound>,
    /// What was last logged: a try every 2 s would fill the unit's memory.
    logged_target: String,
    logged_trouble: String,
    /// A configured login was refused: it is not sent again.
    stopped: bool,
    /// The screen to come back to after a reconnect, by component.
    last_screen: Option<String>,
    next_try: Instant,
    trouble: String,
    saved: Settings,
    renderer: Renderer,
    dirty: bool,
    animating: bool,
    /// A long hold asked to leave (on the Controls list, or while no
    /// session is up); the front end stops when it sees it.
    quit: bool,
    /// While the click is held with no session up: when it became a hold.
    exit_hold: Option<u64>,
    /// The face as last drawn.
    pub canvas: Canvas,
}

impl Runner {
    /// With what the Cores announce coming from `source` rather than from
    /// the network (for tests).
    pub fn with_source(config: Config, source: Receiver<(Announced, IpAddr)>) -> Runner {
        Runner { source: Some(source), own_source: false, ..Runner::new(config) }
    }

    pub fn new(config: Config) -> Runner {
        let saved = load_settings(&config.settings);
        let link = config.host.is_empty().then(|| Link::new(link::load(&config.core_file)));
        let discovering = link.is_some();
        let now = Instant::now();
        Runner {
            config,
            start: now,
            button: Button::default(),
            events: Vec::new(),
            last_input_ms: 0,
            session: None,
            connecting: None,
            link,
            heard: Heard::default(),
            source: None,
            listening: None,
            own_source: true,
            connecting_ms: 0,
            link_gear: ListGear::default(),
            shown: None,
            waking: false,
            sounds: Vec::new(),
            stopped: false,
            logged_target: String::new(),
            logged_trouble: String::new(),
            last_screen: None,
            next_try: now,
            trouble: if discovering { String::new() } else { "Starting".into() },
            saved,
            renderer: Renderer::new(),
            dirty: true,
            animating: false,
            quit: false,
            exit_hold: None,
            canvas: Canvas::new(FACE),
        }
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// What the ring or click just did.
    pub fn input(&mut self, input: Input) {
        let t = self.now_ms();
        // While the screen is off and no app to see to it, the first input
        // only lights it.
        let off = self.session.is_none()
            && self.config.backlight
            && crate::app::screen_off(self.config.screen_off_s, t.saturating_sub(self.last_input_ms));
        self.last_input_ms = t;
        if off {
            self.waking = input == Input::Down;
            if input != Input::Down {
                return;
            }
        }
        match input {
            Input::Turn(n) => self.events.push(Event::Turn(n)),
            Input::Down => self.events.extend(self.button.down(t)),
            Input::Up => self.events.extend(self.button.up(t)),
        }
    }

    /// Whether a session with the Core is up.
    pub fn connected(&self) -> bool {
        self.session.is_some()
    }

    /// The screen's state, while connected.
    pub fn app(&self) -> Option<&App> {
        self.session.as_ref().map(|s| &s.app)
    }

    /// The backlight now, as a part of its full brightness (app::App::
    /// backlight). Without a session, the launcher's brightness until the
    /// screen-off delay passes.
    pub fn backlight(&self) -> f32 {
        let t = self.now_ms();
        match &self.session {
            Some(s) => s.app.backlight(t),
            None if crate::app::screen_off(self.config.screen_off_s, t.saturating_sub(self.last_input_ms)) => 0.0,
            None => self.config.brightness,
        }
    }

    /// The sounds the app left since last taken (app::Sound), for a front
    /// end that can play them.
    pub fn take_sounds(&mut self) -> Vec<crate::app::Sound> {
        let mut sounds = std::mem::take(&mut self.sounds);
        sounds.extend(self.session.as_mut().map(|s| s.app.take_sounds()).unwrap_or_default());
        sounds
    }

    /// Draws the frame to leave on the display when leaving by a long hold,
    /// until what it goes back to (Config::leaving) draws over it.
    pub fn draw_exiting(&mut self) {
        status(&mut self.canvas, "Exiting…", &self.config.leaving);
    }

    /// Whether a long hold asked to leave the surface (front ends that can
    /// stop, the unit's, do; the screen goes back to what was there).
    pub fn quit(&self) -> bool {
        self.quit
    }

    /// Which Core to connect to, when none is configured.
    pub fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }

    /// Starts and stops listening as it is wanted, and takes what was heard.
    fn hear(&mut self, t: u64) {
        let Some(link) = &self.link else { return };
        if self.heard.wanted.as_deref() != link.name() {
            self.heard.wanted = link.name().map(str::to_owned);
        }
        if self.own_source {
            match (link.listening(), &self.listening) {
                (true, None) => {
                    let stop = Arc::new(AtomicBool::new(false));
                    self.source = Some(listen(stop.clone()));
                    self.listening = Some(stop);
                }
                (false, Some(stop)) => {
                    stop.store(true, Ordering::SeqCst);
                    self.listening = None;
                    self.source = None;
                }
                _ => {}
            }
        }
        for (said, addr) in self.source.iter().flat_map(|s| s.try_iter().take(64)) {
            self.heard.hear(said, addr, t);
        }
    }

    /// Takes the inputs meant for choosing and logging in.
    fn link_events(&mut self, events: &[Event], t: u64) {
        let Some(link) = &mut self.link else { return };
        for &ev in events {
            if self.waking {
                // Let go: what comes after is meant.
                self.waking = !matches!(ev, Event::Click) && !(ev == Event::Up && !events.contains(&Event::Click));
                continue;
            }
            let ev = match ev {
                Event::Down => {
                    self.link_gear.clear();
                    ev
                }
                Event::Turn(n) => match self.link_gear.feed(n) {
                    0 => continue,
                    steps => Event::Turn(steps),
                },
                ev => ev,
            };
            let before = link.view();
            link.handle(ev, t);
            if self.config.sounds {
                use crate::app::Sound;
                match ev {
                    Event::Turn(_) if matches!(before, View::List { .. } | View::Name { .. } | View::Pin { .. }) => {
                        self.sounds.push(if link.view() == before { Sound::End } else { Sound::Tick });
                    }
                    Event::Click => self.sounds.push(Sound::Click),
                    _ => {}
                }
            }
        }
    }

    fn remember(&self, s: &Saved) {
        if let Err(e) = link::save(&self.config.core_file, s) {
            eprintln!("{}: {e}", self.config.core_file);
        }
    }

    /// Whether something is moving on screen, so step is wanted again soon.
    pub fn animating(&self) -> bool {
        self.animating
    }

    /// A round of work: connects if need be, acts on the inputs since the
    /// last step, talks to the Core and draws. Returns whether `canvas`
    /// holds a new frame to show.
    pub fn step(&mut self) -> bool {
        let t = self.now_ms();
        let mut events = std::mem::take(&mut self.events);
        events.extend(self.button.tick(t));

        self.hear(t);
        // The list opened from Settings has the ring, unless the screen is
        // only to be woken.
        if self.link.as_ref().is_some_and(Link::choosing) {
            // Idle, its first input only wakes it, and no press is left over.
            if self.session.as_ref().is_some_and(|s| s.app.idle) && !events.is_empty() {
                events.truncate(1);
                self.waking = events[0] == Event::Down;
            } else if let Some(s) = &mut self.session {
                s.app.set_waking(false);
                if !events.is_empty() {
                    s.app.last_input_ms = t;
                }
                let events = std::mem::take(&mut events);
                self.link_events(&events, t);
            }
        }
        if self.session.is_none() {
            let for_link = std::mem::take(&mut events);
            // Nothing to show but finding the Core: a long hold leaves.
            for ev in &for_link {
                match ev {
                    Event::Hold => self.exit_hold = Some(t),
                    Event::Up => self.exit_hold = None,
                    Event::LongHold => self.quit = true,
                    _ => continue,
                }
                self.dirty = true;
            }
            self.link_events(&for_link, t);
        }
        self.connect_step(t);

        if let Some(s) = &mut self.session {
            let clock = clock_now(&self.config.zone);
            if s.app.clock != clock {
                s.app.clock = clock;
                self.dirty |= s.app.idle;
            }
            match exchange(&self.config, s, events, t) {
                Ok(changed) => {
                    self.dirty |= changed;
                    self.quit |= s.app.quit;
                    if std::mem::take(&mut s.app.choose_core) {
                        if let Some(link) = &mut self.link {
                            link.choose(t);
                            self.waking = false;
                        }
                    }
                    if s.app.settings != self.saved {
                        self.saved = s.app.settings.clone();
                        save_settings(&self.config.settings, &self.saved);
                    }
                }
                Err(e) => {
                    eprintln!("lost the Core: {e}; reconnecting");
                    self.last_screen = s.app.current().map(|sc| sc.component.name.clone());
                    self.trouble = e;
                    self.session = None;
                    if let Some(link) = &mut self.link {
                        link.lost(t);
                    }
                    self.next_try = Instant::now() + RETRY_EVERY / 2;
                    self.dirty = true;
                }
            }
        }

        let page = match &self.link {
            Some(link) if self.session.is_none() || link.choosing() => Some(link.view()),
            _ => None,
        };
        if page != self.shown {
            self.shown.clone_from(&page);
            self.dirty = true;
        }
        if !(self.dirty || self.animating) {
            return false;
        }
        if let Some(view) = &page {
            let connected = self.session.is_some();
            self.animating = self.exit_hold.is_some() && !connected;
            self.renderer.link(view, &self.trouble, &mut self.canvas, t);
            let hint = match view {
                View::Name { .. } | View::Pin { .. } => "Hold to go back",
                _ if connected => "Hold to go back",
                _ => "Hold to exit",
            };
            match self.exit_hold {
                Some(at) if !connected => {
                    exit_arc(&mut self.canvas, exit_progress(at, t), "Keep holding to exit");
                }
                _ => self.canvas.text_centred(C, 400.0, hint, 19.0, Weight::Regular, 300.0, DIM),
            }
            self.dirty = false;
            return true;
        }
        match &self.session {
            Some(s) => self.animating = self.renderer.frame(&s.app, &mut self.canvas, t),
            None => {
                self.animating = self.exit_hold.is_some();
                let c = &self.config;
                status(&mut self.canvas, "Connecting…", &format!("{}:{} — {}", c.host, c.port, self.trouble));
                match self.exit_hold {
                    Some(at) => exit_arc(&mut self.canvas, exit_progress(at, t), "Keep holding to exit"),
                    None => self.canvas.text_centred(C, 400.0, "Hold to exit", 19.0, Weight::Regular, 300.0, DIM),
                }
            }
        }
        self.dirty = false;
        true
    }

    fn start_connecting(&mut self, host: String, login: Option<(String, String)>) {
        let (tx, rx) = mpsc::channel();
        let config = self.config.clone();
        std::thread::spawn(move || {
            let _ = tx.send(connect(&config, &host, login));
        });
        self.connecting = Some(rx);
    }

    /// Starts connecting when it is time to, and takes the outcome once
    /// the thread has it; neither waits.
    fn connect_step(&mut self, t: u64) {
        if let Some(link) = &mut self.link {
            link.tick(&self.heard.cores(t), t);
            if let Some(target) = link.take_target() {
                // Another was chosen: the one there is let go of.
                if self.session.take().is_some() {
                    self.last_screen = None;
                }
                self.trouble.clear();
                let line = format!("connecting to {} at {}", target.name, target.host);
                if self.logged_target != line {
                    println!("{line}");
                    self.logged_target = line;
                }
                self.connecting_ms = t;
                self.start_connecting(target.host.to_string(), target.login);
                return;
            }
            if t.saturating_sub(self.connecting_ms) < READ_MS {
                return;
            }
        } else if self.session.is_some() {
            return;
        }
        let outcome = match &self.connecting {
            None if self.link.is_none() && !self.stopped && Instant::now() >= self.next_try => {
                let login = self.config.user.clone().map(|u| (u, self.config.password.clone()));
                self.start_connecting(self.config.host.clone(), login);
                return;
            }
            None => return,
            Some(rx) => match rx.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err(Failed::Other("connecting failed unexpectedly".into())),
            },
        };
        self.connecting = None;
        self.take_session(outcome, t);
    }

    fn take_session(&mut self, outcome: Result<Session, Failed>, t: u64) {
        let c = &self.config;
        match outcome {
            Ok(mut s) => {
                println!("connected to {}:{}: {} screens", s.host, c.port, s.app.screens.len());
                if let Some(link) = &mut self.link {
                    let new = link.connected(t);
                    s.app.core = link.name().map(str::to_owned);
                    s.app.network = network_rows(&self.config, &s);
                    if let Some(new) = new {
                        self.remember(&new);
                    }
                }
                // Connecting is not a time without input for the app's clock.
                s.app.last_input_ms = self.last_input_ms;
                // A press that lit the screen is not acted on when let go.
                s.app.set_waking(std::mem::take(&mut self.waking));
                self.logged_trouble.clear();
                s.app.settings = self.saved.clone();
                s.app.owns_backlight = self.config.backlight;
                s.app.brightness = self.config.brightness;
                s.app.screen_off_s = self.config.screen_off_s;
                s.app.ring_sounds = self.config.sounds;
                if let Some(name) = &self.last_screen {
                    if let Some(i) = s.app.screens.iter().position(|sc| &sc.component.name == name) {
                        s.app.screen = i;
                        s.app.focus = s.app.screens[i].stops()[0];
                    }
                }
                self.session = Some(s);
                self.exit_hold = None;
            }
            Err(e) => {
                let why = match &e {
                    Failed::Other(why) => why.clone(),
                    Failed::LoginNeeded => "it asks for a login".to_owned(),
                    Failed::Refused => "it refused the login".to_owned(),
                    Failed::Unclear => "its answer to the login is not clear".to_owned(),
                    Failed::Standby => "it is on standby".to_owned(),
                };
                let mut slow = false;
                let host = match &mut self.link {
                    Some(link) => {
                        link.failed(e, t);
                        let forgotten = link.take_forgotten();
                        let name = link.name().unwrap_or_default().to_owned();
                        if let Some(s) = forgotten {
                            self.remember(&s);
                        }
                        name
                    }
                    None => {
                        self.stopped = e == Failed::Refused;
                        slow = e == Failed::Unclear;
                        c.host.clone()
                    }
                };
                let line = format!("cannot reach {host}:{}: {why}; trying again", self.config.port);
                if self.logged_trouble != line {
                    eprintln!("{line}");
                    self.logged_trouble = line;
                }
                self.trouble = why;
                self.next_try =
                    Instant::now() + if slow { Duration::from_millis(link::UNCLEAR_MS) } else { RETRY_EVERY };
            }
        }
        self.dirty = true;
    }
}

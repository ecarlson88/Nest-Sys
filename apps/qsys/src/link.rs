//! Which Core to connect to: found by itself, chosen on the screen, logged in
//! to, remembered (apps/qsys/DISCOVERY.md). The state machine only: what was
//! heard, the time and the ring come in, and what to show and whom to connect
//! to come out. The runner does the connecting and says how it went.
//!
//! Never another Core by itself: only the one remembered, or the only one
//! when none is. And never a login twice: one refused is forgotten until
//! someone enters it again.

use std::io::{self, Write};
use std::net::IpAddr;

use crate::qrc::discover::Core;
use serde_json::{json, Value};

use crate::input::Event;

/// How long a Core must be the only one, with none remembered, to be taken.
const ALONE_MS: u64 = 5_000;
const RETRY_MS: u64 = 2_000;
const STANDBY_MS: u64 = 5_000;
/// A login once accepted and then not answered may be a network that is slow,
/// or a Core that ignores what it refuses: it is not sent often.
/// Nor is one to a Core that is lost as soon as it is connected.
pub const UNCLEAR_MS: u64 = 60_000;
/// The list and the login go back after this long untouched.
const UNTOUCHED_MS: u64 = 60_000;
const TEXT_MAX: usize = 32;

/// The wheel's two keys that are not characters to enter.
pub const DONE: char = '\n';
pub const DELETE: char = '\u{8}';
const NAME_KEYS: &str = "\n\u{8}abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_@";
const PIN_KEYS: &str = "\n\u{8}0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-_@";

/// The Core remembered; user and pin are empty if it asked for none.
#[derive(Clone, PartialEq)]
pub struct Saved {
    pub name: String,
    pub user: String,
    pub pin: String,
}

/// Without the PIN, which must not reach a log.
impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let pin = if self.pin.is_empty() { "no PIN" } else { "a PIN" };
        write!(f, "Saved({}, {}, {pin})", self.name, self.user)
    }
}

/// A Core to connect to.
#[derive(Clone, PartialEq)]
pub struct Target {
    pub name: String,
    pub host: IpAddr,
    /// User and PIN.
    pub login: Option<(String, String)>,
}

/// Without the PIN, which must not reach a log.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let user = self.login.as_ref().map(|(user, _)| user);
        write!(f, "Target({}, {}, {user:?})", self.name, self.host)
    }
}

/// Why connecting failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Failed {
    LoginNeeded,
    /// The login was sent, and the Core said no.
    Refused,
    /// The login was sent, and it failed some other way (no answer, a
    /// hang-up, another error): whether it was refused is not known.
    Unclear,
    /// The backup of a redundant pair, not in use.
    Standby,
    /// Nothing that mattered was sent.
    Other(String),
}

/// One Core in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub note: String,
}

/// What to show.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Looking,
    Waiting(String),
    List { rows: Vec<Row>, at: usize },
    Name { text: String, keys: &'static str, at: usize, key: char },
    Pin { len: usize, shown: Option<char>, keys: &'static str, at: usize, key: char, refused: bool },
    Connecting(String),
}

type Key = (String, IpAddr);

/// The Core it is for: which one, and how to log in.
#[derive(Clone)]
struct Aim {
    name: String,
    /// The address last connected to, or chosen: which of two by its name
    /// it is.
    addr: Option<IpAddr>,
    /// Chosen among several by its name: only ever that address.
    strict: bool,
    login: Option<(String, String)>,
    /// The login has been accepted, now or before.
    accepted: bool,
}

struct List {
    /// The entry shown: its key, as entries come and go around it.
    on: Option<Key>,
    at: usize,
    /// The ring was turned: it is not moved to the Core in use any more.
    moved: bool,
    /// What a press began on: a click acts on that or on nothing.
    pressed: Option<Key>,
}

struct Text {
    user: String,
    pin: String,
    key: usize,
    /// Whether the last character entered is still shown.
    shown: bool,
    refused: bool,
}

enum State {
    /// None remembered: which Core has been the only one, and since when.
    Looking(Option<(Key, u64)>),
    /// For `aim`, when it is heard, from this time on.
    Waiting(u64),
    List(List),
    Name(Text),
    Pin(Text),
    Connecting,
    Connected,
    /// The list, opened from Settings while connected.
    Choosing(List),
}

pub struct Link {
    state: State,
    saved: Option<Saved>,
    aim: Option<Aim>,
    /// The user name last entered, offered the next time.
    user: String,
    cores: Vec<Core>,
    target: Option<Target>,
    forgotten: Option<Saved>,
    touched_ms: u64,
    connected_ms: u64,
}

fn key_of(c: &Core) -> Key {
    (c.said.name.clone(), c.addr)
}

fn login_of(s: &Saved) -> Option<(String, String)> {
    (!s.user.is_empty() && !s.pin.is_empty()).then(|| (s.user.clone(), s.pin.clone()))
}

impl List {
    fn new(on: Option<Key>) -> List {
        List { on, at: 0, moved: false, pressed: None }
    }

    /// Finds its place among the Cores there now.
    fn settle(&mut self, cores: &[Core], aim: Option<&Aim>) {
        let place = |k: &Key| cores.iter().position(|c| key_of(c) == *k);
        let aimed = if self.moved {
            None
        } else {
            aim.and_then(|a| cores.iter().position(|c| c.said.name == a.name && a.addr.is_none_or(|x| x == c.addr)))
                .or_else(|| aim.and_then(|a| cores.iter().position(|c| c.said.name == a.name)))
        };
        self.at =
            aimed.or_else(|| self.on.as_ref().and_then(place)).unwrap_or(self.at.min(cores.len().saturating_sub(1)));
        self.on = cores.get(self.at).map(key_of);
    }

    fn turn(&mut self, n: i32, cores: &[Core]) {
        let last = cores.len().saturating_sub(1) as i64;
        self.at = (self.at as i64 + i64::from(n)).clamp(0, last) as usize;
        self.on = cores.get(self.at).map(key_of);
        self.moved = true;
        self.pressed = None;
    }

    /// Takes an input; the Core clicked, if one was.
    fn handle(&mut self, ev: Event, cores: &[Core]) -> Option<Core> {
        match ev {
            Event::Turn(n) => self.turn(n, cores),
            Event::Down => self.pressed = self.on.clone(),
            Event::Click => {
                let pressed = self.pressed.take()?;
                return cores.iter().find(|c| key_of(c) == pressed).cloned();
            }
            _ => {}
        }
        None
    }

    fn view(&self, cores: &[Core]) -> View {
        let rows = cores
            .iter()
            .map(|c| {
                let mut note = c.said.design.clone();
                if cores.iter().filter(|o| o.said.name == c.said.name).count() > 1 {
                    note = c.addr.to_string();
                }
                let kind = match (c.said.emulator, c.said.primary) {
                    (true, _) => "(emulating)",
                    (_, false) => "(backup)",
                    _ => "",
                };
                Row { name: c.said.name.clone(), note: format!("{note} {kind}").trim().to_owned() }
            })
            .collect();
        View::List { rows, at: self.at }
    }
}

impl Text {
    fn new(user: &str) -> Text {
        Text { user: user.to_owned(), pin: String::new(), key: 0, shown: false, refused: false }
    }

    /// Takes a turn or a click on the wheel of `keys`, for the PIN or the
    /// name; true if it was "done", with something entered.
    fn handle(&mut self, ev: Event, pin: bool) -> bool {
        let keys = if pin { PIN_KEYS } else { NAME_KEYS };
        let text = if pin { &mut self.pin } else { &mut self.user };
        match ev {
            Event::Turn(n) => {
                let len = keys.chars().count() as i64;
                self.key = (self.key as i64 + i64::from(n)).rem_euclid(len) as usize;
                self.shown = false;
            }
            Event::Click => match keys.chars().nth(self.key) {
                Some(DONE) | None => return !text.is_empty(),
                Some(DELETE) => {
                    text.pop();
                    self.shown = false;
                }
                Some(c) if text.chars().count() < TEXT_MAX => {
                    text.push(c);
                    self.shown = true;
                    self.refused = false;
                }
                Some(_) => {}
            },
            _ => {}
        }
        false
    }
}

impl Link {
    pub fn new(saved: Option<Saved>) -> Link {
        let aim = saved.as_ref().map(|s| Aim {
            name: s.name.clone(),
            addr: None,
            strict: false,
            login: login_of(s),
            accepted: true,
        });
        Link {
            state: if aim.is_some() { State::Waiting(0) } else { State::Looking(None) },
            user: saved.as_ref().map(|s| s.user.clone()).unwrap_or_default(),
            saved,
            aim,
            cores: Vec::new(),
            target: None,
            forgotten: None,
            touched_ms: 0,
            connected_ms: 0,
        }
    }

    /// Where it goes when left alone: after its Core, or looking for one.
    fn rest(&mut self, from_ms: u64) {
        self.state = if self.aim.is_some() { State::Waiting(from_ms) } else { State::Looking(None) };
    }

    fn open_list(&mut self, now_ms: u64) {
        let mut list = List::new(None);
        list.settle(&self.cores, self.aim.as_ref());
        self.touched_ms = now_ms;
        self.state = State::List(list);
    }

    fn go(&mut self, host: IpAddr) {
        if let Some(a) = &mut self.aim {
            a.addr = Some(host);
            self.target = Some(Target { name: a.name.clone(), host, login: a.login.clone() });
            self.state = State::Connecting;
        }
    }

    /// Someone chose `c`.
    fn chose(&mut self, c: &Core) {
        // A login is for the Core that accepted it: of two by its name, the
        // one it is known to be; and one not accepted is not carried along.
        let twice = self.twice(&c.said.name);
        let login = match &self.aim {
            Some(a) if a.name == c.said.name => {
                (a.accepted && (!twice || a.addr == Some(c.addr))).then(|| a.login.clone()).flatten()
            }
            _ if twice => None,
            _ => self.saved.as_ref().filter(|s| s.name == c.said.name).and_then(login_of),
        };
        let name = c.said.name.clone();
        self.aim = Some(Aim { name, addr: Some(c.addr), strict: twice, login, accepted: true });
        self.go(c.addr);
    }

    /// Where the Core it is for is now. Of two by its name, the one known to
    /// be it, or neither. A login that was entered goes only to where it was
    /// asked for.
    fn find(&self) -> Option<IpAddr> {
        let aim = self.aim.as_ref()?;
        let mut named = self.cores.iter().filter(|c| c.said.name == aim.name);
        let known = || self.cores.iter().find(|c| c.said.name == aim.name && Some(c.addr) == aim.addr).map(|c| c.addr);
        match (named.next(), named.next()) {
            (Some(one), None) if !aim.strict && aim.accepted => Some(one.addr),
            (Some(_), _) => known(),
            _ => None,
        }
    }

    /// With none remembered: the only Core there is, if it is clear which.
    /// Err if it is for someone to say.
    fn only(&self) -> Result<Option<&Core>, ()> {
        let real: Vec<&Core> = self.cores.iter().filter(|c| !c.said.emulator).collect();
        let real: Vec<&Core> = if real.iter().any(|c| c.said.core) {
            // Other devices do not make it unclear which Core is meant.
            real.into_iter().filter(|c| c.said.core).collect()
        } else {
            real
        };
        let of = if real.is_empty() { self.cores.iter().collect() } else { real };
        match of.as_slice() {
            [] => Ok(None),
            [one]
                if one.said.primary
                    && (one.said.core || one.said.emulator)
                    && self.cores.iter().filter(|c| c.said.name == one.said.name).count() == 1 =>
            {
                Ok(Some(one))
            }
            _ => Err(()),
        }
    }

    /// Time passing, with the Cores heard lately.
    pub fn tick(&mut self, cores: &[Core], now_ms: u64) {
        self.cores = cores.to_vec();
        let untouched = now_ms.saturating_sub(self.touched_ms) >= UNTOUCHED_MS;
        match &mut self.state {
            State::Looking(_) => match self.only() {
                Err(()) => self.open_list(now_ms),
                Ok(None) => self.state = State::Looking(None),
                Ok(Some(c)) => {
                    let c = c.clone();
                    let since = match &self.state {
                        State::Looking(Some((k, t))) if *k == key_of(&c) => *t,
                        // The first look counts from its start.
                        _ => now_ms,
                    };
                    if now_ms.saturating_sub(since) >= ALONE_MS {
                        self.chose(&c);
                    } else {
                        self.state = State::Looking(Some((key_of(&c), since)));
                    }
                }
            },
            State::Waiting(from) if now_ms >= *from => {
                if let Some(host) = self.find() {
                    self.go(host);
                }
            }
            State::List(l) => {
                l.settle(cores, self.aim.as_ref());
                let clear = self.aim.is_none() && !self.cores.is_empty() && untouched && self.only().is_ok();
                if (untouched && self.aim.is_some()) || (cores.is_empty() && self.aim.is_none()) || clear {
                    self.rest(now_ms);
                    // At once, if it is there.
                    if let (State::Waiting(_), Some(host)) = (&self.state, self.find()) {
                        self.go(host);
                    }
                }
            }
            State::Choosing(l) => {
                l.settle(cores, self.aim.as_ref());
                if untouched {
                    self.state = State::Connected;
                }
            }
            State::Name(_) | State::Pin(_) if untouched => self.open_list(now_ms),
            _ => {}
        }
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        self.touched_ms = now_ms;
        let mut state = std::mem::replace(&mut self.state, State::Connecting);
        match (&mut state, ev) {
            (State::Waiting(_), Event::Click) => return self.open_list(now_ms),
            (State::List(l), ev) => {
                if let Some(c) = l.handle(ev, &self.cores) {
                    return self.chose(&c);
                }
            }
            (State::Choosing(_), Event::Hold) => state = State::Connected,
            (State::Choosing(l), ev) => {
                if let Some(c) = l.handle(ev, &self.cores) {
                    let twice = self.twice(&c.said.name);
                    let same =
                        self.aim.as_ref().is_some_and(|a| a.name == c.said.name && (!twice || a.addr == Some(c.addr)));
                    if !same {
                        return self.chose(&c);
                    }
                    state = State::Connected;
                }
            }
            (State::Name(_), Event::Hold) => return self.open_list(now_ms),
            (State::Name(t), ev) => {
                if t.handle(ev, false) {
                    self.user = t.user.clone();
                    state = State::Pin(Text::new(&self.user));
                }
            }
            (State::Pin(t), Event::Hold) => state = State::Name(Text::new(&t.user)),
            (State::Pin(t), ev) => {
                if t.handle(ev, true) {
                    let login = (t.user.clone(), t.pin.clone());
                    if let Some(a) = &mut self.aim {
                        a.login = Some(login);
                        a.accepted = false;
                    }
                    // To where it was asked for, and nowhere else.
                    match self.aim.as_ref().and_then(|a| a.addr) {
                        Some(host) => return self.go(host),
                        // Not there just now: when it is heard again.
                        None => return self.rest(now_ms),
                    }
                }
            }
            _ => {}
        }
        self.state = state;
    }

    fn twice(&self, name: &str) -> bool {
        self.cores.iter().filter(|c| c.said.name == name).count() > 1
    }

    /// The Core to connect to, once.
    pub fn take_target(&mut self) -> Option<Target> {
        self.target.take()
    }

    /// It is connected; what to remember, if that is new.
    pub fn connected(&mut self, now_ms: u64) -> Option<Saved> {
        self.state = State::Connected;
        self.connected_ms = now_ms;
        let a = self.aim.as_mut()?;
        a.accepted = true;
        let (user, pin) = a.login.clone().unwrap_or_default();
        let now = Saved { name: a.name.clone(), user, pin };
        if self.saved.as_ref() == Some(&now) {
            return None;
        }
        self.saved = Some(now.clone());
        Some(now)
    }

    /// Connecting failed.
    pub fn failed(&mut self, why: Failed, now_ms: u64) {
        let sent = self.aim.as_ref().is_some_and(|a| a.login.is_some());
        let accepted = self.aim.as_ref().is_some_and(|a| a.accepted);
        match why {
            Failed::Other(_) => self.state = State::Waiting(now_ms + RETRY_MS),
            Failed::Standby if accepted || !sent => self.state = State::Waiting(now_ms + STANDBY_MS),
            Failed::Unclear if accepted => self.state = State::Waiting(now_ms + UNCLEAR_MS),
            Failed::LoginNeeded if !sent => {
                self.touched_ms = now_ms;
                self.state = State::Name(Text::new(&self.user));
            }
            // One just entered that fails any way at all, once sent.
            Failed::LoginNeeded | Failed::Refused | Failed::Unclear | Failed::Standby => {
                let name = self.aim.as_ref().map(|a| a.name.clone());
                let login = self.aim.as_mut().and_then(|a| {
                    a.accepted = true;
                    a.login.take()
                });
                if let Some((user, _)) = login {
                    self.user = user;
                }
                // Nor is it taken from what was remembered.
                if let Some(s) = self.saved.as_mut().filter(|s| Some(&s.name) == name.as_ref()) {
                    s.pin.clear();
                    self.forgotten = Some(s.clone());
                }
                self.touched_ms = now_ms;
                self.state = State::Pin(Text { refused: true, ..Text::new(&self.user) });
            }
        }
    }

    /// What to remember in place of a login that was refused, once: it is
    /// not to be sent again after a restart either.
    pub fn take_forgotten(&mut self) -> Option<Saved> {
        self.forgotten.take()
    }

    /// The connection is gone.
    pub fn lost(&mut self, now_ms: u64) {
        let logged_in = self.aim.as_ref().is_some_and(|a| a.login.is_some());
        let soon = now_ms.saturating_sub(self.connected_ms) < ALONE_MS;
        let wait = if logged_in && soon { UNCLEAR_MS } else { RETRY_MS };
        match std::mem::replace(&mut self.state, State::Waiting(now_ms + wait)) {
            // Someone is at the list: it stays open.
            State::Choosing(l) => self.state = State::List(l),
            State::Connected => {}
            // Not connected: nothing was lost.
            other => self.state = other,
        }
    }

    /// Opens the list from Settings.
    pub fn choose(&mut self, now_ms: u64) {
        if matches!(self.state, State::Connected) {
            self.touched_ms = now_ms;
            self.cores.clear();
            self.state = State::Choosing(List::new(None));
        }
    }

    /// Whether the list is open over a connection still up.
    pub fn choosing(&self) -> bool {
        matches!(self.state, State::Choosing(_))
    }

    /// Whether what the Cores announce is wanted.
    pub fn listening(&self) -> bool {
        !matches!(self.state, State::Connected)
    }

    /// The name of the Core it is for.
    pub fn name(&self) -> Option<&str> {
        self.aim.as_ref().map(|a| a.name.as_str())
    }

    pub fn view(&self) -> View {
        let name = || self.name().unwrap_or_default().to_owned();
        let key = |keys: &str, at: usize| keys.chars().nth(at).unwrap_or(DONE);
        match &self.state {
            State::Looking(_) => View::Looking,
            State::Waiting(_) => View::Waiting(name()),
            State::List(l) | State::Choosing(l) => l.view(&self.cores),
            State::Name(t) => {
                View::Name { text: t.user.clone(), keys: NAME_KEYS, at: t.key, key: key(NAME_KEYS, t.key) }
            }
            State::Pin(t) => View::Pin {
                len: t.pin.chars().count(),
                shown: t.pin.chars().last().filter(|_| t.shown),
                keys: PIN_KEYS,
                at: t.key,
                key: key(PIN_KEYS, t.key),
                refused: t.refused,
            },
            State::Connecting | State::Connected => View::Connecting(name()),
        }
    }
}

/// The Core remembered in `path`, if there is one that can be read.
pub fn load(path: &str) -> Option<Saved> {
    let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let s = Saved { name: text("name"), user: text("user"), pin: text("pin") };
    (!s.name.is_empty()).then_some(s)
}

/// Remembers it in `path`, for root's eyes only, through a new file on the
/// flash before it takes the old one's place: a power cut leaves one or the
/// other whole.
pub fn save(path: &str, s: &Saved) -> io::Result<()> {
    let new = format!("{path}.new");
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    // Made anew, so that its mode is the one given here.
    match std::fs::remove_file(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&new)?;
    let v = json!({"name": s.name, "user": s.user, "pin": s.pin});
    f.write_all(format!("{v:#}\n").as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&new, path)?;
    // The new name is on the flash too once its folder is.
    #[cfg(unix)]
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

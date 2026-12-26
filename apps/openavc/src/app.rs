//! What the screen shows and what the ring and click do, apart from the
//! network and the display. Time comes in as milliseconds since the start.
//!
//! On a page the ring moves between its controls and, after the last, a
//! Pages stop, and round again. A click acts on the control; one on the
//! Pages stop, or a hold anywhere, opens the list of pages, which ends with
//! Change server. A page that is a level and its mute is a volume knob: the
//! ring sets it at once. [`edit`] has the levels and choices.
//!
//! A button that acts while held is down as long as the click is, and holds
//! mean nothing then. Every other button fires on a click, so that holding
//! to go back never presses one.

mod edit;

pub use edit::Edit;

use crate::net::{FromServer, ToServer};
use crate::page::{Control, Kind, Page};
use crate::reading::{read, Reading};
use crate::rules::State;
use edit::Turned;
use nest_ui::input::{Event, ListGear};
use nest_ui::look;
use nest_ui::Sound;
use serde_json::Value;

/// How long the page stays up without its connection.
const LOST_MS: u64 = 2_000;
/// How long a refusal is shown.
const MESSAGE_MS: u64 = 3_000;
/// The most state kept; keys past it are not taken.
pub const KEYS_MAX: usize = 50_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    /// The index of the control in its page.
    Control(usize),
    /// After the last control: opens the list of pages.
    Pages,
    /// The page is a volume knob.
    Volume,
}

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// The phone's page gives the server's address.
    Setup,
    Connecting,
    Waiting {
        code: String,
        space: String,
    },
    Problem {
        title: String,
        detail: String,
    },
    Reconnecting,
    NoPages,
    /// The list of pages, on one of them or, after the last, Change server.
    List {
        at: usize,
    },
    Page {
        page: usize,
        stop: Stop,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Link {
    Connecting,
    Waiting { code: String, space: String },
    Problem { title: &'static str, detail: &'static str },
    Up,
    Lost { since: u64 },
}

/// A button down because the click is.
struct Held {
    id: String,
    repeat_ms: Option<u64>,
    next_ms: u64,
}

pub struct App {
    server: Option<String>,
    setup: bool,
    link: Link,
    /// Whether the pages have come since the server was chosen.
    known: bool,
    pages: Vec<Page>,
    state: State,
    /// The ID of the page shown, or to show once it comes.
    page: Option<String>,
    /// The control the ring is on, by ID; None for the Pages stop.
    focus: Option<String>,
    /// Where it was, to stay near when it goes.
    focus_at: usize,
    list: Option<usize>,
    open: Option<Edit>,
    /// The value of the choice an open list is on, to find it again.
    choice: Option<Value>,
    turned: Option<Turned>,
    unmuted_ms: Option<u64>,
    held: Option<Held>,
    /// The press going on has done its work, or only woke the screen.
    spent: bool,
    down: bool,
    /// What the click went down on.
    pressed_on: String,
    /// When a hold towards leaving began.
    hold_ms: Option<u64>,
    gear: ListGear,
    message: Option<(String, u64)>,
    screen_off_ms: Option<u64>,
    input_ms: u64,
    now_ms: u64,
    lit: bool,
    sent: Vec<ToServer>,
    sounds: Vec<Sound>,
    page_to_save: Option<String>,
    quit: bool,
}

impl App {
    /// `page` is the one used last; `screen_off_ms` None keeps the screen on.
    pub fn new(server: Option<String>, page: Option<String>, screen_off_ms: Option<u64>, now_ms: u64) -> App {
        App {
            server,
            setup: false,
            link: Link::Connecting,
            known: false,
            pages: Vec::new(),
            state: State::new(),
            page,
            focus: None,
            focus_at: 0,
            list: None,
            open: None,
            choice: None,
            turned: None,
            unmuted_ms: None,
            held: None,
            spent: false,
            down: false,
            pressed_on: String::new(),
            hold_ms: None,
            gear: ListGear::default(),
            message: None,
            screen_off_ms,
            input_ms: now_ms,
            now_ms,
            lit: true,
            sent: Vec::new(),
            sounds: Vec::new(),
            page_to_save: None,
            quit: false,
        }
    }

    pub fn server(&self) -> Option<&str> {
        self.server.as_deref()
    }

    /// Whether the phone's page is wanted.
    pub fn wants_setup(&self) -> bool {
        self.setup || self.server.is_none()
    }

    /// A server was chosen: everything from the one before goes.
    pub fn set_server(&mut self, server: String, now_ms: u64) {
        let page = self.page.take();
        *self = App { input_ms: now_ms, ..App::new(Some(server), page, self.screen_off_ms, now_ms) };
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn open(&self) -> Option<&Edit> {
        self.open.as_ref()
    }

    /// The button the click holds down.
    pub fn held(&self) -> Option<&str> {
        self.held.as_ref().map(|h| h.id.as_str())
    }

    /// Whether the click is down.
    pub fn clicking(&self) -> bool {
        self.down
    }

    /// Whether the click is down on what it would act on.
    pub fn pressing(&self) -> bool {
        self.down && !self.spent && self.hold_ms.is_none()
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|(m, _)| m.as_str())
    }

    /// How far a hold has got towards leaving, 0 to 1.
    pub fn exit_progress(&self) -> f32 {
        self.hold_ms.map_or(0.0, |at| look::exit_progress(at, self.now_ms))
    }

    /// Whether the screen is on.
    pub fn lit(&self) -> bool {
        self.lit
    }

    pub fn quit(&self) -> bool {
        self.quit
    }

    pub fn take_sent(&mut self) -> Vec<ToServer> {
        std::mem::take(&mut self.sent)
    }

    pub fn take_sounds(&mut self) -> Vec<Sound> {
        std::mem::take(&mut self.sounds)
    }

    pub fn take_page_to_save(&mut self) -> Option<String> {
        self.page_to_save.take()
    }

    fn page_at(&self) -> Option<usize> {
        let wanted = self.page.as_deref();
        self.pages.iter().position(|p| Some(p.id.as_str()) == wanted).or((!self.pages.is_empty()).then_some(0))
    }

    /// The controls and Pages stop of a page that is no volume knob.
    fn stop(&self, page: &Page) -> Stop {
        if page.volume(&self.state).is_some() {
            return Stop::Volume;
        }
        let at = |id: &String| page.controls.iter().position(|c| c.id == *id);
        self.focus.as_ref().and_then(at).map_or(Stop::Pages, Stop::Control)
    }

    pub fn view(&self) -> View {
        if self.wants_setup() {
            return View::Setup;
        }
        if let Some(at) = self.list {
            return View::List { at };
        }
        match &self.link {
            Link::Connecting => return View::Connecting,
            Link::Waiting { code, space } => {
                return View::Waiting { code: code.clone(), space: space.clone() };
            }
            Link::Problem { title, detail } => {
                return View::Problem { title: title.to_string(), detail: detail.to_string() };
            }
            Link::Lost { since } if !self.known || self.now_ms >= since + LOST_MS => return View::Reconnecting,
            Link::Up if !self.known => return View::Connecting,
            Link::Up | Link::Lost { .. } => {}
        }
        match self.page_at() {
            Some(page) => View::Page { page, stop: self.stop(&self.pages[page]) },
            None => View::NoPages,
        }
    }

    fn up(&self) -> bool {
        self.link == Link::Up
    }

    /// The page on screen and where the ring is on it.
    fn on_page(&self) -> Option<(&Page, Stop)> {
        match self.view() {
            View::Page { page, stop } => Some((&self.pages[page], stop)),
            _ => None,
        }
    }

    fn control(&self, i: usize) -> Option<&Control> {
        self.on_page()?.0.controls.get(i)
    }

    fn reading(&self, i: usize) -> Option<Reading> {
        self.control(i).map(|c| read(c, &self.state))
    }

    /// Keeps the ring on a control that is shown, the nearest when its own
    /// has gone, and closes what is open on one that has.
    fn settle(&mut self) {
        let Some(at) = self.page_at() else {
            (self.open, self.focus) = (None, None);
            self.drop_turned();
            return;
        };
        if self.known && self.page.as_ref() != Some(&self.pages[at].id) {
            // Its page has gone from the project, and the first takes its place.
            self.open = None;
            self.drop_turned();
            self.start_page();
        }
        self.settle_held(at);
        let page = &self.pages[at];
        let shown = page.shown(&self.state);
        let index = |id: &str| shown.iter().copied().find(|i| page.controls[*i].id == id);
        if let Some(id) = &self.focus {
            let own = index(id);
            if own.is_none() {
                // What was open goes with its control, not to the next one.
                self.open = None;
            }
            let next =
                own.or_else(|| shown.iter().copied().find(|i| *i >= self.focus_at)).or_else(|| shown.last().copied());
            self.focus_at = next.unwrap_or(0);
            self.focus = next.map(|i| page.controls[i].id.clone());
        }
        let turned_gone = self.turned.as_ref().is_some_and(|t| index(&t.id).is_none());
        self.keep_open(&shown);
        if turned_gone {
            self.drop_turned();
        }
    }

    /// Lets go of a held button that has gone: out of the project, without a
    /// word; only hidden, it is not pressed again but its release still goes.
    fn settle_held(&mut self, page: usize) {
        let Some(held) = &mut self.held else { return };
        match self.pages[page].controls.iter().find(|c| c.id == held.id) {
            Some(c) if c.shown(&self.state) => {}
            Some(_) => held.repeat_ms = None,
            None => {
                self.held = None;
                self.spent = true;
            }
        }
    }

    /// What a click would act on now, by name: a click that comes up on
    /// something else does nothing.
    fn under(&self) -> String {
        match self.view() {
            View::Page { page, stop } => {
                let page = &self.pages[page];
                let stop = match stop {
                    Stop::Control(i) => page.controls[i].id.as_str(),
                    Stop::Pages => "/pages",
                    Stop::Volume => "/volume",
                };
                format!("page {} {stop} {} {:?}", page.id, self.open.is_some(), self.choice)
            }
            View::List { at } => format!("list {}", self.pages.get(at).map_or("/server", |p| p.id.as_str())),
            view => format!("{:?}", std::mem::discriminant(&view)),
        }
    }

    /// Shows a page from its first control.
    fn show(&mut self, id: &str) {
        self.flush();
        (self.open, self.list) = (None, None);
        if self.page.as_deref() != Some(id) {
            self.page_to_save = Some(id.to_string());
        }
        self.page = Some(id.to_string());
        self.start_page();
    }

    fn start_page(&mut self) {
        self.gear.clear();
        self.focus_at = 0;
        let page = self.page_at().map(|p| &self.pages[p]);
        self.focus = page.and_then(|p| p.shown(&self.state).first().map(|i| p.controls[*i].id.clone()));
        // An edit of the project may put another page first.
        self.page = page.map(|p| p.id.clone()).or(self.page.take());
    }

    pub fn take(&mut self, m: FromServer, now_ms: u64) {
        self.now_ms = now_ms;
        let problem = |title, detail| Link::Problem { title, detail };
        match m {
            // Nothing can be worked until the state that follows is here.
            FromServer::Connected => {}
            FromServer::Lost => {
                if !matches!(self.link, Link::Lost { .. }) {
                    self.cut();
                    self.link = Link::Lost { since: now_ms };
                }
            }
            FromServer::Waiting { code, space } => self.not_in(Link::Waiting { code, space }),
            FromServer::Denied => {
                self.not_in(problem("Not allowed in", "This panel was denied. Approve it in OpenAVC's Programmer."));
            }
            FromServer::Full => {
                self.not_in(problem("Too many panels", "Too many are waiting for approval. Clear some in OpenAVC."));
            }
            FromServer::NeedsHttps => {
                self.not_in(problem("HTTPS only", "This server needs HTTPS, which this app does not have."));
            }
            FromServer::NotOpenAvc => {
                self.not_in(problem("Not OpenAVC", "Something else answers at this address."));
            }
            FromServer::Snapshot(state) => {
                self.state = state;
                self.link = Link::Up;
                self.settle();
            }
            FromServer::Pages(pages) => {
                let first = !self.known;
                (self.pages, self.known) = (pages, true);
                if first {
                    self.start_page();
                }
                if let Some(at) = &mut self.list {
                    *at = (*at).min(self.pages.len());
                }
                self.settle();
            }
            FromServer::Changed(changes) => {
                for (key, value) in changes {
                    if self.state.len() < KEYS_MAX || self.state.contains_key(&key) {
                        self.state.insert(key, value);
                    }
                }
                self.settle();
            }
            FromServer::Deleted(keys) => {
                for key in keys {
                    self.state.remove(&key);
                }
                self.settle();
            }
            FromServer::Go(id) => {
                if self.held.is_none() && self.pages.iter().any(|p| p.id == id) {
                    self.show(&id);
                }
            }
            FromServer::Refused { control, message } => {
                if control.is_some() && control == self.turned.as_ref().map(|t| t.id.clone()) {
                    self.drop_turned();
                }
                self.unmuted_ms = None;
                self.message = Some((message, now_ms + MESSAGE_MS));
                self.sounds.push(Sound::End);
            }
        }
    }

    /// The server does not let this panel in.
    fn not_in(&mut self, link: Link) {
        // The same answer comes again every few seconds.
        if self.link != link {
            self.cut();
            self.link = link;
        }
    }

    /// The connection is gone: nothing begun over it goes on.
    fn cut(&mut self) {
        self.sent.clear();
        self.open = None;
        self.drop_turned();
        self.unmuted_ms = None;
        // Its press goes on, and must not turn into a hold to leave.
        self.spent |= self.held.take().is_some();
    }

    pub fn tick(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        if self.message.as_ref().is_some_and(|(_, until)| now_ms >= *until) {
            self.message = None;
        }
        if let Some(held) = &mut self.held {
            if let Some(every) = held.repeat_ms.filter(|_| now_ms >= held.next_ms) {
                // After a stall it goes on from now, rather than catching up.
                held.next_ms = (held.next_ms + every).max(now_ms);
                self.sent.push(ToServer::Press(held.id.clone()));
            }
        }
        self.tick_edit();
        if self.down {
            self.input_ms = now_ms;
        }
        self.lit = self.screen_off_ms.is_none_or(|off| now_ms < self.input_ms + off);
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        self.now_ms = now_ms;
        let woke = !self.lit;
        self.input_ms = now_ms;
        self.lit = true;
        match ev {
            Event::Turn(n) => {
                if woke {
                    self.gear.clear();
                } else {
                    self.turn(n);
                }
            }
            Event::Down => {
                self.down = true;
                self.spent = woke;
                self.gear.clear();
                if !woke {
                    self.press_held();
                }
                self.pressed_on = self.under();
            }
            Event::Up => {
                self.down = false;
                self.hold_ms = None;
                if let Some(held) = self.held.take() {
                    self.sent.push(ToServer::Release(held.id));
                    self.spent = true;
                }
            }
            Event::Click if !self.spent && self.pressed_on == self.under() => self.click(),
            Event::Hold if !self.spent && self.held.is_none() => {
                self.hold_ms = Some(now_ms);
                self.back();
            }
            Event::LongHold if self.hold_ms.is_some() => self.quit = true,
            Event::Click | Event::Hold | Event::LongHold => {}
        }
        self.settle();
    }

    /// Puts a button that acts while held down.
    fn press_held(&mut self) {
        if !self.up() || self.open.is_some() {
            return;
        }
        let Some((page, Stop::Control(i))) = self.on_page() else { return };
        let Kind::Held { repeat_ms } = page.controls[i].kind else { return };
        let id = page.controls[i].id.clone();
        self.sent.push(ToServer::Press(id.clone()));
        self.held = Some(Held { id, repeat_ms, next_ms: self.now_ms + repeat_ms.unwrap_or(0) });
    }

    fn turn(&mut self, detents: i32) {
        if self.held.is_some() {
            return;
        }
        if self.open.is_some() {
            return self.turn_edit(detents);
        }
        match self.view() {
            View::List { at } => {
                let steps = self.gear.feed(detents);
                let next = self.along(at, steps, self.pages.len() + 1);
                self.list = Some(next);
            }
            View::Page { page, stop: Stop::Volume } => {
                if let Some((level, mute)) = self.pages[page].volume(&self.state) {
                    self.turn_volume(level, mute, detents);
                }
            }
            View::Page { page, .. } => {
                let steps = self.gear.feed(detents);
                let page = &self.pages[page];
                let shown = page.shown(&self.state);
                if steps == 0 {
                    return;
                }
                if shown.is_empty() {
                    return self.sounds.push(Sound::End);
                }
                let at = shown.iter().position(|i| Some(&page.controls[*i].id) == self.focus.as_ref());
                let stops = shown.len() as i32 + 1;
                let next = (at.unwrap_or(shown.len()) as i32 + steps).rem_euclid(stops) as usize;
                let next = shown.get(next).copied();
                self.focus = next.map(|i| page.controls[i].id.clone());
                self.focus_at = next.unwrap_or(0);
                self.sounds.push(Sound::Tick);
            }
            _ => {}
        }
    }

    /// A step along a list, stopping at its ends.
    fn along(&mut self, at: usize, steps: i32, n: usize) -> usize {
        let next = (at as i64 + i64::from(steps)).clamp(0, n as i64 - 1) as usize;
        if steps != 0 {
            self.sounds.push(if next == at { Sound::End } else { Sound::Tick });
        }
        next
    }

    fn click(&mut self) {
        if self.open.is_some() {
            return self.click_edit();
        }
        match self.view() {
            View::List { at } => match self.pages.get(at).map(|p| p.id.clone()) {
                Some(id) => self.show(&id),
                None => self.setup = true,
            },
            View::Page { page, stop } => match stop {
                Stop::Pages => self.open_list(),
                Stop::Control(i) => self.act(i),
                Stop::Volume => match self.pages[page].volume(&self.state) {
                    Some((_, Some(mute))) => self.act(mute),
                    _ => self.sounds.push(Sound::End),
                },
            },
            _ => {}
        }
    }

    /// A click on a control.
    fn act(&mut self, i: usize) {
        let Some(control) = self.control(i) else { return };
        let (id, kind) = (control.id.clone(), control.kind.clone());
        if let Kind::Nav { page } = kind {
            return self.show(&page);
        }
        if matches!(kind, Kind::Light | Kind::Label | Kind::Meter(_) | Kind::List { read_only: true }) {
            return;
        }
        if !self.up() {
            return self.sounds.push(Sound::End);
        }
        match kind {
            Kind::Toggle => self.toggle(i),
            Kind::Level(_) => self.open_level(i),
            Kind::Select | Kind::List { .. } => self.open_choice(i),
            _ => self.sent.extend([ToServer::Press(id.clone()), ToServer::Release(id)]),
        }
    }

    /// Flips a toggle, by what its light shows.
    fn toggle(&mut self, i: usize) {
        let (Some(on), Some(c)) = (self.reading(i).map(|r| r.on), self.control(i)) else { return };
        let id = c.id.clone();
        self.unmuted_ms = None;
        let press = if on { ToServer::ToggleOff(id.clone()) } else { ToServer::Press(id.clone()) };
        self.sent.extend([press, ToServer::Release(id)]);
    }

    /// A hold: closes what is open, the list of pages included, else goes to
    /// that list.
    fn back(&mut self) {
        if self.open.is_some() {
            self.flush();
            self.open = None;
        } else if self.setup && self.server.is_some() {
            self.setup = false;
        } else if self.list.take().is_none() && self.server.is_some() {
            self.open_list();
        }
    }

    fn open_list(&mut self) {
        self.flush();
        self.gear.clear();
        self.list = Some(self.page_at().unwrap_or(0));
    }
}

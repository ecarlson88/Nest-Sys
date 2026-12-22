//! The app as state: what is shown, what the ring and the click do there,
//! and the requests that go to the network thread. No screen and no
//! network: `draw.rs` draws what this says, `main.rs` carries requests to
//! the worker and replies back. Laid out after Sonos's app, without remote
//! mode, gestures or seeking. A hold only ever leaves the app: going back
//! is a Back row, turned to and clicked.

use crate::api::{PlayState, Player};
use crate::browse::{Browse, Clicked, Need};
use crate::credentials::Credentials;
use crate::keyboard::{Keyboard, Typed};
use crate::net::{Command, List, Outcome, Problem, Reply, Request, Sent};
use crate::poll::Poller;
use crate::settings::Settings;
use crate::volume::Throttle;
use nest_ui::canvas::Image;
use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;

/// Polls that fail in a row before the server counts as gone.
pub const GONE_AFTER: u32 = 2;
/// How long after a failed Find the next starts.
pub const FIND_RETRY_MS: u64 = 5_000;
/// How often the player list is asked for again.
pub const PLAYERS_EVERY_MS: u64 = 30_000;
/// A turn of this many detents within FAST_WINDOW_MS moves a list by letter.
pub const FAST_DETENTS: i32 = 4;
pub const FAST_WINDOW_MS: u64 = 150;
/// How long a fast jump's letter shows.
pub const LETTER_MS: u64 = 600;
/// Art asked for at this size, in pixels a side.
pub const ART_SIZE: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// No token, or one that stopped working: the setup page's QR code.
    Setup,
    Finding,
    Problem(Problem),
    /// The menu and every list under it.
    Menu,
    /// The keyboard.
    Search,
    Playing,
    Volume,
    Players,
}

/// The playing screen's controls, in order along the ring's path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Volume,
    Previous,
    PlayPause,
    Next,
    Menu,
    Players,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Finding,
    Problem(Problem),
    /// Found; waiting for the chosen player's first answer.
    Starting,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Menu,
    Search,
    Playing,
    Volume,
    Players,
}

pub struct App {
    credentials: Option<Credentials>,
    settings: Settings,
    save: bool,
    screen_off_ms: Option<u64>,
    touched_ms: u64,
    waking: bool,
    quit: bool,
    out: Vec<Sent>,
    sounds: Vec<Sound>,
    next_id: u64,

    stage: Stage,
    view: View,
    /// The server's address, as found.
    server: Option<String>,
    find_id: Option<u64>,
    find_at_ms: u64,

    players: Vec<Player>,
    players_id: Option<u64>,
    players_at_ms: u64,
    /// The player list's cursor: 0 is Back.
    players_at: usize,

    player: Option<Player>,
    received_ms: u64,
    poller: Poller,
    poll_id: Option<u64>,
    command_id: u64,
    failures: u32,
    track_end_for: Option<String>,
    throttle: Throttle,
    focus: Control,

    browse: Browse,
    keyboard: Option<Keyboard>,
    gear: ListGear,
    turns: Vec<(u64, i32)>,

    art: Option<(String, Image)>,
    art_asked: Option<(u64, String)>,
    art_failed: Option<String>,
    /// The letters asked for, and of which list.
    letters_asked: Option<(u64, List)>,
    /// When the last fast turn jumped a list.
    jumped_ms: Option<u64>,
    /// Since when the click is held: the exit arc shows.
    held_ms: Option<u64>,
}

impl App {
    pub fn new(settings: Settings, credentials: Option<Credentials>, screen_off_ms: Option<u64>, now_ms: u64) -> App {
        App {
            credentials,
            settings,
            save: false,
            screen_off_ms,
            touched_ms: now_ms,
            waking: false,
            quit: false,
            out: Vec::new(),
            sounds: Vec::new(),
            next_id: 1,
            stage: Stage::Finding,
            view: View::Menu,
            server: None,
            find_id: None,
            find_at_ms: now_ms,
            players: Vec::new(),
            players_id: None,
            players_at_ms: now_ms,
            players_at: 1,
            player: None,
            received_ms: now_ms,
            poller: Poller::default(),
            poll_id: None,
            command_id: 0,
            failures: 0,
            track_end_for: None,
            throttle: Throttle::default(),
            focus: Control::PlayPause,
            browse: Browse::new(),
            keyboard: None,
            gear: ListGear::default(),
            turns: Vec::new(),
            art: None,
            art_asked: None,
            art_failed: None,
            letters_asked: None,
            jumped_ms: None,
            held_ms: None,
        }
    }

    pub fn screen(&self) -> Screen {
        if self.credentials.is_none() {
            return Screen::Setup;
        }
        match self.stage {
            Stage::Finding => Screen::Finding,
            Stage::Problem(p) => Screen::Problem(p),
            Stage::Starting if self.view != View::Players => Screen::Finding,
            Stage::Starting | Stage::Ready => match self.view {
                View::Menu => Screen::Menu,
                View::Search => Screen::Search,
                View::Playing => Screen::Playing,
                View::Volume => Screen::Volume,
                View::Players => Screen::Players,
            },
        }
    }

    /// The setup page should be served: there is no token that works.
    pub fn wants_setup_server(&self) -> bool {
        self.credentials.is_none()
    }

    /// The server's address as found, to fill in on the setup page.
    pub fn found_server(&self) -> Option<&str> {
        self.server.as_deref()
    }

    /// The setup page saved a token that works.
    pub fn signed_in(&mut self, credentials: Credentials) {
        let server = credentials.server.clone();
        self.credentials = Some(credentials);
        if self.settings.server.as_deref() != Some(server.as_str()) {
            self.settings.server = Some(server);
            self.save = true;
        }
        self.stage = Stage::Finding;
        self.find_id = None;
        self.find_at_ms = 0;
        self.failures = 0;
    }

    pub fn quit(&self) -> bool {
        self.quit
    }

    pub fn take_sent(&mut self) -> Vec<Sent> {
        std::mem::take(&mut self.out)
    }

    pub fn take_sounds(&mut self) -> Vec<Sound> {
        std::mem::take(&mut self.sounds)
    }

    pub fn take_settings_to_save(&mut self) -> Option<Settings> {
        std::mem::take(&mut self.save).then(|| self.settings.clone())
    }

    pub fn browse(&self) -> &Browse {
        &self.browse
    }

    pub fn keyboard(&self) -> Option<&Keyboard> {
        self.keyboard.as_ref()
    }

    pub fn player(&self) -> Option<&Player> {
        self.player.as_ref()
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn selected(&self) -> Control {
        self.focus
    }

    /// The rows of the list shown (the menu's, or the players'), as drawn.
    pub fn rows(&self) -> Vec<String> {
        match self.screen() {
            Screen::Menu => self.browse.top().rows().iter().map(|r| r.label()).collect(),
            Screen::Players => {
                std::iter::once("‹ Back".to_string()).chain(self.players.iter().map(player_label)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The cursor's row in `rows()`.
    pub fn cursor(&self) -> usize {
        match self.screen() {
            Screen::Menu => self.browse.top().at,
            Screen::Players => self.players_at.min(self.players.len()),
            _ => 0,
        }
    }

    /// The playing screen's controls: volume when the player has one,
    /// previous and next when something is loaded.
    pub fn controls(&self) -> Vec<Control> {
        let p = self.player.as_ref();
        let volume = p.is_some_and(|p| p.volume.is_some());
        let skip = p.is_some_and(|p| p.media.is_some());
        [Control::Volume, Control::Previous, Control::PlayPause, Control::Next, Control::Menu, Control::Players]
            .into_iter()
            .filter(|&c| match c {
                Control::Volume => volume,
                Control::Previous | Control::Next => skip,
                Control::PlayPause | Control::Menu | Control::Players => true,
            })
            .collect()
    }

    pub fn art(&self) -> Option<&Image> {
        let (url, image) = self.art.as_ref()?;
        (Some(url) == self.art_url().as_ref()).then_some(image)
    }

    /// (elapsed, duration) at `now_ms`, counting up between polls.
    pub fn progress(&self, now_ms: u64) -> Option<(u64, u64)> {
        let p = self.player.as_ref()?;
        let duration = p.media.as_ref()?.duration_ms?;
        let at = p.elapsed_ms?;
        let gone = if p.state == PlayState::Playing { now_ms.saturating_sub(self.received_ms) } else { 0 };
        Some(((at + gone).min(duration), duration))
    }

    /// Since when the click is held, for the exit arc; a hold only exits.
    pub fn held_ms(&self) -> Option<u64> {
        self.held_ms
    }

    /// The letter a fast turn just jumped to, while it shows.
    pub fn jump_letter(&self, now_ms: u64) -> Option<char> {
        let shown = self.jumped_ms.is_some_and(|at| now_ms.saturating_sub(at) < LETTER_MS);
        if shown && self.screen() == Screen::Menu {
            self.browse.jumped()
        } else {
            None
        }
    }

    pub fn light(&self, now_ms: u64) -> Light {
        match self.screen_off_ms {
            Some(ms) if now_ms.saturating_sub(self.touched_ms) >= ms => Light::Off,
            _ => Light::On,
        }
    }

    /// The art's address: a relative one made absolute with the server's.
    fn art_url(&self) -> Option<String> {
        let url = self.player.as_ref()?.media.as_ref()?.image_url.as_deref()?;
        let url =
            if url.starts_with('/') { format!("http://{}{url}", self.server.as_deref()?) } else { url.to_string() };
        if url.contains("size=") {
            return Some(url);
        }
        let join = if url.contains('?') { '&' } else { '?' };
        Some(format!("{url}{join}size={ART_SIZE}"))
    }

    pub fn handle(&mut self, ev: Event, now_ms: u64) {
        let awake = self.light(now_ms) == Light::On;
        self.touched_ms = now_ms;
        if !awake {
            self.poller.soon();
        }
        match ev {
            Event::Turn(n) if awake => self.turn(n, now_ms),
            Event::Turn(_) => {}
            Event::Down => {
                self.waking = !awake;
                self.gear.clear();
            }
            Event::Click if !self.waking => self.click(now_ms),
            Event::Click => {}
            Event::Hold => self.held_ms = Some(now_ms),
            Event::Up => self.held_ms = None,
            Event::LongHold => self.quit = true,
        }
    }

    fn fast(&mut self, detents: i32, now_ms: u64) -> bool {
        self.turns.retain(|&(at, _)| now_ms.saturating_sub(at) < FAST_WINDOW_MS);
        self.turns.push((now_ms, detents));
        self.turns.iter().map(|&(_, d)| d.abs()).sum::<i32>() >= FAST_DETENTS
    }

    fn step(&mut self, at: usize, steps: i32, n: usize) -> usize {
        let to = (at as i64 + steps as i64).clamp(0, n.max(1) as i64 - 1) as usize;
        if to != at {
            self.sounds.push(Sound::Tick);
        }
        if to as i64 != at as i64 + steps as i64 {
            self.sounds.push(Sound::End);
        }
        to
    }

    fn turn(&mut self, detents: i32, now_ms: u64) {
        let fast = self.fast(detents, now_ms);
        match self.screen() {
            Screen::Playing => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    let controls = self.controls();
                    let at = controls.iter().position(|&c| c == self.focus).unwrap_or(0);
                    let to = self.step(at, steps, controls.len());
                    self.focus = controls[to];
                }
            }
            Screen::Players => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    self.players_at = self.step(self.players_at, steps, self.players.len() + 1);
                }
            }
            Screen::Menu => {
                let steps = if fast { detents.signum() } else { self.gear.feed(detents) };
                if steps != 0 {
                    let was = self.browse.top().at;
                    let need = self.browse.turn(steps, fast);
                    self.jumped_ms = fast.then_some(now_ms);
                    if self.browse.top().at != was {
                        self.sounds.push(Sound::Tick);
                    } else if need.is_none() {
                        self.sounds.push(Sound::End);
                    }
                    if let Some(need) = need {
                        self.need(need, now_ms);
                    }
                }
            }
            Screen::Search => {
                if let Some(k) = self.keyboard.as_mut() {
                    k.turn(detents);
                    self.sounds.push(Sound::Tick);
                }
            }
            Screen::Volume => self.set_volume(detents, now_ms),
            _ => {}
        }
    }

    fn set_volume(&mut self, detents: i32, now_ms: u64) {
        let Some(p) = self.player.as_mut() else { return };
        let Some(was) = p.volume else { return };
        let want = was as i32 + detents;
        let to = want.clamp(0, 100) as u8;
        p.volume = Some(to);
        if to != was {
            self.sounds.push(Sound::Tick);
        }
        if to as i32 != want {
            self.sounds.push(Sound::End);
        }
        if let Some(v) = self.throttle.set(to, now_ms) {
            self.volume(v, now_ms);
        }
    }

    fn volume(&mut self, percent: u8, now_ms: u64) {
        let group = self.player.as_ref().is_some_and(|p| p.group > 0);
        self.command(Command::Volume { percent, group }, now_ms);
    }

    fn click(&mut self, now_ms: u64) {
        self.sounds.push(Sound::Click);
        match self.screen() {
            Screen::Playing => match self.focus {
                Control::Volume => self.view = View::Volume,
                Control::Previous => self.command(Command::Previous, now_ms),
                Control::PlayPause => self.toggle_play(now_ms),
                Control::Next => self.command(Command::Next, now_ms),
                Control::Menu => {
                    self.browse.to_menu();
                    self.gear.clear();
                    self.view = View::Menu;
                }
                Control::Players => self.open_players(now_ms),
            },
            Screen::Volume => {
                self.view = View::Playing;
                self.focus = Control::Volume;
                self.poller.soon();
            }
            Screen::Players => self.choose(now_ms),
            Screen::Menu => match self.browse.click() {
                Clicked::Nothing => {}
                Clicked::Need(need) => self.need(need, now_ms),
                Clicked::Back => self.view = View::Playing,
                Clicked::Search => {
                    self.keyboard = Some(Keyboard::new());
                    self.view = View::Search;
                }
                Clicked::Play { media, start_item, shuffle } => {
                    self.command(Command::Play { media, start_item, shuffle }, now_ms);
                    self.focus = Control::PlayPause;
                    self.view = View::Playing;
                }
            },
            Screen::Search => {
                let Some(k) = self.keyboard.as_mut() else { return };
                match k.click() {
                    Typed::Typed | Typed::Deleted => {}
                    Typed::Refused => self.sounds.push(Sound::End),
                    Typed::Done => {
                        let text = k.text.clone();
                        self.keyboard = None;
                        let need = self.browse.search(&text);
                        self.view = View::Menu;
                        self.need(need, now_ms);
                    }
                    Typed::Back => {
                        self.keyboard = None;
                        self.view = View::Menu;
                    }
                }
            }
            Screen::Setup | Screen::Finding | Screen::Problem(_) => {}
        }
    }

    fn need(&mut self, need: Need, now_ms: u64) {
        match need {
            Need::Page { list, offset } => {
                let id = self.send(Request::Page { list, offset }, now_ms);
                self.browse.sent(id);
            }
            Need::Letters(list) => {
                let id = self.send(Request::Letters(list.clone()), now_ms);
                self.letters_asked = Some((id, list));
            }
        }
    }

    fn toggle_play(&mut self, now_ms: u64) {
        let Some(p) = self.player.as_mut() else { return };
        if p.media.is_none() {
            self.sounds.push(Sound::End);
            return;
        }
        p.state = if p.state == PlayState::Playing { PlayState::Paused } else { PlayState::Playing };
        self.command(Command::PlayPause, now_ms);
    }

    fn open_players(&mut self, now_ms: u64) {
        self.gear.clear();
        let at = self.player.as_ref().and_then(|c| self.players.iter().position(|p| p.id == c.id));
        self.players_at = at.map_or(1, |i| i + 1);
        self.view = View::Players;
        if self.players_id.is_none() {
            self.send(Request::Players, now_ms);
        }
    }

    fn choose(&mut self, now_ms: u64) {
        if self.players_at == 0 {
            if self.player.is_some() {
                self.view = View::Playing;
            } else {
                self.sounds.push(Sound::End);
            }
            return;
        }
        let Some(chosen) = self.players.get(self.players_at - 1).cloned() else { return };
        if self.settings.player.as_deref() != Some(chosen.id.as_str()) {
            self.settings.player = Some(chosen.id.clone());
            self.save = true;
        }
        self.select(chosen, now_ms);
        // Chosen by hand: its first answer does not choose the screen.
        self.stage = Stage::Ready;
        self.view = View::Playing;
        self.focus = Control::PlayPause;
    }

    /// Controls `p` from now on.
    fn select(&mut self, p: Player, _now_ms: u64) {
        if self.player.as_ref().map(|c| &c.id) != Some(&p.id) {
            self.throttle.clear();
            self.track_end_for = None;
            self.poll_id = None;
            self.poller = Poller::default();
        }
        self.player = Some(p);
        self.poller.soon();
    }

    fn command(&mut self, command: Command, now_ms: u64) {
        let Some(player) = self.player.as_ref().map(|p| p.id.clone()) else { return };
        let id = self.send(Request::Command { player, command }, now_ms);
        self.command_id = id;
    }

    fn signed_out(&mut self) {
        // The token went with it; the address stays for the setup page.
        self.credentials = None;
        self.stage = Stage::Finding;
        self.drop_poll();
        self.players_id = None;
        self.find_id = None;
        self.find_at_ms = 0;
    }

    /// Forgets the poll in flight, if any: its answer, when it comes, is
    /// not waited for, and the next poll can leave.
    fn drop_poll(&mut self) {
        self.poll_id = None;
        self.poller = Poller::default();
        self.poller.soon();
    }

    /// Shows the problem, and looks for the server again after a wait.
    fn lost(&mut self, p: Problem, now_ms: u64) {
        self.stage = Stage::Problem(p);
        self.find_at_ms = now_ms + FIND_RETRY_MS;
    }

    fn players_came(&mut self, players: Vec<Player>, now_ms: u64) {
        self.players = players;
        self.players_at = self.players_at.min(self.players.len());
        let want = self.player.as_ref().map(|p| p.id.clone()).or_else(|| self.settings.player.clone());
        let found = want.and_then(|id| self.players.iter().find(|p| p.id == id).cloned());
        match found {
            Some(p) if self.player.is_none() => self.select(p, now_ms),
            Some(_) => {}
            None if self.players.len() == 1 && self.player.is_none() => {
                let p = self.players[0].clone();
                self.settings.player = Some(p.id.clone());
                self.save = true;
                self.select(p, now_ms);
                self.stage = Stage::Ready;
                self.view = View::Playing;
            }
            None => self.gone_player(),
        }
    }

    /// The chosen player is not there (any more): the player list.
    fn gone_player(&mut self) {
        self.player = None;
        self.drop_poll();
        self.art = None;
        if self.stage == Stage::Starting {
            self.stage = Stage::Ready;
        }
        if self.view != View::Players {
            self.view = View::Players;
            self.players_at = 1;
            self.gear.clear();
        }
    }

    pub fn reply(&mut self, reply: Reply, now_ms: u64) {
        if let Outcome::Failed(Problem::SignedOut) = reply.outcome {
            // A list waiting for this offers Try again once signed in.
            self.browse.failed(reply.id);
            if self.credentials.is_some() {
                self.signed_out();
            }
            return;
        }
        if self.art_asked.as_ref().is_some_and(|(id, _)| *id == reply.id) {
            let (_, url) = self.art_asked.take().expect("checked above");
            match reply.outcome {
                Outcome::Art(Some(image)) if Some(&url) == self.art_url().as_ref() => self.art = Some((url, image)),
                Outcome::Art(Some(_)) => {}
                _ => self.art_failed = Some(url),
            }
            return;
        }
        if self.find_id == Some(reply.id) {
            self.find_id = None;
            match reply.outcome {
                Outcome::Found(server) => {
                    self.server = Some(server);
                    self.failures = 0;
                    if self.credentials.is_some() {
                        self.found(now_ms);
                    }
                }
                Outcome::Failed(p) => {
                    if self.credentials.is_some() {
                        self.stage = Stage::Problem(p);
                    }
                    self.find_at_ms = now_ms + FIND_RETRY_MS;
                }
                _ => self.find_at_ms = now_ms + FIND_RETRY_MS,
            }
            return;
        }
        if self.players_id == Some(reply.id) {
            self.players_id = None;
            self.players_at_ms = now_ms + PLAYERS_EVERY_MS;
            match reply.outcome {
                Outcome::Players(players) => self.players_came(players, now_ms),
                Outcome::Failed(Problem::NotSetUp) => self.lost(Problem::NotSetUp, now_ms),
                _ => {}
            }
            return;
        }
        match reply.outcome {
            Outcome::Page(items) => {
                self.browse.page(reply.id, items);
                return;
            }
            Outcome::Grouped(groups) => {
                self.browse.grouped(reply.id, groups);
                return;
            }
            Outcome::Letters(letters) => {
                if let Some((_, list)) = self.letters_asked.take_if(|(id, _)| *id == reply.id) {
                    self.browse.letters(&list, letters);
                }
                return;
            }
            Outcome::Failed(_) if self.poll_id != Some(reply.id) && reply.id != self.command_id => {
                // A page or letters that could not be had.
                self.browse.failed(reply.id);
                return;
            }
            _ => {}
        }
        let was_poll = self.poll_id == Some(reply.id);
        if was_poll {
            self.poll_id = None;
            self.poller.finished(now_ms);
        }
        match reply.outcome {
            Outcome::Player(Some(mut p)) if was_poll => {
                if reply.id < self.command_id {
                    return;
                }
                if self.player.as_ref().is_some_and(|c| c.id != p.id) {
                    return;
                }
                self.failures = 0;
                let key = p.media.as_ref().map(|m| format!("{}\u{0}{}\u{0}{}", m.title, m.artist, m.album));
                if key != self.track_end_for {
                    self.poller.track_ends_at(ends_at(&p, now_ms));
                    self.track_end_for = key;
                }
                let local = self.player.as_ref().and_then(|c| c.volume);
                if (self.view == View::Volume || self.throttle.is_waiting()) && p.volume.is_some() {
                    p.volume = local.or(p.volume);
                }
                let first = self.stage == Stage::Starting;
                if first {
                    self.view = if p.state == PlayState::Playing { View::Playing } else { View::Menu };
                }
                self.player = Some(p);
                self.received_ms = now_ms;
                self.stage = Stage::Ready;
                let controls = self.controls();
                if !controls.contains(&self.focus) {
                    self.focus = Control::PlayPause;
                }
                if self.view == View::Volume && !controls.contains(&Control::Volume) {
                    self.view = View::Playing;
                    self.throttle.clear();
                }
            }
            Outcome::Player(None) if was_poll => {
                self.gone_player();
                if self.players_id.is_none() {
                    self.send(Request::Players, now_ms);
                }
            }
            Outcome::Done => self.poller.soon(),
            Outcome::Failed(Problem::Refused) => {
                if !was_poll {
                    self.sounds.push(Sound::End);
                }
                self.poller.soon();
            }
            Outcome::Failed(Problem::NotSetUp) => self.lost(Problem::NotSetUp, now_ms),
            Outcome::Failed(p) if was_poll => {
                self.failures += 1;
                if self.failures >= GONE_AFTER {
                    self.lost(p, now_ms);
                }
            }
            Outcome::Failed(_) => self.poller.soon(),
            _ => {}
        }
    }

    fn found(&mut self, now_ms: u64) {
        let had = self.player.is_some();
        self.stage = if had { Stage::Ready } else { Stage::Starting };
        if self.settings.player.is_none() {
            self.stage = Stage::Ready;
            self.view = View::Players;
            self.players_at = 1;
        }
        self.poller.soon();
        if self.players_id.is_none() {
            self.send(Request::Players, now_ms);
        }
    }

    /// Time going by: finding, polls, the player list, the volume, art.
    pub fn tick(&mut self, now_ms: u64) {
        let screen_on = self.light(now_ms) == Light::On;
        if let Some(v) = self.throttle.tick(now_ms) {
            self.volume(v, now_ms);
        }
        let looking = self.server.is_none()
            || self.credentials.is_some() && matches!(self.stage, Stage::Finding | Stage::Problem(_));
        if looking && self.find_id.is_none() && now_ms >= self.find_at_ms {
            self.find_at_ms = now_ms + FIND_RETRY_MS;
            let saved = self.server.clone().or_else(|| self.settings.server.clone());
            let saved = saved.or_else(|| self.credentials.as_ref().map(|c| c.server.clone()));
            self.send(Request::Find(saved), now_ms);
        }
        if self.credentials.is_none() || !matches!(self.stage, Stage::Starting | Stage::Ready) || self.find_id.is_some()
        {
            return;
        }
        if self.players_id.is_none() && now_ms >= self.players_at_ms && screen_on {
            self.send(Request::Players, now_ms);
        }
        let Some(id) = self.player.as_ref().map(|p| p.id.clone()) else { return };
        if self.poll_id.is_none() && self.poller.due(now_ms, screen_on) {
            self.send(Request::Poll(id), now_ms);
        }
        if let Some(url) = self.art_url().filter(|_| screen_on) {
            let held = self.art.as_ref().is_some_and(|(u, _)| *u == url);
            let failed = self.art_failed.as_deref() == Some(url.as_str());
            if !held && !failed && self.art_asked.is_none() {
                self.send(Request::Art(url), now_ms);
            }
        }
    }

    fn send(&mut self, request: Request, _now_ms: u64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        match &request {
            Request::Poll(_) => {
                self.poll_id = Some(id);
                self.poller.started();
            }
            Request::Find(_) => self.find_id = Some(id),
            Request::Players => self.players_id = Some(id),
            Request::Art(url) => self.art_asked = Some((id, url.clone())),
            Request::Command { .. } | Request::Page { .. } | Request::Letters(_) => {}
        }
        self.out.push(Sent { id, request });
        id
    }
}

/// When the track should end, for a reply received at `now_ms`.
fn ends_at(p: &Player, now_ms: u64) -> Option<u64> {
    let duration = p.media.as_ref()?.duration_ms?;
    let at = p.elapsed_ms?;
    (p.state == PlayState::Playing && duration > at).then(|| now_ms + duration - at)
}

/// A player's row: `Kitchen + 2` for a group.
pub fn player_label(p: &Player) -> String {
    if p.group > 0 {
        format!("{} + {}", p.name, p.group)
    } else {
        p.name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in() -> App {
        let creds = Credentials { server: "10.0.0.2:8095".into(), token: "t".into() };
        let settings = Settings { server: Some(creds.server.clone()), player: Some("p".into()) };
        App::new(settings, Some(creds), None, 0)
    }

    /// Ticks at `now_ms`, answering each request with `answer`; the Finds sent.
    fn round(app: &mut App, now_ms: u64, answer: impl Fn(&Request) -> Option<Outcome>) -> usize {
        app.tick(now_ms);
        let mut finds = 0;
        for s in app.take_sent() {
            finds += matches!(s.request, Request::Find(_)) as usize;
            if let Some(outcome) = answer(&s.request) {
                app.reply(Reply { id: s.id, outcome }, now_ms);
            }
        }
        finds
    }

    #[test]
    fn a_server_not_set_up_is_asked_again_only_after_a_wait() {
        let mut app = signed_in();
        let answer = |r: &Request| match r {
            Request::Find(_) => Some(Outcome::Found("10.0.0.2:8095".into())),
            _ => Some(Outcome::Failed(Problem::NotSetUp)),
        };
        let finds: usize = (0..50).map(|t| round(&mut app, t * 10, answer)).sum();
        assert_eq!(app.screen(), Screen::Problem(Problem::NotSetUp));
        assert_eq!(finds, 1, "one Find in the first 0.5 s");
        let later: usize = (0..60).map(|t| round(&mut app, 500 + t * 100, answer)).sum();
        assert!(later >= 1, "asked again after the wait");
    }
}

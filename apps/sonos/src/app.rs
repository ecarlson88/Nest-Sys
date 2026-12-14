//! What the app is: its screens, what the speakers' replies do to them,
//! and (in `handle`) what the ring and click do. No display, ring, clock or
//! network of its own: time, input and replies come in as arguments, and
//! requests go out in `out`, so tests drive it through whole sessions.

use crate::net::{Outcome, Problem, Reply, Request, Sent};
use crate::poll::Poller;
use crate::settings::{Settings, HOSTS_MAX};
use crate::sonos::{Command, Group, Playback};
use crate::volume::Throttle;
use nest_ui::canvas::Image;
use nest_ui::input::{Event, ListGear};
use nest_ui::Sound;
use std::net::{IpAddr, SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Volume,
    Previous,
    PlayPause,
    Next,
    /// The room list, on the right across from volume.
    Rooms,
}

/// What a run of presses in remote mode does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    PlayPause,
    Next,
    Previous,
}

impl Gesture {
    /// One press, two or three (or more), as on Sonos's own speakers.
    pub fn of(presses: u8) -> Option<Gesture> {
        match presses {
            0 => None,
            1 => Some(Gesture::PlayPause),
            2 => Some(Gesture::Next),
            _ => Some(Gesture::Previous),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// Looking for speakers, the first time.
    Finding,
    Problem(Problem),
    /// Choosing a room, the one at `at` in the middle.
    Rooms {
        at: usize,
    },
    /// A room chosen, its first poll not back yet.
    Starting,
    Playing {
        focus: Control,
    },
    Volume,
    /// The room has nothing loaded.
    Idle,
    /// Sonos's own buttons: a press plays or pauses, two skip, three go
    /// back; the ring is the volume. A hold goes back to the full screen.
    Remote,
}

/// A podcast's previous and next: back 10 s, ahead 30 s.
pub const SEEK_BACK_MS: i64 = 10_000;
pub const SEEK_AHEAD_MS: i64 = 30_000;
/// Presses this close together count as one gesture (a double or triple).
pub const PRESS_GAP_MS: u64 = 450;
/// How long remote mode shows what a gesture did, and the volume after a turn.
pub const SHOW_MS: u64 = 1_200;
/// Find is tried again this long after it found nothing.
pub const FIND_RETRY_MS: u64 = 5_000;
/// The rooms are asked for again this often, to follow grouping changes
/// made in the Sonos app.
pub const ROOMS_EVERY_MS: u64 = 30_000;
/// Polls that fail in a row before the speaker is taken as gone.
pub const GONE_AFTER: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Finding,
    Problem(Problem),
    Starting,
    Playing,
    Idle,
}

/// The room being controlled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    /// The speaker chosen: the room follows it into whatever group it joins.
    pub uuid: String,
    pub name: String,
    /// Its group's coordinator, which takes every command.
    pub addr: SocketAddr,
}

pub struct App {
    pub held_ms: Option<u64>,
    pub quit: bool,
    pub out: Vec<Sent>,
    pub sounds: Vec<Sound>,
    screen_off_ms: Option<u64>,
    status: Status,
    volume_mode: bool,
    /// Remote mode, kept in settings.json so the app comes back in it.
    remote: bool,
    presses: u8,
    press_deadline: Option<u64>,
    /// What the last gesture did, and until when it shows.
    did: Option<(Gesture, u64)>,
    volume_shown_until: u64,
    /// The room list, open over everything else.
    picking: Option<usize>,
    focus: Control,
    groups: Vec<Group>,
    room: Option<Room>,
    settings: Settings,
    save: bool,
    current: Option<Playback>,
    received_ms: u64,
    poller: Poller,
    throttle: Throttle,
    gear: ListGear,
    waking: bool,
    next_id: u64,
    poll_id: Option<u64>,
    command_id: u64,
    volume_id: u64,
    find_id: Option<u64>,
    find_at_ms: u64,
    rooms_id: Option<u64>,
    rooms_at_ms: u64,
    failures: u32,
    track_end_for: Option<String>,
    art: Option<(String, Image)>,
    art_asked: Option<(u64, String)>,
    art_failed: Option<String>,
    touched_ms: u64,
}

impl App {
    pub fn new(settings: Settings, screen_off_ms: Option<u64>, now_ms: u64) -> App {
        App {
            held_ms: None,
            quit: false,
            out: Vec::new(),
            sounds: Vec::new(),
            screen_off_ms,
            status: Status::Finding,
            volume_mode: false,
            remote: settings.remote,
            presses: 0,
            press_deadline: None,
            did: None,
            volume_shown_until: 0,
            picking: None,
            focus: Control::PlayPause,
            groups: Vec::new(),
            room: None,
            settings,
            save: false,
            current: None,
            received_ms: now_ms,
            poller: Poller::default(),
            throttle: Throttle::default(),
            gear: ListGear::default(),
            waking: false,
            next_id: 1,
            poll_id: None,
            command_id: 0,
            volume_id: 0,
            find_id: None,
            find_at_ms: now_ms,
            rooms_id: None,
            rooms_at_ms: now_ms + ROOMS_EVERY_MS,
            failures: 0,
            track_end_for: None,
            art: None,
            art_asked: None,
            art_failed: None,
            touched_ms: now_ms,
        }
    }

    pub fn screen(&self) -> Screen {
        if let Some(at) = self.picking {
            return Screen::Rooms { at };
        }
        match self.status {
            Status::Finding => Screen::Finding,
            Status::Problem(p) => Screen::Problem(p),
            Status::Starting => Screen::Starting,
            Status::Idle => Screen::Idle,
            Status::Playing if self.remote => Screen::Remote,
            Status::Playing if self.volume_mode => Screen::Volume,
            Status::Playing => Screen::Playing { focus: self.focus },
        }
    }

    pub fn room(&self) -> Option<&Room> {
        self.room.as_ref()
    }

    /// The rooms' names, as the list shows them.
    pub fn room_rows(&self) -> Vec<String> {
        self.groups.iter().map(Group::name).collect()
    }

    /// Remote mode is on (shown once something is playing).
    pub fn remote(&self) -> bool {
        self.remote
    }

    /// Presses counted so far in remote mode, before they act.
    pub fn presses(&self) -> u8 {
        self.presses
    }

    /// What the last gesture in remote mode did, while it shows.
    pub fn did(&self, now_ms: u64) -> Option<Gesture> {
        self.did.filter(|&(_, until)| now_ms < until).map(|(g, _)| g)
    }

    /// Whether remote mode shows the volume's number (just turned).
    pub fn volume_shown(&self, now_ms: u64) -> bool {
        now_ms < self.volume_shown_until
    }

    /// The settings to save, once after each change.
    pub fn take_settings_to_save(&mut self) -> Option<Settings> {
        std::mem::take(&mut self.save).then(|| self.settings.clone())
    }

    pub fn playback(&self) -> Option<&Playback> {
        self.current.as_ref()
    }

    /// (progress, duration) at `now_ms`, counting up between polls.
    pub fn progress(&self, now_ms: u64) -> Option<(u64, u64)> {
        let p = self.current.as_ref()?;
        Some((p.progress_at(self.received_ms, now_ms), p.duration_ms))
    }

    pub fn light(&self, now_ms: u64) -> Light {
        match self.screen_off_ms {
            Some(ms) if now_ms.saturating_sub(self.touched_ms) >= ms => Light::Off,
            _ => Light::On,
        }
    }

    pub fn art(&self) -> Option<&Image> {
        let (url, image) = self.art.as_ref()?;
        (Some(url.as_str()) == self.art_url()).then_some(image)
    }

    fn art_url(&self) -> Option<&str> {
        self.current.as_ref()?.art_url.as_deref()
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
            Event::Up => {
                if self.held_ms.take().is_some() {
                    self.hold_released();
                }
            }
            Event::LongHold => self.quit = true,
        }
    }

    /// The controls the ring steps through, left round the bottom to the
    /// right: no skipping on radio or TV (a podcast's previous and next seek
    /// instead), no volume on a fixed-volume speaker.
    pub fn ring_controls(&self) -> Vec<Control> {
        let p = self.current.as_ref();
        let volume = p.is_some_and(|p| p.volume.is_some());
        let skip = p.is_some_and(|p| p.can_skip() || p.can_seek());
        [Control::Volume, Control::Previous, Control::PlayPause, Control::Next, Control::Rooms]
            .into_iter()
            .filter(|&c| match c {
                Control::Volume => volume,
                Control::Previous | Control::Next => skip,
                Control::PlayPause | Control::Rooms => true,
            })
            .collect()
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
        match self.screen() {
            Screen::Playing { focus } => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    let controls = self.ring_controls();
                    let at = controls.iter().position(|&c| c == focus).unwrap_or(0);
                    let to = self.step(at, steps, controls.len());
                    self.focus = controls[to];
                }
            }
            Screen::Rooms { at } => {
                let steps = self.gear.feed(detents);
                if steps != 0 {
                    self.picking = Some(self.step(at, steps, self.groups.len()));
                }
            }
            Screen::Volume => self.set_volume(detents, now_ms),
            Screen::Remote => {
                self.set_volume(detents, now_ms);
                self.volume_shown_until = now_ms + SHOW_MS;
            }
            _ => {}
        }
    }

    fn set_volume(&mut self, detents: i32, now_ms: u64) {
        let Some(p) = self.current.as_mut() else { return };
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
            self.command(Command::Volume(v), now_ms);
        }
    }

    fn click(&mut self, now_ms: u64) {
        match self.screen() {
            Screen::Playing { focus } => match focus {
                Control::PlayPause => self.toggle_play(now_ms),
                Control::Previous => self.previous(now_ms),
                Control::Next => self.next(now_ms),
                Control::Volume => self.volume_mode = true,
                Control::Rooms => self.open_rooms(now_ms),
            },
            Screen::Remote => {
                self.presses = self.presses.saturating_add(1);
                self.press_deadline = Some(now_ms + PRESS_GAP_MS);
            }
            Screen::Volume => {
                self.volume_mode = false;
                self.focus = Control::Volume;
                self.poller.soon();
            }
            Screen::Rooms { at } => self.choose(at, now_ms),
            _ => {}
        }
    }

    /// Opens the room list on the room in use, and asks for the rooms afresh.
    fn open_rooms(&mut self, now_ms: u64) {
        self.gear.clear();
        let at = self.room.as_ref().and_then(|r| self.groups.iter().position(|g| g.has(&r.uuid)));
        self.picking = Some(at.unwrap_or(0));
        if let Some(addr) = self.room.as_ref().map(|r| r.addr) {
            if self.rooms_id.is_none() {
                self.send(Request::Rooms(addr), now_ms);
            }
        }
    }

    fn choose(&mut self, at: usize, now_ms: u64) {
        let Some(group) = self.groups.get(at).cloned() else { return };
        self.picking = None;
        self.settings.room = Some(group.coordinator.uuid.clone());
        self.settings.room_name = Some(group.coordinator.name.clone());
        self.save = true;
        self.select(&group, &group.coordinator.uuid, now_ms);
    }

    /// Controls `group`, following the speaker `uuid` in it.
    fn select(&mut self, group: &Group, uuid: &str, _now_ms: u64) {
        let room = Room { uuid: uuid.to_string(), name: group.name(), addr: group.coordinator.addr };
        let same_leader = self.room.as_ref().is_some_and(|r| r.addr == room.addr);
        if !same_leader {
            // Another room, or the same with a new leader: start afresh.
            self.current = None;
            self.status = Status::Starting;
            self.volume_mode = false;
            self.focus = Control::PlayPause;
            self.throttle.clear();
            self.track_end_for = None;
            self.poll_id = None;
            self.poller = Poller::default();
        } else if matches!(self.status, Status::Finding | Status::Problem(_)) {
            self.status = if self.current.is_some() { Status::Playing } else { Status::Starting };
            self.poller.soon();
        }
        self.room = Some(room);
    }

    fn toggle_play(&mut self, now_ms: u64) {
        let received_ms = self.received_ms;
        let Some(p) = self.current.as_mut() else { return };
        p.progress_ms = p.progress_at(received_ms, now_ms);
        p.is_playing = !p.is_playing;
        self.received_ms = now_ms;
        self.poller.track_ends_at(p.ends_at(now_ms));
        let c = if p.is_playing { Command::Play } else { Command::Pause };
        self.command(c, now_ms);
    }

    /// A hold let go before it became a long hold (the exit): one step
    /// back, or between the full screen and remote mode.
    fn hold_released(&mut self) {
        self.gear.clear();
        if self.picking.is_some() {
            // Back to the room in use; with none yet, a room must be chosen.
            if self.room.is_some() {
                self.picking = None;
            }
        } else if self.status == Status::Playing {
            self.remote = !self.remote;
            self.volume_mode = false;
            self.focus = Control::PlayPause;
            self.presses = 0;
            self.press_deadline = None;
            self.did = None;
            self.settings.remote = self.remote;
            self.save = true;
        }
    }

    /// A run of presses in remote mode, once no more came.
    fn gesture(&mut self, g: Gesture, now_ms: u64) {
        let skip = self.current.as_ref().is_some_and(|p| p.can_skip() || p.can_seek());
        match g {
            Gesture::PlayPause => self.toggle_play(now_ms),
            Gesture::Next | Gesture::Previous if !skip => {
                // Radio, TV, Line-In: nothing to skip to.
                self.sounds.push(Sound::End);
                return;
            }
            Gesture::Next => self.next(now_ms),
            Gesture::Previous => self.previous(now_ms),
        }
        self.did = Some((g, now_ms + SHOW_MS));
    }

    /// Back 10 s in a podcast; else the previous track.
    fn previous(&mut self, now_ms: u64) {
        if !self.seek(-SEEK_BACK_MS, now_ms) {
            self.command(Command::Previous, now_ms);
        }
    }

    /// Ahead 30 s in a podcast; else the next track.
    fn next(&mut self, now_ms: u64) {
        if !self.seek(SEEK_AHEAD_MS, now_ms) {
            self.command(Command::Next, now_ms);
        }
    }

    /// Moves within a podcast episode, shown at once; false if not one.
    fn seek(&mut self, delta_ms: i64, now_ms: u64) -> bool {
        let received_ms = self.received_ms;
        let Some(p) = self.current.as_mut().filter(|p| p.can_seek()) else { return false };
        let to = p.seek_target(p.progress_at(received_ms, now_ms), delta_ms);
        p.progress_ms = to;
        self.received_ms = now_ms;
        self.poller.track_ends_at(p.ends_at(now_ms));
        self.command(Command::Seek(to), now_ms);
        true
    }

    fn command(&mut self, command: Command, now_ms: u64) {
        if let Some(addr) = self.room.as_ref().map(|r| r.addr) {
            self.send(Request::Command { addr, command }, now_ms);
        }
    }

    fn adjusting_volume(&self) -> bool {
        self.volume_mode
    }

    /// The rooms came: keep their addresses, and find our room among them.
    fn rooms(&mut self, groups: Vec<Group>, now_ms: u64) {
        let mut hosts: Vec<_> = groups
            .iter()
            .flat_map(|g| g.members.iter())
            .filter_map(|m| match m.addr.ip() {
                IpAddr::V4(ip) => Some(ip),
                IpAddr::V6(_) => None,
            })
            .collect();
        hosts.sort();
        hosts.dedup();
        hosts.truncate(HOSTS_MAX);
        if hosts != self.settings.hosts {
            self.settings.hosts = hosts;
            self.save = true;
        }
        self.groups = groups;
        let want = self.room.as_ref().map(|r| r.uuid.clone()).or_else(|| self.settings.room.clone());
        let found = want.as_ref().and_then(|u| self.groups.iter().find(|g| g.has(u)).cloned().map(|g| (g, u.clone())));
        match found {
            Some((group, uuid)) => self.select(&group, &uuid, now_ms),
            None if self.groups.len() == 1 => {
                let g = self.groups[0].clone();
                self.settings.room = Some(g.coordinator.uuid.clone());
                self.settings.room_name = Some(g.coordinator.name.clone());
                self.save = true;
                self.select(&g, &g.coordinator.uuid, now_ms);
            }
            None => {
                // Our speaker is gone from the household, or none was chosen.
                if matches!(self.status, Status::Problem(_) | Status::Finding) {
                    self.status = Status::Starting;
                }
                if self.picking.is_none() {
                    self.room = None;
                    self.current = None;
                    self.status = Status::Starting;
                    self.picking = Some(0);
                }
            }
        }
        if let Some(at) = self.picking {
            self.picking = Some(at.min(self.groups.len().saturating_sub(1)));
        }
    }

    pub fn reply(&mut self, reply: Reply, now_ms: u64) {
        if self.art_asked.as_ref().is_some_and(|(id, _)| *id == reply.id) {
            let (_, url) = self.art_asked.take().expect("checked above");
            match reply.outcome {
                Outcome::Art(Some(image)) if Some(url.as_str()) == self.art_url() => self.art = Some((url, image)),
                Outcome::Art(Some(_)) => {}
                _ => self.art_failed = Some(url),
            }
            return;
        }
        if self.find_id == Some(reply.id) {
            self.find_id = None;
            match reply.outcome {
                Outcome::Rooms(groups) => {
                    self.failures = 0;
                    self.rooms_at_ms = now_ms + ROOMS_EVERY_MS;
                    self.rooms(groups, now_ms);
                }
                Outcome::Failed(p) => {
                    self.status = Status::Problem(p);
                    self.find_at_ms = now_ms + FIND_RETRY_MS;
                }
                _ => self.find_at_ms = now_ms + FIND_RETRY_MS,
            }
            return;
        }
        if self.rooms_id == Some(reply.id) {
            self.rooms_id = None;
            self.rooms_at_ms = now_ms + ROOMS_EVERY_MS;
            if let Outcome::Rooms(groups) = reply.outcome {
                self.rooms(groups, now_ms);
            }
            return;
        }
        let was_poll = self.poll_id == Some(reply.id);
        if was_poll {
            self.poll_id = None;
            self.poller.finished(now_ms);
        }
        match reply.outcome {
            Outcome::Player(mut playback) => {
                if !was_poll || reply.id < self.command_id {
                    return;
                }
                self.failures = 0;
                let key = Some(playback.key());
                if key != self.track_end_for {
                    self.poller.track_ends_at(playback.ends_at(now_ms));
                    self.track_end_for = key;
                }
                // While the ring sets the volume, the user's level stands.
                let local = self.current.as_ref().and_then(|p| p.volume);
                if (self.adjusting_volume() || self.throttle.is_waiting()) && playback.volume.is_some() {
                    playback.volume = local.or(playback.volume);
                }
                self.current = Some(playback);
                self.received_ms = now_ms;
                let p = self.current.as_ref().expect("just set");
                self.status = if p.idle { Status::Idle } else { Status::Playing };
                let controls = self.ring_controls();
                if !controls.contains(&self.focus) {
                    self.focus = Control::PlayPause;
                }
                if self.volume_mode && !controls.contains(&Control::Volume) {
                    self.volume_mode = false;
                    self.throttle.clear();
                }
            }
            Outcome::Done if reply.id == self.volume_id && self.adjusting_volume() => {}
            Outcome::Done => self.poller.soon(),
            Outcome::Refused => {
                if !was_poll {
                    self.sounds.push(Sound::End);
                }
                self.poller.soon();
            }
            Outcome::Failed(p) if was_poll => {
                self.failures += 1;
                if self.failures >= GONE_AFTER {
                    // The address may have changed, or the room regrouped.
                    self.status = Status::Problem(p);
                    self.find_at_ms = now_ms;
                }
            }
            Outcome::Failed(_) => self.poller.soon(),
            Outcome::Rooms(_) | Outcome::Art(_) => {}
        }
    }

    /// Time going by: finding, polls, the room list, art, remote presses.
    pub fn tick(&mut self, now_ms: u64) {
        let screen_on = self.light(now_ms) == Light::On;
        if self.press_deadline.is_some_and(|d| now_ms >= d) {
            let presses = std::mem::take(&mut self.presses);
            self.press_deadline = None;
            if let (Some(g), Screen::Remote) = (Gesture::of(presses), self.screen()) {
                self.gesture(g, now_ms);
            }
        }
        if let Some(v) = self.throttle.tick(now_ms) {
            self.command(Command::Volume(v), now_ms);
        }
        // Never found yet, or lost since: look (again).
        let lost = self.groups.is_empty() || matches!(self.status, Status::Problem(_));
        if lost && self.find_id.is_none() && now_ms >= self.find_at_ms {
            let mut hosts = self.settings.hosts.clone();
            if let Some(IpAddr::V4(ip)) = self.room.as_ref().map(|r| r.addr.ip()) {
                hosts.retain(|h| *h != ip);
                hosts.insert(0, ip);
            }
            self.find_at_ms = now_ms + FIND_RETRY_MS;
            self.send(Request::Find(hosts), now_ms);
        }
        let Some(room) = self.room.clone() else { return };
        if self.find_id.is_none() && self.rooms_id.is_none() && now_ms >= self.rooms_at_ms && screen_on {
            self.send(Request::Rooms(room.addr), now_ms);
        }
        let polling = !matches!(self.status, Status::Problem(_)) || self.failures < GONE_AFTER;
        if polling && self.find_id.is_none() && self.poller.due(now_ms, screen_on) {
            self.send(Request::Poll { addr: room.addr, room: room.name.clone() }, now_ms);
        }
        if let Some(url) = self.art_url().filter(|_| screen_on) {
            let held = self.art.as_ref().is_some_and(|(u, _)| u == url);
            let failed = self.art_failed.as_deref() == Some(url);
            if !held && !failed && self.art_asked.is_none() {
                let url = url.to_owned();
                let fallback = self.current.as_ref().and_then(|p| p.art_fallback.clone());
                self.send(Request::Art { url, fallback }, now_ms);
            }
        }
    }

    fn send(&mut self, request: Request, _now_ms: u64) {
        let id = self.next_id;
        self.next_id += 1;
        match &request {
            Request::Poll { .. } => {
                self.poll_id = Some(id);
                self.poller.started();
            }
            Request::Find(_) => self.find_id = Some(id),
            Request::Rooms(_) => self.rooms_id = Some(id),
            Request::Art { url, .. } => self.art_asked = Some((id, url.clone())),
            Request::Command { command: Command::Volume(_), .. } => {
                self.command_id = id;
                self.volume_id = id;
            }
            Request::Command { .. } => self.command_id = id,
        }
        self.out.push(Sent { id, request });
    }
}

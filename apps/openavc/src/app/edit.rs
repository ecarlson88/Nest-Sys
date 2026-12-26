//! Levels and choices: one opened by a click, or the volume knob. An open
//! one closes with a click or a hold, or after a while without input.

use super::{App, Stop};
use crate::level::Sender;
use crate::net::ToServer;
use crate::page::Kind;
use nest_ui::Sound;
use serde_json::Value;

/// How long an open level or list waits for input, so that the next person
/// to turn the ring does not change it unawares.
const CLOSE_MS: u64 = 5_000;
/// For this long after a turn the server's readings of the level are not
/// shown: they can be of a value sent before, and would pull it back.
const ECHO_MS: u64 = 800;

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// The ring sets the level.
    Level { control: usize },
    /// The ring is on a choice, sent by a click.
    Choice { control: usize, at: usize },
}

/// The level the ring moved last.
pub(super) struct Turned {
    pub id: String,
    value: f64,
    at_ms: u64,
    sender: Sender,
}

/// A whole number goes without its point, as a web page sends it.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

impl App {
    /// A level's value on the page shown: the hand's while it turns, else
    /// the server's; None when that is unknown.
    pub fn level(&self, control: usize) -> Option<f64> {
        let id = &self.control(control)?.id;
        match &self.turned {
            Some(t) if t.id == *id && self.now_ms < t.at_ms + ECHO_MS => Some(t.value),
            _ => self.reading(control)?.value,
        }
    }

    pub(super) fn open_level(&mut self, control: usize) {
        self.open = Some(Edit::Level { control });
    }

    pub(super) fn open_choice(&mut self, control: usize) {
        let Some(r) = self.reading(control) else { return };
        if r.choices.is_empty() {
            return self.sounds.push(Sound::End);
        }
        self.gear.clear();
        let at = r.chosen.unwrap_or(0);
        self.choice = r.choices.get(at).map(|(_, value)| value.clone());
        self.open = Some(Edit::Choice { control, at });
    }

    /// Keeps what is open on its control when the page has changed under it.
    pub(super) fn keep_open(&mut self, shown: &[usize]) {
        let focus = match self.on_page() {
            Some((_, Stop::Control(i))) if shown.contains(&i) => Some(i),
            _ => None,
        };
        let choices = focus.and_then(|i| self.reading(i)).map(|r| r.choices).unwrap_or_default();
        let level = focus.and_then(|i| self.control(i)).is_some_and(|c| matches!(c.kind, Kind::Level(_)));
        self.open = match (self.open.take(), focus) {
            (Some(Edit::Level { .. }), Some(control)) if level => Some(Edit::Level { control }),
            (Some(Edit::Choice { at, .. }), Some(control)) if !choices.is_empty() => {
                // Rows come and go above it: it stays on its own.
                let own = choices.iter().position(|(_, value)| Some(value) == self.choice.as_ref());
                let at = own.unwrap_or(at.min(choices.len() - 1));
                self.choice = Some(choices[at].1.clone());
                Some(Edit::Choice { control, at })
            }
            _ => None,
        };
    }

    pub(super) fn turn_edit(&mut self, detents: i32) {
        match self.open.clone() {
            Some(Edit::Level { control }) => self.turn_level(control, detents),
            Some(Edit::Choice { control, at }) => {
                let choices = self.reading(control).map(|r| r.choices).unwrap_or_default();
                let steps = self.gear.feed(detents);
                let at = self.along(at, steps, choices.len().max(1));
                self.choice = choices.get(at).map(|(_, value)| value.clone());
                self.open = Some(Edit::Choice { control, at });
            }
            None => {}
        }
    }

    pub(super) fn click_edit(&mut self) {
        match self.open.take() {
            Some(Edit::Choice { control, at }) => {
                let (Some(c), Some(r)) = (self.control(control), self.reading(control)) else { return };
                let Some((_, value)) = r.choices.get(at).cloned() else { return };
                let id = c.id.clone();
                let select = c.kind == Kind::Select;
                self.sent.push(if select { ToServer::Change(id, value) } else { ToServer::Select(id, value) });
            }
            _ => self.flush(),
        }
    }

    /// While muted, the first turn only unmutes.
    pub(super) fn turn_volume(&mut self, level: usize, mute: Option<usize>, detents: i32) {
        let muted = mute.filter(|m| self.reading(*m).is_some_and(|r| r.on));
        // The server may not have said yet that it is unmuted.
        let just = self.unmuted_ms.is_some_and(|at| self.now_ms < at + ECHO_MS);
        match muted.filter(|_| !just) {
            Some(m) if self.up() => {
                self.toggle(m);
                self.unmuted_ms = Some(self.now_ms);
                self.sounds.push(Sound::Tick);
            }
            _ => self.turn_level(level, detents),
        }
    }

    fn turn_level(&mut self, control: usize, detents: i32) {
        let from = self.level(control).filter(|_| self.up());
        let Some((from, Kind::Level(scale), id)) =
            from.and_then(|v| self.control(control).map(|c| (v, c.kind.clone(), c.id.clone())))
        else {
            return self.sounds.push(Sound::End);
        };
        let value = scale.turn(from, detents);
        if value == from {
            return self.sounds.push(Sound::End);
        }
        self.sounds.push(Sound::Tick);
        if self.turned.as_ref().is_none_or(|t| t.id != id) {
            self.flush();
            let sender = Sender::new(scale.rate_ms, scale.on_release);
            self.turned = Some(Turned { id, value, at_ms: 0, sender });
        }
        if let Some(t) = &mut self.turned {
            (t.value, t.at_ms) = (value, self.now_ms);
            t.sender.set(value, self.now_ms);
        }
        self.send_due();
    }

    fn send_due(&mut self) {
        let now = self.now_ms;
        if let Some((id, value)) = self.turned.as_mut().and_then(|t| Some((t.id.clone(), t.sender.due(now)?))) {
            self.sent.push(ToServer::Change(id, number(value)));
        }
    }

    /// Sends a level's last value now, if it has not gone yet.
    pub(super) fn flush(&mut self) {
        if let Some((id, value)) = self.turned.as_mut().and_then(|t| Some((t.id.clone(), t.sender.finish()?))) {
            self.sent.push(ToServer::Change(id, number(value)));
        }
    }

    /// Forgets the level the ring moved, and any value of it not sent.
    pub(super) fn drop_turned(&mut self) {
        self.turned = None;
    }

    pub(super) fn tick_edit(&mut self) {
        self.send_due();
        if self.open.is_some() && self.now_ms >= self.input_ms + CLOSE_MS && !self.down {
            self.flush();
            self.open = None;
        }
    }
}

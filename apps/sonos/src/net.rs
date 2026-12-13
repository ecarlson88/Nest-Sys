//! The messages between the app and its network thread. The thread answers
//! every `Sent` with exactly one `Reply` of the same id, within its time
//! limits, one at a time in id order: the app's rule that a poll sent
//! before a command is not shown depends on it.

use crate::sonos::{Command, Group, Playback};
use nest_ui::canvas::Image;
use std::net::{Ipv4Addr, SocketAddr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Find any speaker (these addresses first, then SSDP, then a sweep)
    /// and ask it for the rooms.
    Find(Vec<Ipv4Addr>),
    /// The rooms again, asked of this speaker.
    Rooms(SocketAddr),
    /// What the room led by this coordinator is playing; the room's name
    /// stands in for a title on TV and Line-In.
    Poll {
        addr: SocketAddr,
        room: String,
    },
    Command {
        addr: SocketAddr,
        command: Command,
    },
    /// The art at this `http://` URL, decoded (`art::decode`); if that
    /// can't be had, the art at `fallback` (the speaker's own copy).
    Art {
        url: String,
        fallback: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Rises from 1, so a later request has a larger id.
    pub id: u64,
    pub request: Request,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No address on the Wi-Fi.
    NoWifi,
    /// Nothing answered: no speakers here.
    NotFound,
    /// The room's speaker stopped answering.
    Gone,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Problem::NoWifi => "Waiting for Wi-Fi.",
            Problem::NotFound => "No Sonos speakers found on this Wi-Fi. Trying again.",
            Problem::Gone => "The speaker isn't answering. Trying again.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A Find's or Rooms' answer.
    Rooms(Vec<Group>),
    Player(Playback),
    /// A command was carried out.
    Done,
    /// The speaker would not (a skip on radio, pause when stopped).
    Refused,
    Failed(Problem),
    /// An `Art` request's image; None when it could not be had.
    Art(Option<Image>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub outcome: Outcome,
}

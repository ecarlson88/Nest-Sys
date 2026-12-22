//! The messages between the app and its network thread. The thread answers
//! every `Sent` with exactly one `Reply` of the same id, within its time
//! limits, one at a time in id order: the app's rule that a poll sent
//! before a command is not shown depends on it.

use crate::api::{Item, Kind, Player};
use nest_ui::canvas::Image;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    /// 0 to 100; `group` for a group leader, whose whole group follows.
    Volume {
        percent: u8,
        group: bool,
    },
    /// Replaces what the player was playing with `media` (a URI), started
    /// at `start_item` (a track's URI inside an album or playlist).
    Play {
        media: String,
        start_item: Option<String>,
        shuffle: bool,
    },
}

/// A listing the app can page through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum List {
    Library { kind: Kind, favorite: bool },
    AlbumTracks(Item),
    PlaylistTracks(Item),
    ArtistAlbums(Item),
    Recent,
    Search(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The server: at this `host:port` if it answers there, else by a sweep
    /// of the unit's network. The worker keeps what it finds for the
    /// requests after.
    Find(Option<String>),
    Players,
    /// One player, by `player_id`.
    Poll(String),
    Command {
        player: String,
        command: Command,
    },
    Page {
        list: List,
        offset: usize,
    },
    /// Where each letter starts in a library listing.
    Letters(List),
    /// The art at this `http://` URL, decoded (`art::decode`).
    Art(String),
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
    /// No server found.
    NotFound,
    /// The server stopped answering.
    Gone,
    /// The token was refused.
    SignedOut,
    /// A server with no users yet.
    NotSetUp,
    /// The server answered the command with an error.
    Refused,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Problem::NoWifi => "Waiting for Wi-Fi.",
            Problem::NotFound => "No Music Assistant found on this Wi-Fi. Trying again.",
            Problem::Gone => "Can't reach Music Assistant. Trying again.",
            Problem::SignedOut => "Signed out.",
            Problem::NotSetUp => "Music Assistant isn't set up yet.",
            Problem::Refused => "Music Assistant wouldn't do that.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The server's `host:port`.
    Found(String),
    Players(Vec<Player>),
    /// None when the server does not know the player.
    Player(Option<Player>),
    /// A command was carried out.
    Done,
    Page(Vec<Item>),
    /// A search's answer, by kind.
    Grouped(Vec<(Kind, Vec<Item>)>),
    Letters(Vec<(char, usize)>),
    /// An `Art` request's image; None when it could not be had.
    Art(Option<Image>),
    Failed(Problem),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub outcome: Outcome,
}

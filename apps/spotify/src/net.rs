//! The messages between the app and its network thread. The thread (M3)
//! turns each `Sent` into one Web API request and answers every one with
//! exactly one `Reply` of the same id, within its time limits, carrying
//! them out one at a time in id order: the app's rule that a poll sent
//! before a command is not shown depends on it.

use crate::player::Playback;
use nest_ui::canvas::Image;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `GET /v1/me/player`.
    Poll,
    Play,
    Pause,
    Next,
    Previous,
    /// Percent, 0 to 100.
    Volume(u8),
    /// The album art at this URL, downloaded and decoded (`art::decode`).
    /// Answered with `Outcome::Art`, `Art(None)` for any failure; the app
    /// also takes any other answer as no art, but a 429 as a 429.
    Art(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Rises from 1, so a later request has a larger id.
    pub id: u64,
    pub request: Request,
}

/// What can go wrong, as the user is told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Offline,
    RateLimited,
    Premium,
    Server,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Problem::Offline => "Can't reach Spotify. Check Wi-Fi.",
            Problem::RateLimited => "Spotify asked us to slow down. Trying again soon.",
            Problem::Premium => "Spotify Premium is needed to control playback.",
            Problem::Server => "Spotify isn't responding. Trying again.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A poll's answer; None when nothing is playing (204).
    Player(Option<Playback>),
    /// A command was carried out.
    Done,
    Failed(Problem),
    RateLimited {
        retry_after_ms: u64,
    },
    /// An `Art` request's image; None when it could not be had.
    Art(Option<Image>),
    /// The refresh token was refused: the user must sign in again.
    SignInExpired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub outcome: Outcome,
}

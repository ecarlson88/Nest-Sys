//! The network thread. It takes the app's `Sent` requests one at a time, in
//! id order, and answers each with exactly one `Reply` of the same id,
//! whatever happens: a panic or a failure is a reply, never silence.

use crate::client::{Client, Token, Unauthorized};
use crate::credentials::{self, Credentials};
use crate::net::{Outcome, Problem, Reply, Request, Sent};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A token is renewed this long before it runs out.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/// What Spotify says about a token's life is believed up to this much.
const EXPIRY_MAX: Duration = Duration::from_secs(24 * 3600);

pub struct Worker {
    requests: Sender<Sent>,
    replies: Receiver<Reply>,
    thread: JoinHandle<()>,
}

impl Worker {
    /// Starts the thread. `dir` is the app's folder, where the credentials are kept.
    pub fn spawn(client: Client, credentials: Credentials, dir: PathBuf) -> Worker {
        let (requests, inbox) = channel::<Sent>();
        let (outbox, replies) = channel::<Reply>();
        let mut state = State { client, credentials, dir, access: None, signed_out: false };
        let thread = std::thread::spawn(move || {
            let mut pending = VecDeque::new();
            loop {
                if pending.is_empty() {
                    match inbox.recv() {
                        Ok(sent) => pending.push_back(sent),
                        Err(_) => break,
                    }
                }
                pending.extend(inbox.try_iter());
                let Some(sent) = pending.pop_front() else { continue };
                // A volume with another volume right behind it is out of date: it is
                // answered, in its turn, without a call, so that a slow network does
                // not make turning the ring a queue of calls each waiting its limit.
                let superseded = matches!(sent.request, Request::Volume(_))
                    && matches!(pending.front(), Some(next) if matches!(next.request, Request::Volume(_)));
                let outcome = if superseded { Outcome::Done } else { guarded(|| state.handle(&sent.request)) };
                if outbox.send(Reply { id: sent.id, outcome }).is_err() {
                    break;
                }
            }
        });
        Worker { requests, replies, thread }
    }

    /// Queues a request; never blocks.
    pub fn send(&self, sent: Sent) {
        let _ = self.requests.send(sent);
    }

    /// The replies that have arrived, oldest first; never blocks.
    pub fn replies(&self) -> Vec<Reply> {
        self.replies.try_iter().collect()
    }

    /// Asks the thread to end after the request in flight (at most the client's limit),
    /// and hands back its handle for a caller that wants to wait. Dropping a worker
    /// does the same without the handle.
    pub fn close(self) -> JoinHandle<()> {
        self.thread
    }
}

/// A panic in a request is a server problem, not a dead thread.
fn guarded(f: impl FnOnce() -> Outcome) -> Outcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Outcome::Failed(Problem::Server))
}

struct State {
    client: Client,
    credentials: Credentials,
    dir: PathBuf,
    /// The access token and when to stop using it.
    access: Option<(String, Instant)>,
    signed_out: bool,
}

impl State {
    fn handle(&mut self, request: &Request) -> Outcome {
        if self.signed_out {
            return Outcome::SignInExpired;
        }
        // The image host takes no token.
        if matches!(request, Request::Art(_)) {
            return self.client.send("", request).unwrap_or(Outcome::Failed(Problem::Server));
        }
        let token = match self.token(false) {
            Ok(t) => t,
            Err(outcome) => return outcome,
        };
        match self.client.send(&token, request) {
            Ok(outcome) => outcome,
            Err(Unauthorized) => {
                let token = match self.token(true) {
                    Ok(t) => t,
                    Err(outcome) => return outcome,
                };
                // A second refusal with a fresh token is Spotify's problem, not a sign-out.
                self.client.send(&token, request).unwrap_or(Outcome::Failed(Problem::Server))
            }
        }
    }

    /// A usable access token, refreshing when there is none, it is near its end, or `force`.
    fn token(&mut self, force: bool) -> Result<String, Outcome> {
        if let Some((token, until)) = &self.access {
            if !force && Instant::now() < *until {
                return Ok(token.clone());
            }
        }
        match self.client.refresh(&self.credentials.client_id, &self.credentials.refresh_token) {
            Ok(Token { access, expires_in_s, refresh }) => {
                if let Some(new) = refresh.filter(|r| *r != self.credentials.refresh_token) {
                    self.credentials.refresh_token = new;
                    // The new token is used from memory even when it cannot be kept.
                    if let Err(e) = credentials::save(&self.dir, &self.credentials) {
                        eprintln!("spotify: could not save the sign-in: {e}");
                    }
                }
                let valid = Duration::from_secs(expires_in_s).min(EXPIRY_MAX).saturating_sub(EXPIRY_MARGIN);
                self.access = Some((access.clone(), Instant::now() + valid));
                Ok(access)
            }
            Err(outcome) => {
                self.access = None;
                self.signed_out |= outcome == Outcome::SignInExpired;
                Err(outcome)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_a_server_problem() {
        let outcome = guarded(|| panic!("boom"));
        assert_eq!(outcome, Outcome::Failed(Problem::Server));
        assert_eq!(guarded(|| Outcome::Done), Outcome::Done);
    }
}

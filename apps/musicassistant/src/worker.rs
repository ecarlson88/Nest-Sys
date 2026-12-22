//! The network thread. It takes the app's `Sent` requests one at a time, in
//! id order, and answers each with exactly one `Reply` of the same id,
//! whatever happens: a panic or a failure is a reply, never silence. It
//! keeps the server's address from the last `Find`.

use crate::api::{self, Kind};
use crate::net::{Command, List, Outcome, Problem, Reply, Request, Sent};
use crate::{discover, http};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Items asked for a page.
pub const PAGE: usize = 50;
/// Items of each kind asked for a search.
pub const SEARCH_LIMIT: usize = 10;

/// How a Find looks beyond the address it is given, and the token.
#[derive(Clone)]
pub struct Config {
    /// The server's port when sweeping: 8095, other than in tests.
    pub port: u16,
    pub sweep: bool,
    pub token: String,
}

impl Default for Config {
    fn default() -> Config {
        Config { port: api::DEFAULT_PORT, sweep: true, token: String::new() }
    }
}

// Written by hand so that no log or panic text can carry the token.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("port", &self.port)
            .field("sweep", &self.sweep)
            .field("token", &"<hidden>")
            .finish()
    }
}

/// What the thread keeps between requests.
struct State {
    port: u16,
    sweep: bool,
    token: Arc<Mutex<String>>,
    server: Option<SocketAddr>,
}

pub struct Worker {
    requests: Sender<Sent>,
    replies: Receiver<Reply>,
    token: Arc<Mutex<String>>,
}

impl Worker {
    pub fn spawn(config: Config) -> Worker {
        let (requests, inbox) = channel::<Sent>();
        let (outbox, replies) = channel::<Reply>();
        let token = Arc::new(Mutex::new(config.token));
        let mut state = State { port: config.port, sweep: config.sweep, token: Arc::clone(&token), server: None };
        std::thread::spawn(move || {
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
                // A volume with another volume right behind it is out of
                // date: answered without a call, so that turning the ring on
                // a slow network is not a queue of calls.
                let is_volume = |r: &Request| matches!(r, Request::Command { command: Command::Volume { .. }, .. });
                let superseded = is_volume(&sent.request) && pending.front().is_some_and(|n| is_volume(&n.request));
                let outcome = if superseded { Outcome::Done } else { guarded(|| handle(&mut state, &sent.request)) };
                if outbox.send(Reply { id: sent.id, outcome }).is_err() {
                    break;
                }
            }
        });
        Worker { requests, replies, token }
    }

    /// Queues a request; never blocks.
    pub fn send(&self, sent: Sent) {
        let _ = self.requests.send(sent);
    }

    /// The replies that have arrived, oldest first; never blocks.
    pub fn replies(&self) -> Vec<Reply> {
        self.replies.try_iter().collect()
    }

    /// The token for the requests after this, as after signing in again.
    pub fn set_token(&self, token: String) {
        *self.token.lock().unwrap_or_else(|e| e.into_inner()) = token;
    }
}

/// A panic in a request is a server that went away, not a dead thread.
fn guarded(f: impl FnOnce() -> Outcome) -> Outcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Outcome::Failed(Problem::Gone))
}

fn failed(e: api::Error) -> Outcome {
    Outcome::Failed(match e {
        api::Error::Net | api::Error::Bad => Problem::Gone,
        api::Error::SignedOut => Problem::SignedOut,
        api::Error::NotSetUp => Problem::NotSetUp,
        api::Error::Refused(details) => {
            eprintln!("musicassistant: refused: {details}");
            Problem::Refused
        }
    })
}

fn handle(state: &mut State, request: &Request) -> Outcome {
    match request {
        Request::Find(saved) => find(state, saved.as_deref()),
        Request::Art(url) => Outcome::Art(art(url).map_err(|e| eprintln!("musicassistant: {e}")).ok()),
        Request::Players => call(state, "players/all", json!({}), api::TIMEOUT)
            .map_or_else(failed, |v| Outcome::Players(api::players(&v))),
        Request::Poll(id) => call(state, "players/get", json!({ "player_id": id }), api::TIMEOUT)
            // One the player list would leave out (grouped under another,
            // hidden, unavailable) is no longer one to control.
            .map_or_else(failed, |v| Outcome::Player(api::players(&json!([v])).pop())),
        Request::Command { player, command } => {
            let (name, args) = command_call(player, command);
            call(state, name, args, api::TIMEOUT).map_or_else(failed, |_| Outcome::Done)
        }
        Request::Page { list, offset } => page(state, list, *offset),
        Request::Letters(list) => match list {
            List::Library { kind: kind @ (Kind::Artist | Kind::Album | Kind::Track), favorite } => {
                let name = format!("music/{}/letter_index", kind.api_base());
                let args = if *favorite { json!({ "favorite": true }) } else { json!({}) };
                call(state, &name, args, api::TIMEOUT).map_or_else(failed, |v| Outcome::Letters(api::letters(&v)))
            }
            _ => Outcome::Letters(Vec::new()),
        },
    }
}

fn call(state: &State, command: &str, args: Value, timeout: Duration) -> Result<Value, api::Error> {
    let server = state.server.ok_or(api::Error::Net)?;
    let token = state.token.lock().unwrap_or_else(|e| e.into_inner()).clone();
    api::call(server, &token, command, args, timeout)
}

/// The command and its arguments for a player command.
pub fn command_call(player: &str, command: &Command) -> (&'static str, Value) {
    match command {
        Command::PlayPause => ("players/cmd/play_pause", json!({ "player_id": player })),
        Command::Next => ("players/cmd/next", json!({ "player_id": player })),
        Command::Previous => ("players/cmd/previous", json!({ "player_id": player })),
        Command::Volume { percent, group: true } => {
            ("players/cmd/group_volume", json!({ "player_id": player, "volume_level": percent }))
        }
        Command::Volume { percent, group: false } => {
            ("players/cmd/volume_set", json!({ "player_id": player, "volume_level": percent }))
        }
        Command::Play { media, start_item, shuffle } => {
            let mut args = json!({ "queue_id": player, "media": media, "option": "replace" });
            if let Some(start) = start_item {
                args["start_item"] = json!(start);
            }
            if *shuffle {
                args["shuffle"] = json!(true);
            }
            ("player_queues/play_media", args)
        }
    }
}

fn page(state: &State, list: &List, offset: usize) -> Outcome {
    let of = |item: &api::Item| json!({ "item_id": item.item_id, "provider_instance_id_or_domain": item.provider });
    // Album tracks and an artist's albums come whole: a later page is empty.
    let whole = |state: &State, name: &str, args: Value| {
        if offset > 0 {
            return Outcome::Page(Vec::new());
        }
        call(state, name, args, api::TIMEOUT).map_or_else(failed, |v| Outcome::Page(api::items(&v)))
    };
    match list {
        List::Library { kind, favorite } => {
            let mut args = json!({ "limit": PAGE, "offset": offset });
            if *favorite {
                args["favorite"] = json!(true);
            }
            let name = format!("music/{}/library_items", kind.api_base());
            call(state, &name, args, api::TIMEOUT).map_or_else(failed, |v| Outcome::Page(api::items(&v)))
        }
        List::AlbumTracks(album) => whole(state, "music/albums/album_tracks", of(album)),
        List::ArtistAlbums(artist) => whole(state, "music/artists/artist_albums", of(artist)),
        List::PlaylistTracks(playlist) => {
            let mut args = of(playlist);
            args["limit"] = json!(PAGE);
            args["offset"] = json!(offset);
            call(state, "music/playlists/playlist_tracks", args, api::TIMEOUT)
                .map_or_else(failed, |v| Outcome::Page(api::items(&v)))
        }
        List::Recent => whole(state, "music/recently_played_items", json!({ "limit": PAGE })),
        List::Search(text) => {
            if offset > 0 {
                return Outcome::Grouped(Vec::new());
            }
            let args = json!({
                "search_query": text,
                "media_types": ["artist", "album", "track", "playlist", "radio"],
                "limit": SEARCH_LIMIT,
            });
            call(state, "music/search", args, api::SEARCH_TIMEOUT)
                .map_or_else(failed, |v| Outcome::Grouped(api::search(&v)))
        }
    }
}

/// The server at `saved` if it answers there, else the first found by a sweep.
fn find(state: &mut State, saved: Option<&str>) -> Outcome {
    if let Some(addr) = saved.and_then(|s| s.to_socket_addrs().ok()).and_then(|mut a| a.find(SocketAddr::is_ipv4)) {
        if api::is_server(addr) {
            state.server = Some(addr);
            return Outcome::Found(saved.unwrap_or_default().to_string());
        }
    }
    if state.sweep {
        let Some(own) = discover::own_address() else { return Outcome::Failed(Problem::NoWifi) };
        if let Some(addr) = discover::sweep(own, state.port).into_iter().find(|a| api::is_server(*a)) {
            state.server = Some(addr);
            return Outcome::Found(addr.to_string());
        }
    }
    Outcome::Failed(Problem::NotFound)
}

/// Redirects followed for art, at most.
const REDIRECTS: usize = 3;

fn art(url: &str) -> Result<nest_ui::canvas::Image, String> {
    let mut url = url.to_string();
    for _ in 0..=REDIRECTS {
        let rest = url.strip_prefix("http://").ok_or_else(|| format!("art: not plain http: {url}"))?;
        let (hostport, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
        let with_port = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
        let mut addrs: Vec<SocketAddr> =
            with_port.to_socket_addrs().map_err(|e| format!("art: {hostport}: {e}"))?.collect();
        // The unit's network is IPv4: its addresses first, the rest after.
        addrs.sort_by_key(|a| !a.is_ipv4());
        let headers = [("Host", hostport)];
        let mut answer = None;
        let mut last = None;
        for addr in addrs.into_iter().take(4) {
            match http::request(addr, "GET", &path, &headers, b"", Duration::from_secs(5), crate::art::ART_MAX_BYTES) {
                Ok(r) => {
                    answer = Some(r);
                    break;
                }
                // Another address may answer where this one would not connect.
                Err(e @ http::Error::Net(_)) => last = Some(e),
                Err(e) => return Err(format!("art: {hostport}: {e:?}")),
            }
        }
        let r = answer.ok_or_else(|| format!("art: {hostport}: {last:?}"))?;
        match (r.status, r.location) {
            (200, _) => return crate::art::decode(&r.body),
            (301 | 302 | 303 | 307 | 308, Some(to)) => {
                url = if to.starts_with('/') { format!("http://{hostport}{to}") } else { to };
            }
            (status, _) => return Err(format!("art: {hostport}: HTTP {status}")),
        }
    }
    Err("art: too many redirects".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_a_gone_server() {
        assert_eq!(guarded(|| panic!("boom")), Outcome::Failed(Problem::Gone));
    }

    #[test]
    fn the_token_is_never_in_debug() {
        let text = format!("{:?}", Config { token: "secret-token".into(), ..Config::default() });
        assert!(!text.contains("secret-token"), "{text}");
    }

    #[test]
    fn play_replaces_and_starts_at_the_track() {
        let command =
            Command::Play { media: "lib://album/1".into(), start_item: Some("lib://track/3".into()), shuffle: false };
        let (name, args) = command_call("office", &command);
        assert_eq!(name, "player_queues/play_media");
        assert_eq!(
            args,
            json!({ "queue_id": "office", "media": "lib://album/1", "option": "replace", "start_item": "lib://track/3" })
        );
    }
}

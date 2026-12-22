//! Music Assistant's API as the app uses it: one command a request, `POST
//! /api` with a bearer token, and what the answers mean. Everything read from
//! the server is checked field by field: a missing or odd field leaves an
//! item out or shows it plainly, never a panic.

use crate::http;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 8095;
pub const TIMEOUT: Duration = Duration::from_millis(2500);
/// A search asks streaming services too, which can be slow.
pub const SEARCH_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No answer: could not connect, or timed out.
    Net,
    /// 401: the token was refused (expired or revoked).
    SignedOut,
    /// 503: a server with no users yet.
    NotSetUp,
    /// The server answered the command with an error.
    Refused(String),
    /// Not the answer expected.
    Bad,
}

/// A command's body. `message_id` is a string on the wire.
pub fn body(message_id: u64, command: &str, args: Value) -> Vec<u8> {
    json!({ "message_id": message_id.to_string(), "command": command, "args": args }).to_string().into_bytes()
}

/// One command. A successful answer is the command's result itself; an
/// error is `{ "error_code": n, "details": "..." }` with a 4xx or 5xx status.
pub fn call(addr: SocketAddr, token: &str, command: &str, args: Value, timeout: Duration) -> Result<Value, Error> {
    let auth = format!("Bearer {token}");
    let headers = [("Authorization", auth.as_str()), ("Content-Type", "application/json")];
    let r = http::request(addr, "POST", "/api", &headers, &body(1, command, args), timeout, http::BODY_MAX).map_err(
        |e| match e {
            http::Error::Net(_) => Error::Net,
            http::Error::Bad(_) => Error::Bad,
        },
    )?;
    let parsed = serde_json::from_slice::<Value>(&r.body).ok();
    match r.status {
        200..=299 => parsed.ok_or(Error::Bad),
        401 => Err(Error::SignedOut),
        503 => Err(Error::NotSetUp),
        _ => match parsed {
            Some(v) if v.get("error_code").is_some() => {
                let details = v.get("details").and_then(Value::as_str).unwrap_or("").to_string();
                Err(Error::Refused(details))
            }
            _ => Err(Error::Bad),
        },
    }
}

/// Whether a Music Assistant server answers at `addr`: its `GET /info`,
/// which needs no token, has a `server_id`.
pub fn is_server(addr: SocketAddr) -> bool {
    let Ok(r) = http::request(addr, "GET", "/info", &[], &[], TIMEOUT, 64 * 1024) else { return false };
    r.status == 200
        && serde_json::from_slice::<Value>(&r.body)
            .ok()
            .is_some_and(|v| v.get("server_id").and_then(Value::as_str).is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Playing,
    Paused,
    Idle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub image_url: Option<String>,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub state: PlayState,
    /// The group's volume for a group leader, else the player's; 0 to 100.
    pub volume: Option<u8>,
    /// How many other players are grouped with it.
    pub group: usize,
    pub media: Option<Media>,
    /// Where playback was at `elapsed_at` (server time, seconds).
    pub elapsed_ms: Option<u64>,
    pub elapsed_at: Option<f64>,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

fn ms(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_f64).filter(|s| s.is_finite() && *s >= 0.0).map(|s| (s * 1000.0) as u64)
}

fn percent(v: &Value, key: &str) -> Option<u8> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 100.0).round() as u8)
}

/// One player, if `v` is one: it has a `player_id`.
pub fn player(v: &Value) -> Option<Player> {
    let id = text(v, "player_id")?;
    let name = text(v, "name").or_else(|| text(v, "display_name")).unwrap_or_else(|| id.clone());
    let state = match v.get("playback_state").and_then(Value::as_str) {
        Some("playing") => PlayState::Playing,
        Some("paused") => PlayState::Paused,
        _ => PlayState::Idle,
    };
    let group = v
        .get("group_members")
        .and_then(Value::as_array)
        .map(|m| m.iter().filter(|x| x.as_str().is_some_and(|x| x != id)).count())
        .unwrap_or(0);
    let volume =
        if group > 0 { percent(v, "group_volume").or(percent(v, "volume_level")) } else { percent(v, "volume_level") };
    let media = v.get("current_media").filter(|m| m.is_object()).map(|m| Media {
        title: text(m, "title").unwrap_or_default(),
        artist: text(m, "artist").unwrap_or_default(),
        album: text(m, "album").unwrap_or_default(),
        image_url: text(m, "image_url"),
        duration_ms: ms(m, "duration").filter(|d| *d > 0),
    });
    let elapsed_at = v.get("elapsed_time_last_updated").and_then(Value::as_f64).filter(|t| t.is_finite());
    Some(Player { id, name, state, volume, group, media, elapsed_ms: ms(v, "elapsed_time"), elapsed_at })
}

/// The players a person can choose: available, enabled, not hidden, and not
/// a member of another's group (the leader stands for the group).
pub fn players(v: &Value) -> Vec<Player> {
    let Some(list) = v.as_array() else { return Vec::new() };
    list.iter()
        .filter(|p| {
            let yes = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
            yes("available")
                && p.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                && !yes("hide_in_ui")
                && p.get("synced_to").and_then(Value::as_str).is_none()
        })
        .filter_map(player)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Artist,
    Album,
    Track,
    Playlist,
    Radio,
}

impl Kind {
    /// The commands' path part: `music/<base>/library_items`.
    pub fn api_base(self) -> &'static str {
        match self {
            Kind::Artist => "artists",
            Kind::Album => "albums",
            Kind::Track => "tracks",
            Kind::Playlist => "playlists",
            Kind::Radio => "radios",
        }
    }

    pub fn from_media_type(t: &str) -> Option<Kind> {
        Some(match t {
            "artist" => Kind::Artist,
            "album" => Kind::Album,
            "track" => Kind::Track,
            "playlist" => Kind::Playlist,
            "radio" => Kind::Radio,
            _ => return None,
        })
    }

    /// A heading in search results.
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Artist => "Artists",
            Kind::Album => "Albums",
            Kind::Track => "Tracks",
            Kind::Playlist => "Playlists",
            Kind::Radio => "Radio",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    /// The artist, for albums and tracks; empty otherwise.
    pub detail: String,
    pub uri: String,
    pub item_id: String,
    pub provider: String,
}

fn item(v: &Value) -> Option<Item> {
    let kind = Kind::from_media_type(v.get("media_type")?.as_str()?)?;
    let uri = text(v, "uri")?;
    let detail = match kind {
        Kind::Album | Kind::Track => v
            .get("artists")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|a| text(a, "name"))
            .unwrap_or_default(),
        _ => String::new(),
    };
    Some(Item {
        kind,
        name: text(v, "name").unwrap_or_else(|| "Unknown".into()),
        detail,
        uri,
        item_id: text(v, "item_id").unwrap_or_default(),
        provider: text(v, "provider").unwrap_or_default(),
    })
}

/// A list answer's items; anything that is not a playable kind with a `uri` is left out.
pub fn items(v: &Value) -> Vec<Item> {
    v.as_array().map(|a| a.iter().filter_map(item).collect()).unwrap_or_default()
}

/// A search's answer as (kind, items), in menu order, empty kinds left out.
pub fn search(v: &Value) -> Vec<(Kind, Vec<Item>)> {
    [
        ("artists", Kind::Artist),
        ("albums", Kind::Album),
        ("tracks", Kind::Track),
        ("playlists", Kind::Playlist),
        ("radio", Kind::Radio),
    ]
    .into_iter()
    .filter_map(|(key, kind)| {
        let found: Vec<Item> =
            v.get(key).map(items).unwrap_or_default().into_iter().filter(|i| i.kind == kind).collect();
        (!found.is_empty()).then_some((kind, found))
    })
    .collect()
}

/// `letter_index`'s answer: where each letter starts in the listing.
pub fn letters(v: &Value) -> Vec<(char, usize)> {
    let Some(list) = v.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|e| {
            let s = e.get("letter")?.as_str()?;
            let mut chars = s.chars();
            let (c, None) = (chars.next()?, chars.next()) else { return None };
            Some((c, usize::try_from(e.get("offset")?.as_u64()?).ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn a_command_body_has_id_command_and_args() {
        let v: Value = serde_json::from_slice(&body(7, "players/all", json!({}))).unwrap();
        assert_eq!(v, json!({"message_id": "7", "command": "players/all", "args": {}}));
    }

    fn player(id: &str, extra: Value) -> Value {
        let mut p = json!({
            "player_id": id, "name": id, "available": true, "enabled": true, "hide_in_ui": false,
            "playback_state": "idle", "volume_level": 20, "group_members": [], "synced_to": null,
        });
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    }

    #[test]
    fn players_leave_out_hidden_disabled_unavailable_and_synced() {
        let v = json!([
            player("kitchen", json!({})),
            player("bath", json!({"hide_in_ui": true})),
            player("garage", json!({"enabled": false})),
            player("porch", json!({"available": false})),
            player("living", json!({"group_members": ["living", "dining", "den"], "group_volume": 35})),
            player("dining", json!({"synced_to": "living"})),
        ]);
        let ps = players(&v);
        let ids: Vec<&str> = ps.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["kitchen", "living"]);
        assert_eq!(ps[1].group, 2);
        assert_eq!(ps[1].volume, Some(35));
        assert_eq!(ps[0].volume, Some(20));
    }

    #[test]
    fn a_playing_player_has_its_media() {
        let v = player(
            "kitchen",
            json!({
                "playback_state": "playing", "elapsed_time": 12.5, "elapsed_time_last_updated": 1000.0,
                "current_media": {"uri": "lib://track/1", "title": "Blue", "artist": "Joni", "album": "Blue",
                    "image_url": "http://ma:8095/imageproxy/ab", "duration": 215.0},
            }),
        );
        let p = super::player(&v).unwrap();
        assert_eq!(p.state, PlayState::Playing);
        let m = p.media.unwrap();
        assert_eq!((m.title.as_str(), m.artist.as_str()), ("Blue", "Joni"));
        assert_eq!(m.duration_ms, Some(215_000));
        assert_eq!(m.image_url.as_deref(), Some("http://ma:8095/imageproxy/ab"));
        assert_eq!(p.elapsed_ms, Some(12_500));
        assert_eq!(p.elapsed_at, Some(1000.0));
    }

    fn item(kind: &str, name: &str) -> Value {
        json!({"media_type": kind, "name": name, "uri": format!("lib://{kind}/{name}"), "item_id": name,
            "provider": "library", "artists": [{"name": "Someone", "item_id": "9", "provider": "library"}]})
    }

    #[test]
    fn search_results_are_in_order_with_empty_kinds_left_out() {
        let v = json!({"artists": [], "albums": [], "tracks": [item("track", "a")], "playlists": [],
            "radio": [item("radio", "r")], "genres": [item("genre", "g")]});
        let groups = search(&v);
        let kinds: Vec<Kind> = groups.iter().map(|g| g.0).collect();
        assert_eq!(kinds, [Kind::Track, Kind::Radio]);
        assert_eq!(groups[0].1[0].detail, "Someone");
        assert_eq!(groups[1].1[0].detail, "");
    }

    #[test]
    fn odd_items_are_skipped_or_shown_plainly() {
        let mut no_uri = item("track", "x");
        no_uri.as_object_mut().unwrap().remove("uri");
        let mut null_name = item("album", "y");
        null_name["name"] = Value::Null;
        let mut extra = item("artist", "z");
        extra["something_new"] = json!({"deep": [1, 2]});
        let v = json!([no_uri, null_name, item("podcast", "p"), extra, 5, "text", null]);
        let got = items(&v);
        let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Unknown", "z"]);
        assert!(items(&json!({"not": "a list"})).is_empty());
        assert!(super::player(&json!([])).is_none());
        assert!(players(&json!("x")).is_empty());
        assert!(
            letters(&json!([{"letter": "A", "offset": 0}, {"letter": 3}, {"letter": "BB", "offset": 4}])) == [('A', 0)]
        );
    }

    /// A server that answers one connection with `answer`.
    fn answer_once(answer: &'static str) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(answer.as_bytes());
        });
        addr
    }

    fn reply(status: &str, body: &str) -> &'static str {
        let text = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        Box::leak(text.into_boxed_str())
    }

    #[test]
    fn call_maps_statuses_to_errors() {
        let t = Duration::from_secs(2);
        let call_with = |answer| call(answer_once(answer), "tok", "players/all", json!({}), t);
        assert_eq!(call_with(reply("401 Unauthorized", "{}")), Err(Error::SignedOut));
        assert_eq!(call_with(reply("503 Service Unavailable", "Setup required")), Err(Error::NotSetUp));
        assert_eq!(
            call_with(reply("404 Not Found", r#"{"message_id":"1","error_code":5,"details":"No such player"}"#)),
            Err(Error::Refused("No such player".into()))
        );
        assert_eq!(call_with(reply("200 OK", "[1]")), Ok(json!([1])));
        assert_eq!(call_with(reply("200 OK", "{nope")), Err(Error::Bad));
        assert_eq!(call_with(reply("500 Internal Server Error", "boom")), Err(Error::Bad));
    }
}

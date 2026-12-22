//! A made-up Music Assistant server on 127.0.0.1, answering `GET /info`,
//! `POST /api` with a bearer token, and `/imageproxy/...`, as the real one
//! does for the commands the app sends. The simulator runs the app against
//! it, and the tests do, so that everything from the worker thread down is
//! the code that runs on a unit.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ART: &[u8] = include_bytes!("../tests/data/art.jpg");

pub const KITCHEN: &str = "kitchen";
pub const OFFICE: &str = "office";
pub const LIVING: &str = "living";
pub const DINING: &str = "dining";
pub const BATH: &str = "bath";

/// Artists in the library: `Artist 000` to `Artist 119`, 40 a letter.
pub const ARTISTS: usize = 120;
pub const ALBUMS: usize = 3;
pub const TRACKS_PER_ALBUM: usize = 10;
const PLAYLISTS: [&str; 2] = ["Morning", "Focus"];
const RADIOS: [&str; 3] = ["Jazz FM", "Blue Radio", "News"];
const ALBUM_NAMES: [&str; ALBUMS] = ["Blue Hours", "Green Days", "Red Nights"];

pub fn album_uri(a: usize) -> String {
    format!("fake://album/{a}")
}

pub fn track_uri(a: usize, t: usize) -> String {
    format!("fake://track/{a}/{t}")
}

pub fn track_title(a: usize, t: usize) -> String {
    format!("{} {}", ALBUM_NAMES[a % ALBUMS].split(' ').next().unwrap_or("Track"), t + 1)
}

fn radio_uri(r: usize) -> String {
    format!("fake://radio/{r}")
}

/// One player's state.
#[derive(Clone, Debug)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub playing: bool,
    /// What it plays: (title, artist, album); None when nothing is loaded.
    pub media: Option<(String, String, String)>,
    pub volume: u8,
    pub members: Vec<String>,
    pub synced_to: Option<String>,
    pub hidden: bool,
}

struct State {
    token: String,
    players: Vec<Player>,
    calls: Vec<String>,
    slow: Duration,
}

pub struct Server {
    addr: SocketAddr,
    state: Mutex<State>,
}

fn player(id: &str, name: &str) -> Player {
    Player {
        id: id.into(),
        name: name.into(),
        playing: false,
        media: None,
        volume: 25,
        members: Vec::new(),
        synced_to: None,
        hidden: false,
    }
}

impl Server {
    /// Starts the server on a free port of 127.0.0.1, taking `token`.
    pub fn start(token: &str) -> std::io::Result<Arc<Server>> {
        let l = TcpListener::bind("127.0.0.1:0")?;
        let mut kitchen = player(KITCHEN, "Kitchen");
        kitchen.playing = true;
        kitchen.media = Some((track_title(0, 0), "Artist 000".into(), ALBUM_NAMES[0].into()));
        let mut living = player(LIVING, "Living room");
        living.members = vec![LIVING.into(), DINING.into()];
        let mut dining = player(DINING, "Dining room");
        dining.synced_to = Some(LIVING.into());
        let mut bath = player(BATH, "Bathroom");
        bath.hidden = true;
        let state = State {
            token: token.into(),
            players: vec![kitchen, player(OFFICE, "Office"), living, dining, bath],
            calls: Vec::new(),
            slow: Duration::ZERO,
        };
        let server = Arc::new(Server { addr: l.local_addr()?, state: Mutex::new(state) });
        let s = Arc::clone(&server);
        std::thread::spawn(move || {
            for stream in l.incoming().flatten() {
                let s = Arc::clone(&s);
                std::thread::spawn(move || {
                    let _ = serve(&s, stream);
                });
            }
        });
        Ok(server)
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The players, to look at or change.
    pub fn players(&self) -> MappedPlayers<'_> {
        MappedPlayers(self.state())
    }

    /// The commands received, in order.
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    /// Only this token is taken from now on.
    pub fn set_token(&self, token: &str) {
        self.state().token = token.into();
    }

    /// Every answer waits this long first.
    pub fn set_slow(&self, slow: Duration) {
        self.state().slow = slow;
    }
}

/// The server's players, locked while held.
pub struct MappedPlayers<'a>(MutexGuard<'a, State>);

impl std::ops::Deref for MappedPlayers<'_> {
    type Target = Vec<Player>;
    fn deref(&self) -> &Vec<Player> {
        &self.0.players
    }
}

impl std::ops::DerefMut for MappedPlayers<'_> {
    fn deref_mut(&mut self) -> &mut Vec<Player> {
        &mut self.0.players
    }
}

fn now_s() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn player_json(p: &Player, addr: SocketAddr) -> Value {
    let media = p.media.as_ref().map(|(title, artist, album)| {
        json!({ "uri": "fake://now", "media_type": "track", "title": title, "artist": artist, "album": album,
            "image_url": format!("http://{addr}/imageproxy/now?size=200"), "duration": 200.0 })
    });
    json!({
        "player_id": p.id, "name": p.name, "available": true, "enabled": true, "hide_in_ui": p.hidden,
        "playback_state": if p.playing { "playing" } else if p.media.is_some() { "paused" } else { "idle" },
        "volume_level": p.volume, "group_volume": p.volume, "group_members": p.members, "synced_to": p.synced_to,
        "elapsed_time": 30.0, "elapsed_time_last_updated": now_s(), "current_media": media,
    })
}

fn item(kind: &str, name: &str, uri: String, artist: Option<&str>) -> Value {
    let artists: Vec<Value> =
        artist.map(|a| json!({ "name": a, "item_id": "x", "provider": "library" })).into_iter().collect();
    json!({ "media_type": kind, "name": name, "uri": uri, "item_id": name, "provider": "library", "artists": artists })
}

fn artists() -> Vec<Value> {
    (0..ARTISTS)
        .map(|i| {
            // 40 a letter: A, B, C, as letter_index says.
            let name = format!("Artist {i:03}");
            let mut v = item("artist", &name, format!("fake://artist/{i}"), None);
            v["sort_letter"] = json!(["A", "B", "C"][i / 40]);
            v
        })
        .collect()
}

fn albums() -> Vec<Value> {
    (0..ALBUMS).map(|a| item("album", ALBUM_NAMES[a], album_uri(a), Some("Artist 000"))).collect()
}

fn album_tracks(a: usize) -> Vec<Value> {
    (0..TRACKS_PER_ALBUM).map(|t| item("track", &track_title(a, t), track_uri(a, t), Some("Artist 000"))).collect()
}

fn all_tracks() -> Vec<Value> {
    (0..ALBUMS).flat_map(album_tracks).collect()
}

fn playlists() -> Vec<Value> {
    PLAYLISTS.iter().enumerate().map(|(i, n)| item("playlist", n, format!("fake://playlist/{i}"), None)).collect()
}

fn radios() -> Vec<Value> {
    RADIOS.iter().enumerate().map(|(i, n)| item("radio", n, radio_uri(i), None)).collect()
}

fn page(all: Vec<Value>, args: &Value) -> Value {
    let favorite = args.get("favorite").and_then(Value::as_bool).unwrap_or(false);
    let all: Vec<Value> = if favorite { all.into_iter().take(3).collect() } else { all };
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(500) as usize;
    Value::Array(all.into_iter().skip(offset).take(limit).collect())
}

/// What a URI plays, as (title, artist, album).
fn what(uri: &str) -> Option<(String, String, String)> {
    let parts: Vec<&str> = uri.strip_prefix("fake://")?.split('/').collect();
    let n = |i: usize| parts.get(i).and_then(|p| p.parse::<usize>().ok());
    match *parts.first()? {
        "track" => {
            let (a, t) = (n(1)? % ALBUMS, n(2)? % TRACKS_PER_ALBUM);
            Some((track_title(a, t), "Artist 000".into(), ALBUM_NAMES[a].into()))
        }
        "album" => what(&track_uri(n(1)?, 0)),
        "radio" => Some((RADIOS.get(n(1)?)?.to_string(), String::new(), String::new())),
        _ => what(&track_uri(0, 0)),
    }
}

fn answer(server: &Server, command: &str, args: &Value) -> Result<Value, (u16, String)> {
    let id = args.get("player_id").or_else(|| args.get("queue_id")).and_then(Value::as_str).unwrap_or("").to_string();
    let arg_item = || args.get("item_id").and_then(Value::as_str).unwrap_or("").to_string();
    let mut s = server.state();
    let addr = server.addr;
    let find = |s: &mut State| s.players.iter().position(|p| p.id == id);
    let with_player = |s: &mut State, f: &dyn Fn(&mut Player)| match find(s) {
        Some(i) => {
            f(&mut s.players[i]);
            Ok(Value::Null)
        }
        None => Err((404, format!("No such player: {id}"))),
    };
    let level = args.get("volume_level").and_then(Value::as_u64).unwrap_or(0).min(100) as u8;
    match command {
        "players/all" => Ok(Value::Array(s.players.iter().map(|p| player_json(p, addr)).collect())),
        "players/get" => Ok(find(&mut s).map_or(Value::Null, |i| player_json(&s.players[i], addr))),
        "players/cmd/play_pause" => with_player(&mut s, &|p| p.playing = !p.playing && p.media.is_some()),
        "players/cmd/next" | "players/cmd/previous" => with_player(&mut s, &|_| {}),
        "players/cmd/volume_set" | "players/cmd/group_volume" => with_player(&mut s, &|p| p.volume = level),
        "player_queues/play_media" => {
            let uri = args.get("start_item").or_else(|| args.get("media")).and_then(Value::as_str).unwrap_or("");
            let Some(media) = what(uri) else { return Err((400, format!("Can't play {uri}"))) };
            with_player(&mut s, &|p| {
                p.media = Some(media.clone());
                p.playing = true;
            })
        }
        "music/artists/library_items" => Ok(page(artists(), args)),
        "music/albums/library_items" => Ok(page(albums(), args)),
        "music/tracks/library_items" => Ok(page(all_tracks(), args)),
        "music/playlists/library_items" => Ok(page(playlists(), args)),
        "music/radios/library_items" => Ok(page(radios(), args)),
        "music/artists/letter_index" | "music/albums/letter_index" | "music/tracks/letter_index" => Ok(
            json!([{ "letter": "A", "offset": 0 }, { "letter": "B", "offset": 40 }, { "letter": "C", "offset": 80 }]),
        ),
        "music/albums/album_tracks" => {
            let a = ALBUM_NAMES.iter().position(|n| *n == arg_item()).unwrap_or(0);
            Ok(Value::Array(album_tracks(a)))
        }
        "music/playlists/playlist_tracks" => Ok(page(album_tracks(1), args)),
        "music/artists/artist_albums" => Ok(Value::Array(albums())),
        "music/recently_played_items" => Ok(Value::Array(album_tracks(2).into_iter().take(4).collect())),
        "music/search" => {
            let q = args.get("search_query").and_then(Value::as_str).unwrap_or("").to_lowercase();
            let hit = |v: &Value| v["name"].as_str().is_some_and(|n| n.to_lowercase().contains(&q));
            let only = |all: Vec<Value>| -> Vec<Value> { all.into_iter().filter(hit).collect() };
            Ok(json!({ "artists": [], "albums": [], "tracks": only(all_tracks()), "playlists": only(playlists()),
                "radio": only(radios()), "genres": [] }))
        }
        _ => Err((400, format!("Invalid Command: {command}"))),
    }
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            let length: usize = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string()))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
                .min(1 << 20);
            while buf.len() < end + 4 + length {
                let n = stream.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            return Ok(Some((head, buf[end + 4..].to_vec())));
        }
        if buf.len() > 64 * 1024 {
            return Ok(None);
        }
    }
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}

fn serve(server: &Server, mut stream: TcpStream) -> std::io::Result<()> {
    let Some((head, body)) = read_request(&mut stream)? else { return Ok(()) };
    let slow = server.state().slow;
    std::thread::sleep(slow);
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    if path == "/info" {
        return respond(&mut stream, 200, "application/json", br#"{"server_id":"fake","server_version":"2.8.0"}"#);
    }
    if path.starts_with("/imageproxy/") {
        return respond(&mut stream, 200, "image/jpeg", ART);
    }
    if path != "/api" {
        return respond(&mut stream, 404, "text/plain", b"Not Found");
    }
    let bearer = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("authorization")
            .then(|| v.trim().strip_prefix("Bearer ").unwrap_or("").to_string())
    });
    if bearer.as_deref() != Some(server.state().token.as_str()) {
        return respond(
            &mut stream,
            401,
            "application/json",
            br#"{"error_code":20,"details":"Authentication required"}"#,
        );
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return respond(&mut stream, 400, "text/plain", b"Invalid JSON");
    };
    let command = msg.get("command").and_then(Value::as_str).unwrap_or("").to_string();
    let args = msg.get("args").cloned().unwrap_or(json!({}));
    server.state().calls.push(command.clone());
    match answer(server, &command, &args) {
        Ok(v) => respond(&mut stream, 200, "application/json", v.to_string().as_bytes()),
        Err((status, details)) => {
            let v = json!({ "message_id": msg.get("message_id"), "error_code": 1, "details": details });
            respond(&mut stream, status, "application/json", v.to_string().as_bytes())
        }
    }
}

//! A made-up household of Sonos rooms on 127.0.0.1, one small HTTP server
//! a room, answering the same SOAP the real speakers do. The simulator
//! runs the app against it, and the tests do, so that everything from the
//! worker thread down is the code that runs on a unit.

use crate::xml;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ART: &[u8] = include_bytes!("../tests/data/art.jpg");

#[derive(Clone)]
struct Track {
    title: &'static str,
    artist: &'static str,
    album: &'static str,
    seconds: u64,
}

/// The fake podcast episode's length.
const PODCAST_SECONDS: u64 = 4_292;

const TRACKS: [Track; 3] = [
    Track { title: "Time (You and I)", artist: "Khruangbin", album: "Mordechai", seconds: 247 },
    Track { title: "So We Won't Forget", artist: "Khruangbin", album: "Mordechai", seconds: 229 },
    Track { title: "Pelota", artist: "Khruangbin", album: "Mordechai", seconds: 186 },
];

/// One room's state.
pub struct Room {
    pub name: String,
    pub uuid: String,
    pub playing: bool,
    pub track: usize,
    pub volume: u8,
    /// Progress at `since`.
    position: Duration,
    since: Instant,
    /// Radio instead of the queue.
    pub radio: bool,
    /// A podcast episode instead of the queue.
    pub podcast: bool,
    /// Every action asked of this room, in order.
    pub log: Vec<String>,
    /// Refuse to answer at all (the speaker unplugged).
    pub silent: bool,
}

impl Room {
    fn seconds(&self) -> u64 {
        if self.podcast {
            PODCAST_SECONDS
        } else {
            TRACKS[self.track].seconds
        }
    }

    pub fn position(&self) -> Duration {
        let p = if self.playing { self.position + self.since.elapsed() } else { self.position };
        p.min(Duration::from_secs(self.seconds()))
    }

    fn set_playing(&mut self, playing: bool) {
        self.position = self.position();
        self.since = Instant::now();
        self.playing = playing;
    }

    fn skip(&mut self, by: isize) {
        self.track = (self.track as isize + by).rem_euclid(TRACKS.len() as isize) as usize;
        self.position = Duration::ZERO;
        self.since = Instant::now();
    }
}

pub struct Household {
    pub rooms: Vec<(SocketAddr, Arc<Mutex<Room>>)>,
}

impl Household {
    /// Starts a speaker for each name, each on its own port.
    pub fn start(names: &[&str]) -> std::io::Result<Arc<Household>> {
        let mut listeners = Vec::new();
        let mut rooms = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let l = TcpListener::bind("127.0.0.1:0")?;
            let room = Room {
                name: name.to_string(),
                uuid: format!("RINCON_FAKE{i:02}01400"),
                playing: i == 0,
                track: 0,
                volume: 25 + 5 * i as u8,
                position: Duration::from_secs(30),
                since: Instant::now(),
                radio: false,
                podcast: false,
                log: Vec::new(),
                silent: false,
            };
            rooms.push((l.local_addr()?, Arc::new(Mutex::new(room))));
            listeners.push(l);
        }
        let house = Arc::new(Household { rooms });
        for (i, l) in listeners.into_iter().enumerate() {
            let house = Arc::clone(&house);
            std::thread::spawn(move || {
                for stream in l.incoming().flatten() {
                    let house = Arc::clone(&house);
                    std::thread::spawn(move || {
                        let _ = serve(&house, i, stream);
                    });
                }
            });
        }
        Ok(house)
    }

    pub fn room(&self, i: usize) -> std::sync::MutexGuard<'_, Room> {
        self.rooms[i].1.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn topology(&self) -> String {
        let mut s = String::from("<ZoneGroupState><ZoneGroups>");
        for (addr, room) in &self.rooms {
            let r = room.lock().unwrap_or_else(|e| e.into_inner());
            s.push_str(&format!(
                r#"<ZoneGroup Coordinator="{u}" ID="{u}:1"><ZoneGroupMember UUID="{u}" Location="http://{addr}/xml/device_description.xml" ZoneName="{n}"/></ZoneGroup>"#,
                u = r.uuid,
                n = xml::escape(&r.name)
            ));
        }
        s.push_str("</ZoneGroups></ZoneGroupState>");
        s
    }
}

fn hms(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn serve(house: &Household, i: usize, mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head, body) = loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
            let length: usize = head
                .lines()
                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string()))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            while buf.len() < end + 4 + length {
                let n = stream.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            break (head, String::from_utf8_lossy(&buf[end + 4..]).into_owned());
        }
    };
    if house.room(i).silent {
        std::thread::sleep(Duration::from_secs(5));
        return Ok(());
    }
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    if path.starts_with("/getaa") {
        let h = format!("HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", ART.len());
        stream.write_all(h.as_bytes())?;
        return stream.write_all(ART);
    }
    let action = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase().starts_with("soapaction:").then(|| l.rsplit('#').next().unwrap_or("").to_string())
        })
        .unwrap_or_default()
        .trim_matches(|c| c == '"' || c == ' ')
        .to_string();
    let answer = {
        let mut r = house.room(i);
        r.log.push(action.clone());
        match action.as_str() {
            "GetZoneGroupState" => {
                drop(r);
                Some(format!("<ZoneGroupState>{}</ZoneGroupState>", xml::escape(&house.topology())))
            }
            "GetTransportInfo" => Some(format!(
                "<CurrentTransportState>{}</CurrentTransportState>",
                if r.playing { "PLAYING" } else { "PAUSED_PLAYBACK" }
            )),
            "GetPositionInfo" if r.radio => {
                let didl = "<DIDL-Lite><item><dc:title>x-sonosapi-stream:s1</dc:title><r:streamContent>Nina Simone - Feeling Good</r:streamContent></item></DIDL-Lite>";
                Some(format!(
                    "<TrackURI>x-sonosapi-stream:s1</TrackURI><TrackDuration>0:00:00</TrackDuration><RelTime>0:00:00</RelTime><TrackMetaData>{}</TrackMetaData>",
                    xml::escape(didl)
                ))
            }
            "GetPositionInfo" if r.podcast => {
                let didl = "<DIDL-Lite><item><dc:title>How the Voyager Golden Records Work</dc:title><upnp:class>object.item.audioItem.podcast</upnp:class><dc:creator>iHeartPodcasts</dc:creator><r:podcast>Stuff You Should Know</r:podcast><upnp:albumArtURI>/getaa?s=1&amp;u=podcast</upnp:albumArtURI></item></DIDL-Lite>";
                Some(format!(
                    "<TrackURI>x-sonos-http:podcast%3aepisode.mp3?sid=201</TrackURI><TrackDuration>{}</TrackDuration><RelTime>{}</RelTime><TrackMetaData>{}</TrackMetaData>",
                    hms(Duration::from_secs(PODCAST_SECONDS)),
                    hms(r.position()),
                    xml::escape(didl)
                ))
            }
            "GetPositionInfo" => {
                let t = &TRACKS[r.track];
                let didl = format!(
                    "<DIDL-Lite><item><dc:title>{}</dc:title><dc:creator>{}</dc:creator><upnp:album>{}</upnp:album><upnp:albumArtURI>/getaa?s=1&amp;u=track{}</upnp:albumArtURI></item></DIDL-Lite>",
                    xml::escape(t.title),
                    xml::escape(t.artist),
                    xml::escape(t.album),
                    r.track
                );
                Some(format!(
                    "<TrackURI>x-sonos-spotify:track{}</TrackURI><TrackDuration>{}</TrackDuration><RelTime>{}</RelTime><TrackMetaData>{}</TrackMetaData>",
                    r.track,
                    hms(Duration::from_secs(t.seconds)),
                    hms(r.position()),
                    xml::escape(&didl)
                ))
            }
            "GetMediaInfo" => Some(format!(
                "<CurrentURIMetaData>{}</CurrentURIMetaData>",
                xml::escape("<DIDL-Lite><item><dc:title>WFUV</dc:title></item></DIDL-Lite>")
            )),
            "GetGroupVolume" => Some(format!("<CurrentVolume>{}</CurrentVolume>", r.volume)),
            "SnapshotGroupVolume" => Some(String::new()),
            "SetGroupVolume" => {
                r.volume = xml::text(&body, "DesiredVolume").and_then(|v| v.parse().ok()).unwrap_or(r.volume);
                Some(String::new())
            }
            "Play" => {
                r.set_playing(true);
                Some(String::new())
            }
            "Pause" => {
                r.set_playing(false);
                Some(String::new())
            }
            "Next" | "Previous" if r.radio => None,
            "Seek" => {
                let to = xml::text(&body, "Target").map(|t| crate::sonos::parse_time(&t)).unwrap_or(0);
                r.position = Duration::from_millis(to);
                r.since = Instant::now();
                Some(String::new())
            }
            "Next" => {
                r.skip(1);
                Some(String::new())
            }
            "Previous" => {
                r.skip(-1);
                Some(String::new())
            }
            _ => None,
        }
    };
    let (status, body) = match answer {
        Some(inner) => (
            "200 OK",
            format!("<s:Envelope><s:Body><u:{action}Response>{inner}</u:{action}Response></s:Body></s:Envelope>"),
        ),
        None => (
            "500 Internal Server Error",
            "<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>711</errorCode></UPnPError></detail></s:Fault></s:Body></s:Envelope>".to_string(),
        ),
    };
    let h = format!("HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\n\r\n", body.len());
    stream.write_all(h.as_bytes())?;
    stream.write_all(body.as_bytes())
}

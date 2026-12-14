//! Sonos's local UPnP control on port 1400: the household's rooms
//! (ZoneGroupTopology), what a room is playing (AVTransport), and its
//! volume (GroupRenderingControl). Plain SOAP over HTTP, no account and no
//! cloud: what the Sonos app and home automation use on the same network.
//!
//! A room here is a *group*: one or more speakers playing together, led by
//! its coordinator. Transport and group volume are always sent to the
//! coordinator.

use crate::http::{self, Error};
use crate::xml;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

pub const PORT: u16 = 1400;
/// The limit on each SOAP call.
pub const SOAP_TIMEOUT: Duration = Duration::from_millis(2500);
/// Rooms kept from a topology: more are dropped.
pub const GROUPS_MAX: usize = 64;
/// The longest text kept from a speaker for a name or a title.
pub const TEXT_MAX: usize = 200;

const AV: (&str, &str) = ("/MediaRenderer/AVTransport/Control", "urn:schemas-upnp-org:service:AVTransport:1");
const GROUP_RC: (&str, &str) =
    ("/MediaRenderer/GroupRenderingControl/Control", "urn:schemas-upnp-org:service:GroupRenderingControl:1");
const TOPOLOGY: (&str, &str) = ("/ZoneGroupTopology/Control", "urn:schemas-upnp-org:service:ZoneGroupTopology:1");

/// One speaker (or a home theatre's main unit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// `RINCON_…`: stays the same when the address changes.
    pub uuid: String,
    pub name: String,
    pub addr: SocketAddr,
}

/// Speakers playing together, as the Sonos app calls a room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub coordinator: Member,
    /// Every visible member, the coordinator first.
    pub members: Vec<Member>,
}

impl Group {
    /// "Kitchen", or "Kitchen + 2" for a group of three rooms.
    pub fn name(&self) -> String {
        let mut rooms: Vec<&str> = self.members.iter().map(|m| m.name.as_str()).collect();
        rooms.dedup();
        let others = rooms.iter().filter(|&&n| n != self.coordinator.name).count();
        match others {
            0 => self.coordinator.name.clone(),
            n => format!("{} + {n}", self.coordinator.name),
        }
    }

    pub fn has(&self, uuid: &str) -> bool {
        self.members.iter().any(|m| m.uuid == uuid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A queue, a service's track, AirPlay or Spotify Connect: can skip.
    Music,
    /// A podcast or audiobook episode: seeks back 10 s and ahead 30 s in
    /// place of skipping.
    Podcast,
    Radio,
    Tv,
    LineIn,
}

/// What a room is playing, cut down to what the screen shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The art as an `http://` URL; Sonos's own `/getaa` serves most.
    pub art_url: Option<String>,
    /// The speaker's own copy, tried when `art_url` is another server's
    /// and that one fails (it may want https, or be out of reach).
    pub art_fallback: Option<String>,
    pub source: Source,
    pub is_playing: bool,
    pub progress_ms: u64,
    /// 0 when not known (radio, TV).
    pub duration_ms: u64,
    /// The group's volume, 0 to 100; None when it could not be read.
    pub volume: Option<u8>,
    /// Nothing is loaded: a stopped room with no track.
    pub idle: bool,
}

impl Playback {
    /// What tells one track from the next.
    pub fn key(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}", self.title, self.artist, self.album)
    }

    pub fn can_skip(&self) -> bool {
        self.source == Source::Music
    }

    /// Whether previous and next move within the episode instead.
    pub fn can_seek(&self) -> bool {
        self.source == Source::Podcast && self.duration_ms > 0
    }

    /// Where a seek by `delta_ms` from `at_ms` lands: within the episode,
    /// short of its very end (which would end it).
    pub fn seek_target(&self, at_ms: u64, delta_ms: i64) -> u64 {
        let last = self.duration_ms.saturating_sub(1_000);
        (at_ms as i64 + delta_ms).clamp(0, last as i64) as u64
    }

    /// Progress at `now_ms` for a reply received at `at_ms`: counts up while
    /// playing, never past the duration; stands still when it is unknown.
    pub fn progress_at(&self, at_ms: u64, now_ms: u64) -> u64 {
        if !self.is_playing || self.duration_ms == 0 {
            return self.progress_ms;
        }
        (self.progress_ms + now_ms.saturating_sub(at_ms)).min(self.duration_ms.max(self.progress_ms))
    }

    /// When the track should end, for a reply received at `at_ms`.
    pub fn ends_at(&self, at_ms: u64) -> Option<u64> {
        (self.is_playing && self.duration_ms > self.progress_ms).then(|| at_ms + (self.duration_ms - self.progress_ms))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoapError {
    Http(Error),
    /// The speaker answered with a UPnP fault (701: not possible now, …).
    Upnp(u32),
    /// An HTTP status other than 200 without a UPnP fault.
    Status(u16),
}

impl From<Error> for SoapError {
    fn from(e: Error) -> SoapError {
        SoapError::Http(e)
    }
}

/// One SOAP action; the answer's body, as text.
pub fn soap(addr: SocketAddr, service: (&str, &str), action: &str, args: &[(&str, &str)]) -> Result<String, SoapError> {
    let (path, urn) = service;
    let mut body = String::from(
        r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body>"#,
    );
    body.push_str(&format!(r#"<u:{action} xmlns:u="{urn}">"#));
    for (k, v) in args {
        body.push_str(&format!("<{k}>{}</{k}>", xml::escape(v)));
    }
    body.push_str(&format!("</u:{action}></s:Body></s:Envelope>"));
    let soap_action = format!("\"{urn}#{action}\"");
    let headers = [("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPACTION", soap_action.as_str())];
    let r = http::request(addr, "POST", path, &headers, body.as_bytes(), SOAP_TIMEOUT, http::BODY_MAX)?;
    let text = String::from_utf8_lossy(&r.body).into_owned();
    if r.status == 200 {
        return Ok(text);
    }
    match xml::text(&text, "errorCode").and_then(|c| c.parse().ok()) {
        Some(code) => Err(SoapError::Upnp(code)),
        None => Err(SoapError::Status(r.status)),
    }
}

fn clip(mut s: String) -> String {
    if s.len() > TEXT_MAX {
        let mut end = TEXT_MAX;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// The address in a member's `Location` (`http://192.168.1.20:1400/xml/…`).
fn location_addr(location: &str) -> Option<SocketAddr> {
    let rest = location.strip_prefix("http://")?;
    let hostport = rest.split('/').next()?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (hostport, 80),
    };
    let ip: Ipv4Addr = host.parse().ok()?;
    Some(SocketAddr::V4(SocketAddrV4::new(ip, port)))
}

/// The rooms in a `ZoneGroupState` (decoded once from the SOAP answer):
/// hidden members (a Sub, surrounds, a stereo pair's second) left out,
/// sorted by name.
pub fn parse_groups(state: &str) -> Vec<Group> {
    let mut groups = Vec::new();
    for (tag, inner) in xml::elements(state, "ZoneGroup").into_iter().take(GROUPS_MAX) {
        let Some(coordinator_uuid) = xml::attr(tag, "Coordinator") else { continue };
        let mut members = Vec::new();
        for (mtag, _) in xml::elements(inner, "ZoneGroupMember") {
            if xml::attr(mtag, "Invisible").as_deref() == Some("1") {
                continue;
            }
            let (Some(uuid), Some(name), Some(addr)) = (
                xml::attr(mtag, "UUID"),
                xml::attr(mtag, "ZoneName"),
                xml::attr(mtag, "Location").as_deref().and_then(location_addr),
            ) else {
                continue;
            };
            members.push(Member { uuid, name: clip(name), addr });
        }
        let Some(at) = members.iter().position(|m| m.uuid == coordinator_uuid) else { continue };
        let coordinator = members.remove(at);
        members.insert(0, coordinator.clone());
        groups.push(Group { coordinator, members });
    }
    groups.sort_by_key(|g| g.name().to_lowercase());
    groups
}

/// Every room in the household, asked of any one speaker.
pub fn groups(addr: SocketAddr) -> Result<Vec<Group>, SoapError> {
    let answer = soap(addr, TOPOLOGY, "GetZoneGroupState", &[])?;
    let state = xml::text(&answer, "ZoneGroupState").unwrap_or_default();
    Ok(parse_groups(&state))
}

/// "0:03:45" (or "3:45", "NOT_IMPLEMENTED") to milliseconds; 0 if not a time.
pub fn parse_time(t: &str) -> u64 {
    let mut total: u64 = 0;
    let mut parts = 0;
    for p in t.trim().split(':') {
        let Ok(n) = p.split('.').next().unwrap_or("").parse::<u64>() else { return 0 };
        total = total.saturating_mul(60).saturating_add(n);
        parts += 1;
    }
    if parts < 2 {
        return 0;
    }
    total.saturating_mul(1000)
}

/// What kind of thing a track's URI is.
pub fn source_of(uri: &str) -> Source {
    let starts = |p: &str| uri.starts_with(p);
    if starts("x-sonos-htastream:") {
        Source::Tv
    } else if starts("x-rincon-stream:") {
        Source::LineIn
    } else if starts("x-rincon-mp3radio:")
        || starts("x-sonosapi-stream:")
        || starts("x-sonosapi-radio:")
        || starts("x-sonosapi-hls:")
        || starts("aac:")
        || starts("hls-radio:")
        || starts("x-rincon-radio:")
    {
        Source::Radio
    } else {
        Source::Music
    }
}

/// The art's URL, made whole against the speaker; only plain HTTP is
/// fetched (the unit has no up-to-date TLS roots).
/// A URI as one query value: everything but RFC 3986's unreserved
/// characters percent-encoded (a `%` already there included).
fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Art the speaker fetches itself for a track's URI (`/getaa`, as the
/// Sonos app does): the way round art that is only on `https://`, or that
/// a radio track's metadata leaves out.
fn speaker_art(addr: SocketAddr, track_uri: &str) -> String {
    format!("http://{addr}/getaa?s=1&u={}", percent(track_uri))
}

/// A tagged radio line, as SiriusXM (and some others) send in place of
/// "Artist - Title": `BR P|TYPE=SNG|TITLE Song|ARTIST Artist|ALBUM Album`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tagged {
    /// `SNG` for a song; anything else (a talk segment, an advert) is no song.
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub fn tagged(stream: &str) -> Option<Tagged> {
    if !stream.contains('|') {
        return None;
    }
    let mut t = Tagged::default();
    let mut any = false;
    for part in stream.split('|') {
        let part = part.trim();
        let field = |key: &str| part.strip_prefix(key).map(|v| clip(v.trim().to_string()));
        if let Some(v) = part.strip_prefix("TYPE=") {
            t.kind = v.trim().to_string();
        } else if let Some(v) = field("TITLE ") {
            t.title = v;
        } else if let Some(v) = field("ARTIST ") {
            t.artist = v;
        } else if let Some(v) = field("ALBUM ") {
            t.album = v;
        } else {
            continue;
        }
        any = true;
    }
    any.then_some(t)
}

fn art_url(addr: SocketAddr, uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.starts_with('/') {
        Some(format!("http://{addr}{uri}"))
    } else if uri.starts_with("http://") {
        Some(uri.to_string())
    } else {
        None
    }
}

/// The parts of a room's state the screen needs, from the answers to
/// GetTransportInfo, GetPositionInfo and (for radio) GetMediaInfo.
pub fn parse_playback(
    addr: SocketAddr,
    room: &str,
    transport: &str,
    position: &str,
    media: Option<&str>,
    volume: Option<u8>,
) -> Playback {
    let state = xml::text(transport, "CurrentTransportState").unwrap_or_default();
    let uri = xml::text(position, "TrackURI").unwrap_or_default();
    let didl = xml::text(position, "TrackMetaData").unwrap_or_default();
    let didl = if didl == "NOT_IMPLEMENTED" { String::new() } else { didl };
    let field = |name| xml::text(&didl, name).map(clip).unwrap_or_default();
    let class = field("class");
    let show = field("podcast");
    let source = match source_of(&uri) {
        // Pocket Casts, Amazon Music and others mark an episode so.
        Source::Music if class.contains("podcast") || class.contains("audioBook") || !show.is_empty() => {
            Source::Podcast
        }
        s => s,
    };
    let (mut title, mut artist, mut album) = (field("title"), field("creator"), field("album"));
    if source == Source::Podcast && !show.is_empty() {
        // The show, not its publisher ("iHeartPodcasts").
        artist = show;
    }
    let given_art = xml::text(&didl, "albumArtURI").filter(|u| !u.trim().is_empty());
    let mut art = given_art.as_deref().and_then(|u| art_url(addr, u));
    // Art only on https, or none given for a radio track: the speaker's own.
    let wants_speaker_art = given_art.is_some() || source == Source::Radio;
    let can_ask_speaker = !uri.is_empty() && matches!(source, Source::Music | Source::Podcast | Source::Radio);
    if art.is_none() && wants_speaker_art && can_ask_speaker {
        art = Some(speaker_art(addr, &uri));
    }
    let speakers = format!("http://{addr}/");
    let art_fallback =
        art.as_deref().filter(|a| !a.starts_with(&speakers) && can_ask_speaker).map(|_| speaker_art(addr, &uri));
    match source {
        Source::Radio => {
            let station = media
                .and_then(|m| xml::text(m, "CurrentURIMetaData"))
                .and_then(|d| xml::text(&d, "title"))
                .map(clip)
                .unwrap_or_default();
            let stream = field("streamContent");
            let stream = if stream.starts_with("ZPSTR_") { String::new() } else { stream };
            if let Some(t) = tagged(&stream) {
                // A song: its own title, artist and album. Anything else
                // (talk, an advert): the station.
                if (t.kind.is_empty() || t.kind == "SNG") && !t.title.is_empty() {
                    title = t.title;
                    artist = if t.artist.is_empty() { station } else { t.artist };
                    album = t.album;
                } else {
                    title = station;
                    artist = String::new();
                }
            } else {
                match stream.split_once(" - ") {
                    Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
                        artist = a.trim().to_string();
                        title = t.trim().to_string();
                    }
                    _ if !stream.is_empty() => {
                        title = stream;
                        artist = station;
                    }
                    _ => {
                        title = if station.is_empty() { title } else { station };
                        artist = String::new();
                    }
                }
            }
        }
        Source::Tv => {
            title = "TV".into();
            artist = room.to_string();
        }
        Source::LineIn => {
            title = "Line-In".into();
            artist = room.to_string();
        }
        Source::Music | Source::Podcast => {}
    }
    // A URI that is a stream's address is no title.
    if title.contains("://") || title.starts_with("x-") {
        title.clear();
    }
    let idle = uri.is_empty() && title.is_empty();
    Playback {
        title,
        artist,
        album,
        art_url: art,
        art_fallback,
        source,
        is_playing: matches!(state.as_str(), "PLAYING" | "TRANSITIONING"),
        progress_ms: parse_time(&xml::text(position, "RelTime").unwrap_or_default()),
        duration_ms: if matches!(source, Source::Music | Source::Podcast) {
            parse_time(&xml::text(position, "TrackDuration").unwrap_or_default())
        } else {
            0
        },
        volume,
        idle,
    }
}

const INSTANCE: (&str, &str) = ("InstanceID", "0");

/// What the room led by `addr` is playing.
pub fn playback(addr: SocketAddr, room: &str) -> Result<Playback, SoapError> {
    let transport = soap(addr, AV, "GetTransportInfo", &[INSTANCE])?;
    let position = soap(addr, AV, "GetPositionInfo", &[INSTANCE])?;
    let uri = xml::text(&position, "TrackURI").unwrap_or_default();
    let media = if source_of(&uri) == Source::Radio { soap(addr, AV, "GetMediaInfo", &[INSTANCE]).ok() } else { None };
    // A fixed-volume speaker (a Port or Amp set so) refuses: no volume.
    let volume = soap(addr, GROUP_RC, "GetGroupVolume", &[INSTANCE])
        .ok()
        .and_then(|a| xml::text(&a, "CurrentVolume"))
        .and_then(|v| v.parse::<u8>().ok())
        .map(|v| v.min(100));
    Ok(parse_playback(addr, room, &transport, &position, media.as_deref(), volume))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Play,
    Pause,
    Next,
    Previous,
    /// The group's volume, 0 to 100.
    Volume(u8),
    /// To this point in the track (milliseconds).
    Seek(u64),
}

/// Milliseconds as UPnP writes a time, "1:02:03".
pub fn format_time(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

pub fn command(addr: SocketAddr, c: Command) -> Result<(), SoapError> {
    match c {
        Command::Play => soap(addr, AV, "Play", &[INSTANCE, ("Speed", "1")]),
        Command::Pause => soap(addr, AV, "Pause", &[INSTANCE]),
        Command::Next => soap(addr, AV, "Next", &[INSTANCE]),
        Command::Previous => soap(addr, AV, "Previous", &[INSTANCE]),
        Command::Seek(ms) => soap(addr, AV, "Seek", &[INSTANCE, ("Unit", "REL_TIME"), ("Target", &format_time(ms))]),
        Command::Volume(v) => {
            // The snapshot keeps the members' levels in proportion as the
            // group's moves; Sonos's own app takes one before each change.
            let _ = soap(addr, GROUP_RC, "SnapshotGroupVolume", &[INSTANCE]);
            let v = v.min(100).to_string();
            soap(addr, GROUP_RC, "SetGroupVolume", &[INSTANCE, ("DesiredVolume", &v)])
        }
    }
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const STATE: &str = r#"<ZoneGroupState><ZoneGroups>
<ZoneGroup Coordinator="RINCON_A" ID="RINCON_A:1"><ZoneGroupMember UUID="RINCON_A" Location="http://192.168.1.20:1400/xml/device_description.xml" ZoneName="Living Room"><Satellite UUID="RINCON_S" Location="http://192.168.1.29:1400/xml/device_description.xml" ZoneName="Living Room" Invisible="1"/></ZoneGroupMember><ZoneGroupMember UUID="RINCON_SUB" Location="http://192.168.1.28:1400/x" ZoneName="Living Room" Invisible="1"/></ZoneGroup>
<ZoneGroup Coordinator="RINCON_C" ID="RINCON_C:2"><ZoneGroupMember UUID="RINCON_B" Location="http://192.168.1.21:1400/x" ZoneName="Kitchen"/><ZoneGroupMember UUID="RINCON_C" Location="http://192.168.1.22:1400/x" ZoneName="Dining &amp; Bar"/></ZoneGroup>
<ZoneGroup Coordinator="RINCON_GONE" ID="x"><ZoneGroupMember UUID="RINCON_D" Location="http://192.168.1.23:1400/x" ZoneName="Office"/></ZoneGroup>
</ZoneGroups><VanishedDevices/></ZoneGroupState>"#;

    #[test]
    fn reads_the_rooms() {
        let g = parse_groups(STATE);
        assert_eq!(g.len(), 2, "a group whose coordinator is not a member is left out");
        assert_eq!(g[0].name(), "Dining & Bar + 1");
        assert_eq!(g[0].coordinator.uuid, "RINCON_C");
        assert_eq!(g[0].members[0].uuid, "RINCON_C", "the coordinator first");
        assert_eq!(g[0].coordinator.addr, "192.168.1.22:1400".parse().unwrap());
        assert_eq!(g[1].name(), "Living Room");
        assert_eq!(g[1].members.len(), 1, "the Sub and surrounds are hidden");
        assert!(g[0].has("RINCON_B") && !g[0].has("RINCON_A"));
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("0:03:45"), 225_000);
        assert_eq!(parse_time("1:00:00"), 3_600_000);
        assert_eq!(parse_time("3:45"), 225_000);
        assert_eq!(parse_time("NOT_IMPLEMENTED"), 0);
        assert_eq!(parse_time(""), 0);
        assert_eq!(parse_time("0:00:12.500"), 12_000);
    }

    fn position(uri: &str, didl: &str) -> String {
        format!(
            "<s:Envelope><s:Body><u:GetPositionInfoResponse><Track>3</Track><TrackDuration>0:04:00</TrackDuration><TrackMetaData>{}</TrackMetaData><TrackURI>{}</TrackURI><RelTime>0:01:00</RelTime></u:GetPositionInfoResponse></s:Body></s:Envelope>",
            xml::escape(didl),
            xml::escape(uri)
        )
    }

    const PLAYING: &str = "<CurrentTransportState>PLAYING</CurrentTransportState>";
    const STOPPED: &str = "<CurrentTransportState>STOPPED</CurrentTransportState>";

    fn addr() -> SocketAddr {
        "192.168.1.20:1400".parse().unwrap()
    }

    #[test]
    fn reads_a_track() {
        let didl = r#"<DIDL-Lite xmlns:dc="x" xmlns:upnp="y"><item><dc:title>Time (You &amp; I)</dc:title><dc:creator>Khruangbin</dc:creator><upnp:album>Mordechai</upnp:album><upnp:albumArtURI>/getaa?s=1&amp;u=x-sonos-spotify%3a1</upnp:albumArtURI></item></DIDL-Lite>"#;
        let p = parse_playback(
            addr(),
            "Kitchen",
            PLAYING,
            &position("x-sonos-spotify:spotify%3atrack%3a1", didl),
            None,
            Some(30),
        );
        assert_eq!(p.title, "Time (You & I)");
        assert_eq!(p.artist, "Khruangbin");
        assert_eq!(p.art_url.as_deref(), Some("http://192.168.1.20:1400/getaa?s=1&u=x-sonos-spotify%3a1"));
        assert_eq!((p.progress_ms, p.duration_ms), (60_000, 240_000));
        assert!(p.is_playing && !p.idle && p.can_skip());
        assert_eq!(p.volume, Some(30));
    }

    #[test]
    fn reads_radio() {
        let didl = r#"<DIDL-Lite><item><dc:title>x-sonosapi-stream:s1234</dc:title><r:streamContent>Nina Simone - Feeling Good</r:streamContent></item></DIDL-Lite>"#;
        let media = format!(
            "<CurrentURIMetaData>{}</CurrentURIMetaData>",
            xml::escape("<DIDL-Lite><item><dc:title>WFUV</dc:title></item></DIDL-Lite>")
        );
        let p = parse_playback(
            addr(),
            "Kitchen",
            PLAYING,
            &position("x-sonosapi-stream:s1234?sid=254", didl),
            Some(&media),
            None,
        );
        assert_eq!((p.title.as_str(), p.artist.as_str()), ("Feeling Good", "Nina Simone"));
        assert!(!p.can_skip());
        assert_eq!(p.duration_ms, 0);
        let quiet = r#"<DIDL-Lite><item><r:streamContent>ZPSTR_CONNECTING</r:streamContent></item></DIDL-Lite>"#;
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position("aac://x", quiet), Some(&media), None);
        assert_eq!((p.title.as_str(), p.artist.as_str()), ("WFUV", ""));
    }

    #[test]
    fn reads_tv_and_nothing() {
        let p = parse_playback(
            addr(),
            "Living Room",
            PLAYING,
            &position("x-sonos-htastream:RINCON_A:spdif", ""),
            None,
            None,
        );
        assert_eq!((p.title.as_str(), p.artist.as_str(), p.source), ("TV", "Living Room", Source::Tv));
        let p = parse_playback(addr(), "Office", STOPPED, &position("", "NOT_IMPLEMENTED"), None, Some(10));
        assert!(p.idle && !p.is_playing);
    }

    #[test]
    fn reads_siriusxm() {
        let didl = r#"<DIDL-Lite><item><dc:title>x-sonosapi-hls:Api%3atune%3aliveAudio%3ahits1</dc:title><r:streamContent>BR P|TYPE=SNG|TITLE Espresso|ARTIST Sabrina Carpenter|ALBUM Espresso</r:streamContent><upnp:albumArtURI>https://albumart.siriusxm.com/x.jpg</upnp:albumArtURI></item></DIDL-Lite>"#;
        let media = format!(
            "<CurrentURIMetaData>{}</CurrentURIMetaData>",
            xml::escape("<DIDL-Lite><item><dc:title>SiriusXM Hits 1 (Ch 2)</dc:title></item></DIDL-Lite>")
        );
        let uri = "x-sonosapi-hls:Api%3atune%3aliveAudio%3ahits1?sid=37&flags=8480&sn=1";
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position(uri, didl), Some(&media), None);
        assert_eq!(
            (p.title.as_str(), p.artist.as_str(), p.album.as_str()),
            ("Espresso", "Sabrina Carpenter", "Espresso")
        );
        assert_eq!(p.source, Source::Radio);
        assert_eq!(
            p.art_url.as_deref(),
            Some("http://192.168.1.20:1400/getaa?s=1&u=x-sonosapi-hls%3AApi%253atune%253aliveAudio%253ahits1%3Fsid%3D37%26flags%3D8480%26sn%3D1"),
            "https art is fetched through the speaker"
        );

        // Between songs: the channel.
        let talk = r#"<DIDL-Lite><item><r:streamContent>BR P|TYPE=SPT|TITLE Hits 1 Countdown</r:streamContent></item></DIDL-Lite>"#;
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position(uri, talk), Some(&media), None);
        assert_eq!((p.title.as_str(), p.artist.as_str()), ("SiriusXM Hits 1 (Ch 2)", ""));
    }

    #[test]
    fn siriusxm_art_on_plain_http_has_the_speaker_as_fallback() {
        // As a speaker sent it (2026-12-13).
        let didl = r#"<DIDL-Lite><item id="-1"><res>x-sonosapi-hls:channel-linear%3affd9?sid=37&amp;flags=40&amp;sn=4</res><r:streamContent>TYPE=SNG|TITLE 4x4xU|ARTIST Lainey Wilson|ALBUM Whirlwind</r:streamContent><upnp:albumArtURI>http://albumart.siriusxm.com/albumart/2330/WBCTRY_GDCA-110489159-001_m.jpg</upnp:albumArtURI></item></DIDL-Lite>"#;
        let uri = "x-sonosapi-hls:channel-linear%3affd9?sid=37&flags=40&sn=4";
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position(uri, didl), None, None);
        assert_eq!((p.title.as_str(), p.artist.as_str(), p.album.as_str()), ("4x4xU", "Lainey Wilson", "Whirlwind"));
        assert_eq!(
            p.art_url.as_deref(),
            Some("http://albumart.siriusxm.com/albumart/2330/WBCTRY_GDCA-110489159-001_m.jpg")
        );
        assert!(p.art_fallback.as_deref().is_some_and(|f| f.starts_with("http://192.168.1.20:1400/getaa?s=1&u=")));
    }

    #[test]
    fn the_speakers_own_art_needs_no_fallback() {
        let didl = r#"<DIDL-Lite><item><dc:title>T</dc:title><upnp:albumArtURI>/getaa?s=1&amp;u=x</upnp:albumArtURI></item></DIDL-Lite>"#;
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position("x-sonos-spotify:1", didl), None, None);
        assert_eq!(p.art_fallback, None);
    }

    /// As speakers sent them (2026-12-13): Pocket Casts, with a publisher
    /// as creator, and without one.
    #[test]
    fn reads_podcasts() {
        let sysk = r#"<DIDL-Lite><item id="-1"><res duration="1:11:32">x-sonos-http:podcast%3aepisode%3auuid%3ae387.mp3?sid=201&amp;flags=24616&amp;sn=6</res><r:streamContent></r:streamContent><upnp:albumArtURI>/getaa?s=1&amp;u=x-sonos-http%3apodcast</upnp:albumArtURI><dc:title>Selects: How the Voyager Golden Records Work</dc:title><upnp:class>object.item.audioItem.podcast</upnp:class><dc:creator>iHeartPodcasts</dc:creator><r:podcast>Stuff You Should Know</r:podcast><r:releaseDate>2026-12-12T10:00:00Z</r:releaseDate></item></DIDL-Lite>"#;
        let uri = "x-sonos-http:podcast%3aepisode%3auuid%3ae387.mp3?sid=201&flags=24616&sn=6";
        let pos = position(uri, sysk).replace("0:04:00", "1:11:32");
        let p = parse_playback(addr(), "Kitchen", PLAYING, &pos, None, None);
        assert_eq!(p.source, Source::Podcast);
        assert_eq!(
            (p.title.as_str(), p.artist.as_str()),
            ("Selects: How the Voyager Golden Records Work", "Stuff You Should Know")
        );
        assert_eq!(p.duration_ms, 4_292_000);
        assert!(p.can_seek() && !p.can_skip());
        assert_eq!(p.art_url.as_deref(), Some("http://192.168.1.20:1400/getaa?s=1&u=x-sonos-http%3apodcast"));

        let crime = sysk
            .replace("<dc:creator>iHeartPodcasts</dc:creator>", "")
            .replace("Stuff You Should Know", "Crime Junkie");
        let p = parse_playback(addr(), "Kitchen", PLAYING, &position(uri, &crime), None, None);
        assert_eq!(p.artist, "Crime Junkie");
    }

    #[test]
    fn seeks_stay_inside_the_episode() {
        let p = Playback { source: Source::Podcast, duration_ms: 100_000, ..playback() };
        assert_eq!(p.seek_target(50_000, 30_000), 80_000);
        assert_eq!(p.seek_target(5_000, -10_000), 0);
        assert_eq!(p.seek_target(95_000, 30_000), 99_000);
        assert_eq!(format_time(4_292_000), "1:11:32");
        assert_eq!(format_time(300_999), "0:05:00");
    }

    fn playback() -> Playback {
        Playback {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            art_url: None,
            art_fallback: None,
            source: Source::Music,
            is_playing: true,
            progress_ms: 0,
            duration_ms: 0,
            volume: None,
            idle: false,
        }
    }

    #[test]
    fn tagged_lines() {
        assert_eq!(tagged("Nina Simone - Feeling Good"), None);
        assert_eq!(tagged("a|b"), None);
        let t = tagged("TYPE=SNG|TITLE A|B Side|ARTIST X").unwrap();
        assert_eq!((t.kind.as_str(), t.title.as_str(), t.artist.as_str()), ("SNG", "A", "X"));
    }

    #[test]
    fn art_is_plain_http_only() {
        assert_eq!(art_url(addr(), "https://i.scdn.co/x"), None);
        assert_eq!(art_url(addr(), "http://a/b").as_deref(), Some("http://a/b"));
    }

    #[test]
    fn locations() {
        assert_eq!(location_addr("http://10.0.0.5:1400/xml/x.xml"), Some("10.0.0.5:1400".parse().unwrap()));
        assert_eq!(location_addr("https://10.0.0.5:1443/"), None);
        assert_eq!(location_addr("http://speaker.local:1400/"), None);
    }

    #[test]
    fn long_names_are_clipped_on_a_char() {
        let s = clip("é".repeat(TEXT_MAX));
        assert!(s.len() <= TEXT_MAX && s.chars().all(|c| c == 'é'));
    }
}

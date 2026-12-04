//! Spotify's words as the app's types: the JSON and status codes of the Web
//! API, read without a network. Nothing here panics on what a server sends.

use crate::net::{Outcome, Problem};
use crate::player::{Device, Playback, Track};

use serde_json::Value;

/// A `GET /v1/me/player` 200 body. Err on anything that is not the expected JSON.
pub fn parse_player(body: &[u8]) -> Result<Playback, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("player: {e}"))?;
    if !v.is_object() {
        return Err("player: not an object".into());
    }
    let device = Device {
        supports_volume: v["device"]["supports_volume"].as_bool().unwrap_or(false),
        volume_percent: v["device"]["volume_percent"].as_u64().map(|p| p.min(100) as u8),
    };
    Ok(Playback {
        track: track(&v["item"]),
        device,
        is_playing: v["is_playing"].as_bool().unwrap_or(false),
        progress_ms: v["progress_ms"].as_u64().unwrap_or(0),
    })
}

fn track(item: &Value) -> Option<Track> {
    if !item.is_object() {
        return None;
    }
    let episode = item["type"].as_str() == Some("episode");
    let artists = if episode {
        item["show"]["name"].as_str().unwrap_or("").to_string()
    } else {
        let names: Vec<&str> =
            item["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
        names.join(", ")
    };
    let images = if episode { &item["images"] } else { &item["album"]["images"] };
    Some(Track {
        id: item["id"].as_str().unwrap_or("").to_string(),
        name: item["name"].as_str().unwrap_or("").to_string(),
        artists,
        art_url: art_url(images),
        duration_ms: item["duration_ms"].as_u64().unwrap_or(0),
    })
}

/// The smallest image at least 300 px wide, else the widest there is.
fn art_url(images: &Value) -> Option<String> {
    let all: Vec<(u64, &str)> = images
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| Some((i["width"].as_u64().unwrap_or(0), i["url"].as_str()?)))
        .collect();
    let big_enough = all.iter().filter(|(w, _)| *w >= 300).min_by_key(|(w, _)| *w);
    let pick = big_enough.or_else(|| all.iter().max_by_key(|(w, _)| *w));
    pick.map(|(_, url)| url.to_string())
}

/// The reason in an error body, e.g. "PREMIUM_REQUIRED".
pub fn error_reason(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    v["error"]["reason"].as_str().map(str::to_string)
}

/// `Retry-After` in whole seconds as milliseconds; anything else is 0.
pub fn retry_after_ms(header: Option<&str>) -> u64 {
    match header.map(str::trim) {
        Some(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<u64>().map_or(u64::MAX, |secs| secs.saturating_mul(1000))
        }
        _ => 0,
    }
}

/// The outcome of a command's status; `reason` from `error_reason`.
pub fn command_outcome(status: u16, retry_after_ms: u64, reason: Option<&str>) -> Outcome {
    match status {
        200..=299 | 404 => Outcome::Done,
        403 if reason == Some("PREMIUM_REQUIRED") => Outcome::Failed(Problem::Premium),
        // A restriction (volume on a device that has none, say): the poll shows the truth.
        403 => Outcome::Done,
        429 => Outcome::RateLimited { retry_after_ms },
        _ => Outcome::Failed(Problem::Server),
    }
}

/// The outcome of a poll's status, 200 excluded (the caller parses that).
pub fn poll_outcome(status: u16, retry_after_ms: u64) -> Outcome {
    match status {
        204 | 404 => Outcome::Player(None),
        403 => Outcome::Failed(Problem::Premium),
        429 => Outcome::RateLimited { retry_after_ms },
        _ => Outcome::Failed(Problem::Server),
    }
}

/// A token endpoint 200 body: (access_token, expires_in in seconds, a new refresh_token if sent).
pub fn parse_token(body: &[u8]) -> Result<(String, u64, Option<String>), String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| format!("token: {e}"))?;
    let access = v["access_token"].as_str().filter(|a| !a.is_empty()).ok_or("token: no access_token")?;
    let expires = v["expires_in"].as_u64().ok_or("token: no expires_in")?;
    let refresh = v["refresh_token"].as_str().filter(|r| !r.is_empty()).map(str::to_string);
    Ok((access.to_string(), expires, refresh))
}

/// The outcome of a token request's failure status and body.
pub fn refresh_failure(status: u16, retry_after_ms: u64, body: &[u8]) -> Outcome {
    match status {
        429 => Outcome::RateLimited { retry_after_ms },
        400 => {
            let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            match v["error"].as_str() {
                Some("invalid_grant" | "invalid_client") => Outcome::SignInExpired,
                _ => Outcome::Failed(Problem::Server),
            }
        }
        _ => Outcome::Failed(Problem::Server),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACK: &str = r#"{
        "device": {"volume_percent": 40, "supports_volume": true},
        "progress_ms": 12000, "is_playing": true,
        "item": {"id": "t1", "name": "Time", "type": "track", "duration_ms": 240000,
            "artists": [{"name": "Khruangbin"}, {"name": "Leon Bridges"}],
            "album": {"images": [
                {"url": "https://i/640", "width": 640},
                {"url": "https://i/300", "width": 300},
                {"url": "https://i/64", "width": 64}]}}}"#;

    #[test]
    fn a_playing_track_is_read() {
        let p = parse_player(TRACK.as_bytes()).unwrap();
        let t = p.track.unwrap();
        assert_eq!(t.id, "t1");
        assert_eq!(t.name, "Time");
        assert_eq!(t.artists, "Khruangbin, Leon Bridges");
        assert_eq!(t.art_url.as_deref(), Some("https://i/300"));
        assert_eq!(t.duration_ms, 240_000);
        assert_eq!(p.progress_ms, 12_000);
        assert!(p.is_playing);
        assert!(p.device.supports_volume);
        assert_eq!(p.device.volume_percent, Some(40));
    }

    #[test]
    fn the_largest_image_is_used_when_none_is_300_wide() {
        let body = r#"{"device":{},"item":{"name":"n","album":{"images":[
            {"url":"a","width":200},{"url":"b","width":64}]}}}"#;
        let t = parse_player(body.as_bytes()).unwrap().track.unwrap();
        assert_eq!(t.art_url.as_deref(), Some("a"));
    }

    #[test]
    fn an_episode_shows_its_show_as_artist() {
        let body = r#"{"device":{},"is_playing":true,"item":{"type":"episode","id":"e",
            "name":"Episode 5","duration_ms":1000,"show":{"name":"The Show"},
            "images":[{"url":"https://i/ep","width":300}]}}"#;
        let t = parse_player(body.as_bytes()).unwrap().track.unwrap();
        assert_eq!(t.name, "Episode 5");
        assert_eq!(t.artists, "The Show");
        assert_eq!(t.art_url.as_deref(), Some("https://i/ep"));
    }

    #[test]
    fn gaps_are_filled() {
        let body = r#"{"device":{"volume_percent":null},"progress_ms":null,
            "item":{"name":"n","artists":[],"duration_ms":null,"album":{"images":[]}}}"#;
        let p = parse_player(body.as_bytes()).unwrap();
        let t = p.track.unwrap();
        assert_eq!(t.artists, "");
        assert_eq!(t.art_url, None);
        assert_eq!(t.duration_ms, 0);
        assert_eq!(p.device.volume_percent, None);
        assert!(!p.device.supports_volume);
        assert_eq!(p.progress_ms, 0);
        assert!(!p.is_playing);
        let none = parse_player(br#"{"device":{},"item":null}"#).unwrap();
        assert!(none.track.is_none());
    }

    #[test]
    fn volume_percent_is_clamped_to_100() {
        let p = parse_player(br#"{"device":{"volume_percent":250},"item":null}"#).unwrap();
        assert_eq!(p.device.volume_percent, Some(100));
    }

    #[test]
    fn not_json_and_wrong_shapes_are_errors() {
        for body in [&b""[..], b"[]", b"3", b"{", b"null", b"\"x\""] {
            assert!(parse_player(body).is_err(), "{:?}", String::from_utf8_lossy(body));
        }
        assert!(parse_player(&vec![b'['; 1 << 20]).is_err());
    }

    #[test]
    fn retry_after_is_seconds_or_zero() {
        assert_eq!(retry_after_ms(Some("20")), 20_000);
        for h in [None, Some("Wed, 21 Oct 2015 07:28:00 GMT"), Some("-5"), Some("1.5"), Some("")] {
            assert_eq!(retry_after_ms(h), 0, "{h:?}");
        }
        assert!(retry_after_ms(Some("99999999999999999999")) >= 3_600_000);
    }

    #[test]
    fn the_reason_is_read_from_an_error_body() {
        let body = br#"{"error":{"status":403,"message":"x","reason":"PREMIUM_REQUIRED"}}"#;
        assert_eq!(error_reason(body).as_deref(), Some("PREMIUM_REQUIRED"));
        assert_eq!(error_reason(b"nope"), None);
        assert_eq!(error_reason(b"{}"), None);
    }

    #[test]
    fn commands_map_as_the_table_says() {
        assert_eq!(command_outcome(204, 0, None), Outcome::Done);
        assert_eq!(command_outcome(200, 0, None), Outcome::Done);
        assert_eq!(command_outcome(404, 0, None), Outcome::Done);
        assert_eq!(command_outcome(403, 0, Some("PREMIUM_REQUIRED")), Outcome::Failed(Problem::Premium));
        assert_eq!(command_outcome(403, 0, Some("UNKNOWN")), Outcome::Done);
        assert_eq!(command_outcome(403, 0, None), Outcome::Done);
        assert_eq!(command_outcome(429, 7_000, None), Outcome::RateLimited { retry_after_ms: 7_000 });
        assert_eq!(command_outcome(502, 0, None), Outcome::Failed(Problem::Server));
        assert_eq!(command_outcome(400, 0, None), Outcome::Failed(Problem::Server));
    }

    #[test]
    fn polls_map_as_the_table_says() {
        assert_eq!(poll_outcome(204, 0), Outcome::Player(None));
        assert_eq!(poll_outcome(404, 0), Outcome::Player(None));
        assert_eq!(poll_outcome(403, 0), Outcome::Failed(Problem::Premium));
        assert_eq!(poll_outcome(429, 3_000), Outcome::RateLimited { retry_after_ms: 3_000 });
        assert_eq!(poll_outcome(503, 0), Outcome::Failed(Problem::Server));
        assert_eq!(poll_outcome(400, 0), Outcome::Failed(Problem::Server));
    }

    #[test]
    fn tokens_are_read() {
        let (a, e, r) = parse_token(br#"{"access_token":"A","expires_in":3600,"refresh_token":"R"}"#).unwrap();
        assert_eq!((a.as_str(), e, r.as_deref()), ("A", 3600, Some("R")));
        let (_, _, r) = parse_token(br#"{"access_token":"A","expires_in":3600}"#).unwrap();
        assert_eq!(r, None);
        assert!(parse_token(br#"{"expires_in":3600}"#).is_err());
        assert!(parse_token(br#"{"access_token":"A"}"#).is_err());
        assert!(parse_token(b"x").is_err());
    }

    #[test]
    fn refresh_failures_map() {
        let grant = br#"{"error":"invalid_grant"}"#;
        let client = br#"{"error":"invalid_client"}"#;
        assert_eq!(refresh_failure(400, 0, grant), Outcome::SignInExpired);
        assert_eq!(refresh_failure(400, 0, client), Outcome::SignInExpired);
        assert_eq!(refresh_failure(400, 0, br#"{"error":"other"}"#), Outcome::Failed(Problem::Server));
        assert_eq!(refresh_failure(400, 0, b""), Outcome::Failed(Problem::Server));
        assert_eq!(refresh_failure(500, 0, b""), Outcome::Failed(Problem::Server));
        assert_eq!(refresh_failure(429, 5_000, b""), Outcome::RateLimited { retry_after_ms: 5_000 });
    }
}

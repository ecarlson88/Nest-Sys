//! What the app keeps in its folder, `settings.json`: the room chosen
//! (by its coordinator's or a member's UUID, which outlives an address) and
//! the speakers' addresses, to find them again at once next time.
//!
//! ```json
//! { "room": "RINCON_000E58A0B1C201400", "room_name": "Kitchen", "hosts": ["192.168.1.20"], "remote": false }
//! ```
//!
//! `remote` is remote mode (press, double, triple press, ring for volume),
//! kept so the app comes back as it was left.
//!
//! `hosts` can be written by hand over SSH for a network where nothing else
//! finds the speakers (a guest VLAN, say). Anything missing or unreadable
//! is left out.

use serde_json::{json, Value};
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::Path;

pub const FILE: &str = "settings.json";
/// The most addresses kept.
pub const HOSTS_MAX: usize = 16;
const FILE_MAX: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub room: Option<String>,
    pub room_name: Option<String>,
    pub hosts: Vec<Ipv4Addr>,
    pub remote: bool,
}

pub fn load(dir: &Path) -> Settings {
    let path = dir.join(FILE);
    let too_big = std::fs::metadata(&path).map(|m| m.len() > FILE_MAX).unwrap_or(true);
    if too_big {
        return Settings::default();
    }
    let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
        return Settings::default();
    };
    let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() < 256).map(String::from);
    let hosts = v
        .get("hosts")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|h| h.as_str()?.parse().ok()).take(HOSTS_MAX).collect())
        .unwrap_or_default();
    let remote = v.get("remote").and_then(Value::as_bool).unwrap_or(false);
    Settings { room: text("room"), room_name: text("room_name"), hosts, remote }
}

/// Written whole: to `settings.json.new`, synced, then renamed over the old.
pub fn save(dir: &Path, s: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let (path, new) = (dir.join(FILE), dir.join(format!("{FILE}.new")));
    let hosts: Vec<String> = s.hosts.iter().take(HOSTS_MAX).map(|h| h.to_string()).collect();
    let v = json!({ "room": s.room, "room_name": s.room_name, "hosts": hosts, "remote": s.remote });
    let mut f = std::fs::File::create(&new)?;
    f.write_all(format!("{v:#}\n").as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&new, &path)?;
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            room: Some("RINCON_A".into()),
            room_name: Some("Kitchen".into()),
            hosts: vec![Ipv4Addr::new(192, 168, 1, 20)],
            remote: true,
        };
        save(dir.path(), &s).unwrap();
        assert_eq!(load(dir.path()), s);
        assert!(!dir.path().join("settings.json.new").exists());
    }

    #[test]
    fn missing_or_rubbish_is_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Settings::default());
        std::fs::write(dir.path().join(FILE), "{nope").unwrap();
        assert_eq!(load(dir.path()), Settings::default());
        std::fs::write(dir.path().join(FILE), r#"{"room": 5, "hosts": ["x", "10.0.0.2", 7]}"#).unwrap();
        assert_eq!(load(dir.path()), Settings { hosts: vec![Ipv4Addr::new(10, 0, 0, 2)], ..Settings::default() });
    }

    #[test]
    fn hand_written_hosts_are_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{ "hosts": ["192.168.50.11", "192.168.50.12"] }"#).unwrap();
        assert_eq!(load(dir.path()).hosts.len(), 2);
    }
}

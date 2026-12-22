//! What the app keeps in its folder, `settings.json`: the server's address
//! (`host:port`, found or typed on the setup page) and the chosen player's
//! `player_id`. Anything missing or unreadable is left out.
//!
//! ```json
//! { "server": "192.168.1.5:8095", "player": "kitchen" }
//! ```

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "settings.json";
const FILE_MAX: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub server: Option<String>,
    pub player: Option<String>,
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
    Settings { server: text("server"), player: text("player") }
}

/// Written whole: to `settings.json.new`, synced, then renamed over the old.
pub fn save(dir: &Path, s: &Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let (path, new) = (dir.join(FILE), dir.join(format!("{FILE}.new")));
    let v = json!({ "server": s.server, "player": s.player });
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
    fn settings_round_trip_and_rubbish_is_default() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { server: Some("192.168.1.5:8095".into()), player: Some("kitchen".into()) };
        save(dir.path(), &s).unwrap();
        assert_eq!(load(dir.path()), s);
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(load(dir.path()), Settings::default());
    }
}

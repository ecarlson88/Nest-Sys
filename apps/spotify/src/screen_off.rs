//! How long the screen stays lit untouched: the launcher's own setting,
//! read from its state file (`crates/launcher/src/state.rs`), so that the
//! unit behaves the same in the app as on the list. Read only.

use std::path::{Path, PathBuf};

/// The launcher's default, for a file that is missing or unreadable.
pub const DEFAULT_MS: u64 = 60_000;

/// The launcher's state file seen from an app's folder:
/// `/media/data/launcher/state.json` for `/media/data/apps/spotify`.
pub fn path(app_dir: &Path) -> PathBuf {
    let data = app_dir.parent().and_then(Path::parent).unwrap_or(app_dir);
    data.join("launcher").join("state.json")
}

/// Milliseconds untouched before the screen goes off; None for never.
/// Missing, unreadable or nonsense gives the launcher's default.
pub fn load(path: &Path) -> Option<u64> {
    let value = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    match value.as_ref().and_then(|v| v.get("screen_off")) {
        Some(serde_json::Value::String(s)) if s == "never" => None,
        Some(serde_json::Value::Number(n)) => match n.as_u64() {
            Some(s) if s > 0 => Some(s.saturating_mul(1000)),
            _ => Some(DEFAULT_MS),
        },
        _ => Some(DEFAULT_MS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(text: &str) -> Option<u64> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("state.json");
        std::fs::write(&p, text).unwrap();
        load(&p)
    }

    #[test]
    fn reads_seconds() {
        assert_eq!(with(r#"{"screen_off": 300}"#), Some(300_000));
    }

    #[test]
    fn reads_never() {
        assert_eq!(with(r#"{"screen_off": "never"}"#), None);
    }

    #[test]
    fn missing_file_is_a_minute() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("state.json")), Some(DEFAULT_MS));
    }

    #[test]
    fn garbage_is_a_minute() {
        assert_eq!(with("{not json"), Some(DEFAULT_MS));
        assert_eq!(with(r#"{"screen_off": "soon"}"#), Some(DEFAULT_MS));
    }

    #[test]
    fn zero_or_negative_is_a_minute() {
        assert_eq!(with(r#"{"screen_off": 0}"#), Some(DEFAULT_MS));
        assert_eq!(with(r#"{"screen_off": -5}"#), Some(DEFAULT_MS));
    }

    #[test]
    fn half_written_is_a_minute() {
        assert_eq!(with(r#"{"screen_off": 3"#), Some(DEFAULT_MS));
    }

    #[test]
    fn path_is_the_launchers() {
        assert_eq!(path(Path::new("/media/data/apps/spotify")), Path::new("/media/data/launcher/state.json"));
    }
}

//! The app's own settings, kept in the app's folder on the unit.

use serde_json::Value;
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "settings.json";

/// Which playing screen the app shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Controls {
    /// Previous, play/pause, next and volume, picked with the ring.
    #[default]
    Full,
    /// Click is play/pause and the ring is volume.
    Simple,
}

/// The saved choice; Full when the file is missing, unreadable or says
/// something this version does not know.
pub fn load(dir: &Path) -> Controls {
    let value: Option<Value> = std::fs::read(dir.join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    match value.as_ref().and_then(|v| v["controls"].as_str()) {
        Some("simple") => Controls::Simple,
        _ => Controls::Full,
    }
}

/// Atomically: a temp file in `dir`, flushed, then renamed over `FILE`.
pub fn save(dir: &Path, controls: Controls) -> std::io::Result<()> {
    let name = match controls {
        Controls::Full => "full",
        Controls::Simple => "simple",
    };
    let body = serde_json::json!({ "controls": name }).to_string();
    let tmp = dir.join(format!("{FILE}.tmp"));
    let written = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, dir.join(FILE))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        for controls in [Controls::Simple, Controls::Full] {
            save(dir.path(), controls).unwrap();
            assert_eq!(load(dir.path()), controls);
        }
    }

    #[test]
    fn a_missing_file_means_full() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Controls::Full);
    }

    #[test]
    fn unreadable_or_unknown_content_means_full() {
        let dir = tempfile::tempdir().unwrap();
        for body in ["not json", "{}", r#"{"controls": 3}"#, r#"{"controls": "huge"}"#, ""] {
            std::fs::write(dir.path().join(FILE), body).unwrap();
            assert_eq!(load(dir.path()), Controls::Full, "for {body:?}");
        }
    }

    #[test]
    fn save_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), Controls::Simple).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, [std::ffi::OsString::from(FILE)]);
    }
}

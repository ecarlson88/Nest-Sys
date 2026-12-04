//! The saved sign-in: the user's Client ID and Spotify's refresh token,
//! kept in the app's folder on the unit.

use serde_json::Value;
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "credentials.json";

#[derive(Clone, PartialEq)]
pub struct Credentials {
    pub client_id: String,
    pub refresh_token: String,
}

// Written by hand so that no log or panic text can carry the token.
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("client_id", &self.client_id).field("refresh_token", &"<hidden>").finish()
    }
}

/// None when the file is missing, unreadable, not JSON, or a field is missing or empty.
pub fn load(dir: &Path) -> Option<Credentials> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    let field = |name: &str| v[name].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    Some(Credentials { client_id: field("client_id")?, refresh_token: field("refresh_token")? })
}

/// Atomically: a temp file in `dir` (mode 0600), flushed, then renamed over `FILE`.
pub fn save(dir: &Path, credentials: &Credentials) -> std::io::Result<()> {
    let tmp = dir.join(format!("{FILE}.tmp"));
    let body = serde_json::json!({
        "client_id": credentials.client_id,
        "refresh_token": credentials.refresh_token,
    })
    .to_string();
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // A temp file left by a power cut is replaced, not trusted.
        let _ = std::fs::remove_file(&tmp);
        let mut file = options.open(&tmp)?;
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

    fn creds(token: &str) -> Credentials {
        Credentials { client_id: "client-1".into(), refresh_token: token.into() }
    }

    #[test]
    fn saved_credentials_load_back() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &creds("tok-a")).unwrap();
        assert_eq!(load(dir.path()), Some(creds("tok-a")));
        save(dir.path(), &creds("tok-b")).unwrap();
        assert_eq!(load(dir.path()), Some(creds("tok-b")));
    }

    #[test]
    fn a_missing_garbled_or_incomplete_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), None);
        for body in [
            "{not json",
            r#"{"client_id": "x"}"#,
            r#"{"client_id": "", "refresh_token": "t"}"#,
            r#"{"client_id": "x", "refresh_token": ""}"#,
            r#"{"client_id": "x", "refresh_tok"#,
            r#"{"client_id": 3, "refresh_token": "t"}"#,
        ] {
            std::fs::write(dir.path().join(FILE), body).unwrap();
            assert_eq!(load(dir.path()), None, "{body}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &creds("t")).unwrap();
        let mode = std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_failed_save_keeps_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &creds("old")).unwrap();
        // The temp file's name is taken by a folder, so it cannot be made.
        std::fs::create_dir(dir.path().join(format!("{FILE}.tmp"))).unwrap();
        assert!(save(dir.path(), &creds("new")).is_err());
        assert_eq!(load(dir.path()), Some(creds("old")));
    }

    #[test]
    fn a_save_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &creds("t")).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from(FILE)]);
    }

    #[test]
    fn debug_shows_no_token() {
        let text = format!("{:?}", creds("super-secret-token"));
        assert!(!text.contains("super-secret-token"), "{text}");
        assert!(text.contains("client-1"));
    }
}

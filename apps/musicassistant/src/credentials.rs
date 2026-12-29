//! The saved sign-in: the server's address and a long-lived token made in
//! Music Assistant (Profile, Security, Long-lived access tokens), kept in
//! the app's folder on the unit. Only the setup page writes it.

use serde_json::Value;
use std::io::Write;
use std::path::Path;

pub const FILE: &str = "credentials.json";

#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    /// `host:port`.
    pub server: String,
    pub token: String,
}

// Written by hand so that no log or panic text can carry the token.
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("server", &self.server).field("token", &"<hidden>").finish()
    }
}

/// None when the file is missing, unreadable, not JSON, or a field is missing or empty.
pub fn load(dir: &Path) -> Option<Credentials> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    let field = |name: &str| v[name].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    Some(Credentials { server: field("server")?, token: field("token")? })
}

/// Atomically: a temp file in `dir` (mode 0600), flushed, then renamed over `FILE`.
pub fn save(dir: &Path, credentials: &Credentials) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    let body = serde_json::json!({ "server": credentials.server, "token": credentials.token }).to_string();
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
        Credentials { server: "192.168.1.5:8095".into(), token: token.into() }
    }

    #[cfg(unix)]
    #[test]
    fn credentials_round_trip_with_mode_600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &creds("tok")).unwrap();
        assert_eq!(load(dir.path()), Some(creds("tok")));
        let mode = std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn credentials_missing_or_empty_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), None);
        for body in ["{}", r#"{"server":"a:8095","token":""}"#, r#"{"server":"","token":"t"}"#, "{nope"] {
            std::fs::write(dir.path().join(FILE), body).unwrap();
            assert_eq!(load(dir.path()), None, "{body}");
        }
    }

    #[test]
    fn the_token_is_never_in_debug() {
        let text = format!("{:?}", creds("super-secret-token"));
        assert!(!text.contains("super-secret-token"), "{text}");
        assert!(text.contains("<hidden>"), "{text}");
    }
}

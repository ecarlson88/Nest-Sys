//! The two files kept in the app's folder: `server.json`, the server and
//! this panel's cookie (a credential, mode 600), and `settings.json`, the
//! page used last. Each is written whole: a power cut leaves the old or the
//! new one.

use crate::checkin::parse_address;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

const SERVER: &str = "server.json";
const SETTINGS: &str = "settings.json";

#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    /// `host:port`.
    pub address: String,
    /// `name=value`, once the server has given one.
    pub cookie: Option<String>,
}

/// Without the cookie: it lets a panel in.
impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Server({}, cookie: {})", self.address, self.cookie.is_some())
    }
}

/// Whether a `name=value` can go in a header as it is.
pub fn is_cookie(text: &str) -> bool {
    text.contains('=') && text.len() <= 4096 && text.bytes().all(|b| b.is_ascii_graphic() && b != b';')
}

fn load(dir: &Path, file: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(dir.join(file)).ok()?).ok()
}

fn save(dir: &Path, file: &str, body: &Value) -> std::io::Result<()> {
    let new = dir.join(format!("{file}.new"));
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        // One left by a power cut is replaced, not trusted.
        let _ = std::fs::remove_file(&new);
        let mut out = options.open(&new)?;
        out.write_all(body.to_string().as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&new, dir.join(file))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

pub fn load_server(dir: &Path) -> Option<Server> {
    let v = load(dir, SERVER)?;
    let address = parse_address(v["server"].as_str()?)?;
    Some(Server { address, cookie: v["cookie"].as_str().filter(|c| is_cookie(c)).map(str::to_string) })
}

pub fn save_server(dir: &Path, server: &Server) -> std::io::Result<()> {
    save(dir, SERVER, &json!({"server": server.address, "cookie": server.cookie}))
}

pub fn load_page(dir: &Path) -> Option<String> {
    load(dir, SETTINGS)?["page"].as_str().map(str::to_string)
}

pub fn save_page(dir: &Path, page: &str) -> std::io::Result<()> {
    save(dir, SETTINGS, &json!({"page": page}))
}

//! The check-in a panel makes first (`GET /api/panel/access`): whether it
//! may connect and, if not, the code that approves it in the Programmer.

use crate::http::{self, request};
use crate::saved::{is_cookie, Server};
use serde_json::Value;
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 8080;
pub const TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_MAX: usize = 64 * 1024;
const COOKIE: &str = "openavc_panel_";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// This panel may connect.
    Open,
    Pending {
        code: String,
        space: String,
    },
    Denied,
    /// No room for another panel waiting.
    Full,
    NeedsHttps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No answer, or one that says to come back later.
    Unreachable,
    NotOpenAvc,
}

/// A typed address as `host:port`: `http://` and any path taken off, 8080
/// when no port is given. None for one that cannot be, `https://` included.
pub fn parse_address(text: &str) -> Option<String> {
    let t = text.trim();
    let t = match t.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("http://") => &t[7..],
        _ if t.contains("://") => return None,
        _ => t,
    };
    let t = t.split('/').next().unwrap_or("");
    if t.is_empty() || t.len() > 253 || !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return None;
    }
    match t.split_once(':') {
        Some((host, port)) => {
            (!host.is_empty() && port.parse::<u16>().is_ok_and(|p| p > 0)).then(|| format!("{host}:{port}"))
        }
        None => Some(format!("{t}:{DEFAULT_PORT}")),
    }
}

/// The address to reach `host:port` at, an IPv4 one first.
pub fn resolve(address: &str) -> Option<SocketAddr> {
    let mut all: Vec<SocketAddr> = address.to_socket_addrs().ok()?.collect();
    all.sort_by_key(|a| !a.is_ipv4());
    all.into_iter().next()
}

/// The server's answer, and a new cookie to keep when it gives one.
pub fn check_in(server: &Server) -> Result<(Answer, Option<String>), Failed> {
    let addr = resolve(&server.address).ok_or(Failed::Unreachable)?;
    let mut headers = vec![("Host", server.address.as_str()), ("Accept", "application/json")];
    if let Some(cookie) = &server.cookie {
        headers.push(("Cookie", cookie));
    }
    let r = request(addr, "GET", "/api/panel/access", &headers, b"", TIMEOUT, ANSWER_MAX).map_err(|e| match e {
        http::Error::Net(_) => Failed::Unreachable,
        http::Error::Bad(_) => Failed::NotOpenAvc,
    })?;
    match r.status {
        200 => {}
        300..=399 if r.location.as_deref().is_some_and(|l| l.to_ascii_lowercase().starts_with("https:")) => {
            return Ok((Answer::NeedsHttps, None));
        }
        429 | 500..=599 => return Err(Failed::Unreachable),
        _ => return Err(Failed::NotOpenAvc),
    }
    let body: Value = serde_json::from_slice(&r.body).map_err(|_| Failed::NotOpenAvc)?;
    let text = |key: &str| body[key].as_str().unwrap_or("").chars().take(100).collect::<String>();
    let answer = match (body["access"].as_str(), body["status"].as_str()) {
        (Some("open"), _) | (Some("approved"), Some("approved")) => Answer::Open,
        (Some("approved"), Some("denied")) => Answer::Denied,
        (Some("approved"), Some("unavailable")) => Answer::Full,
        (Some("approved"), Some(_)) => Answer::Pending { code: text("code"), space: text("space") },
        _ => return Err(Failed::NotOpenAvc),
    };
    Ok((answer, r.cookies.into_iter().find(|c| c.starts_with(COOKIE) && is_cookie(c))))
}

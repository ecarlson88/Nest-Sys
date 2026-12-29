//! The setup server: a small plain-HTTP server, on its own thread, for the
//! phone's side of signing in. It runs only while the setup screen is shown.
//! The page asks for the server's address and a long-lived token made in
//! Music Assistant, checks the token against the server, and saves both.
//! It takes one connection at a time, each within a time limit and size
//! limits, and writes nothing but `credentials.json`. The QR code's URL
//! carries a one-time key, so that another device on the network cannot
//! point the unit at a server of its own.

use crate::api;
use crate::credentials::{self, Credentials};
use serde_json::json;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORT: u16 = 8480;
/// The most a request's head (its first line and headers) may be.
const HEAD_MAX: usize = 8 * 1024;
/// The most a request's body may be.
const BODY_MAX: usize = 4 * 1024;
/// How often the thread looks for a connection, and for being told to stop.
const POLL: Duration = Duration::from_millis(20);

const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'";

pub struct Config {
    /// Where to listen: "0.0.0.0:8480" on a unit.
    pub bind: String,
    /// The unit's address, for the QR code's URL.
    pub address: Ipv4Addr,
    /// Where `credentials.json` goes.
    pub dir: PathBuf,
    /// The server's `host:port` found by a sweep or saved, filled into the form.
    pub server: Option<String>,
    /// How long a connection has, in all, to send its request.
    pub read_timeout: Duration,
}

/// Dropping the server stops it: its thread ends after the connection it is
/// on (at most `read_timeout` and a token check), and the port closes with it.
pub struct SetupServer {
    port: u16,
    url: String,
    done: Arc<Mutex<Option<Credentials>>>,
    stop: Arc<AtomicBool>,
}

impl SetupServer {
    /// Err when the port is taken, or the system has no random bytes for the key.
    pub fn start(config: Config) -> std::io::Result<SetupServer> {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes))?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let listener = TcpListener::bind(&config.bind)?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let url = format!("http://{}:{}/?k={key}", config.address, port);
        let done = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let server = Server {
            listener,
            key,
            dir: config.dir,
            server: config.server.unwrap_or_default(),
            read_timeout: config.read_timeout,
            done: done.clone(),
            stop: stop.clone(),
            finished: false,
        };
        std::thread::spawn(move || server.run());
        Ok(SetupServer { port, url, done, stop })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The URL the QR code shows.
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// Set once, when a token was checked and saved.
    pub fn done(&self) -> Option<Credentials> {
        self.done.lock().ok().and_then(|d| d.clone())
    }
}

impl Drop for SetupServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// A typed address as `host:port`: `http://` and a trailing `/` taken off,
/// 8095 when no port is given. None for an empty or impossible address.
pub fn parse_server(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix("http://").unwrap_or(t);
    let t = t.trim_end_matches('/');
    if t.is_empty() || t.len() > 253 || !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return None;
    }
    match t.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok_and(|p| p > 0) => Some(t.to_string()),
        Some(_) => None,
        None => Some(format!("{t}:{}", api::DEFAULT_PORT)),
    }
}

struct Server {
    listener: TcpListener,
    key: String,
    dir: PathBuf,
    /// What the address field shows.
    server: String,
    read_timeout: Duration,
    done: Arc<Mutex<Option<Credentials>>>,
    stop: Arc<AtomicBool>,
    /// A token was saved: nothing more is taken.
    finished: bool,
}

struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    body: String,
}

impl Server {
    fn run(mut self) {
        while !self.stop.load(Ordering::SeqCst) && !self.finished {
            match self.listener.accept() {
                Ok((stream, _)) => self.serve(stream),
                Err(_) => std::thread::sleep(POLL),
            }
        }
    }

    fn serve(&mut self, mut stream: TcpStream) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_write_timeout(Some(self.read_timeout));
        let response = match read_request(&mut stream, self.read_timeout) {
            Ok(request) => self.route(request),
            Err(Refused::Respond(status)) => page(status, "Not accepted", "<p>That request was not accepted.</p>"),
            Err(Refused::Drop) => return,
        };
        let _ = stream.write_all(&render(&response));
        let _ = stream.flush();
    }

    fn key_ok(&self, k: Result<Option<&str>, ()>) -> bool {
        matches!(k, Ok(Some(k)) if same(k, &self.key))
    }

    fn route(&mut self, request: Request) -> Response {
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") if self.key_ok(one(&request.query, "k")) => self.form(None),
            ("GET", "/") => not_valid(),
            ("POST", "/") => self.save(&request.body),
            (_, "/") => page(405, "Not allowed", "<p>That is not allowed here.</p>"),
            _ => page(404, "Not found", "<p>Nothing here.</p>"),
        }
    }

    fn form(&self, error: Option<&str>) -> Response {
        let error = error.map_or(String::new(), |e| format!("<p class=\"error\">{}</p>", esc(e)));
        page(
            200,
            "Set up Music Assistant",
            &format!(
                "<p>In Music Assistant: Profile → Security → Long-lived access tokens → create one named \
                 <b>Nest</b>, then paste it here.</p>{error}\
                 <form method=\"post\" action=\"/\">\
                 <input type=\"hidden\" name=\"k\" value=\"{}\">\
                 <p><label>Music Assistant address<br><input name=\"server\" value=\"{}\" placeholder=\"192.168.1.5:8095\" \
                 autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\"></label></p>\
                 <p><label>Token<br><input name=\"token\" type=\"password\" autocomplete=\"off\" \
                 autocapitalize=\"none\" spellcheck=\"false\"></label></p>\
                 <p><button type=\"submit\">Save</button></p></form>",
                esc(&self.key),
                esc(&self.server),
            ),
        )
    }

    fn save(&mut self, body: &[u8]) -> Response {
        let Some(fields) = parse_pairs(&String::from_utf8_lossy(body)) else {
            return page(400, "Not accepted", "<p>Bad form.</p>");
        };
        if !self.key_ok(one(&fields, "k")) {
            return not_valid();
        }
        let (Ok(server), Ok(token)) = (one(&fields, "server"), one(&fields, "token")) else {
            return page(400, "Not accepted", "<p>Bad form.</p>");
        };
        let (typed, token) = (server.unwrap_or("").to_string(), token.unwrap_or("").trim().to_string());
        self.server = typed.trim().to_string();
        let Some(server) = parse_server(&typed) else {
            return self.form(Some("That isn't an address: it looks like 192.168.1.5:8095."));
        };
        self.server = server.clone();
        if token.is_empty() || token.len() > 4096 {
            return self.form(Some("Paste the token from Music Assistant."));
        }
        let Some(addr) = resolve(&server) else {
            return self.form(Some("Couldn't reach Music Assistant at that address."));
        };
        match api::call(addr, &token, "players/all", json!({}), api::TIMEOUT) {
            Ok(_) => {}
            Err(api::Error::SignedOut) => return self.form(Some("That token wasn't accepted.")),
            Err(api::Error::NotSetUp) => return self.form(Some("Music Assistant isn't set up yet.")),
            Err(_) => return self.form(Some("Couldn't reach Music Assistant at that address.")),
        }
        let credentials = Credentials { server, token };
        match credentials::save(&self.dir, &credentials) {
            Ok(()) => {
                if let Ok(mut done) = self.done.lock() {
                    *done = Some(credentials);
                }
                self.finished = true;
                page(200, "Saved", "<p>Saved. You can close this page: the Nest is signed in.</p>")
            }
            Err(e) => {
                eprintln!("musicassistant: could not save the sign-in: {e}");
                page(
                    500,
                    "Not saved",
                    "<p>The token worked, but it could not be saved on the Nest. Scan the QR code to try again.</p>",
                )
            }
        }
    }
}

/// The address to reach `host:port` at, an IPv4 one first.
fn resolve(server: &str) -> Option<SocketAddr> {
    let mut all: Vec<SocketAddr> = server.to_socket_addrs().ok()?.collect();
    all.sort_by_key(|a| !a.is_ipv4());
    all.into_iter().next()
}

fn not_valid() -> Response {
    page(403, "Not valid", "<p>This setup link is not valid. Scan the QR code on the Nest to start again.</p>")
}

/// Comparing without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Everything but the unreserved characters, as `%XX`.
pub fn pct_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The value of `name`: None when absent, Err when it was sent more than once.
fn one<'a>(pairs: &'a [(String, String)], name: &str) -> Result<Option<&'a str>, ()> {
    let mut found = pairs.iter().filter(|(n, _)| n == name);
    let first = found.next();
    if found.next().is_some() {
        return Err(());
    }
    Ok(first.map(|(_, v)| v.as_str()))
}

fn esc(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn page(status: u16, title: &str, body: &str) -> Response {
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{}</title><style>body{{font:1rem/1.5 system-ui,sans-serif;max-width:32rem;margin:2rem auto;padding:0 1rem}}\
         code{{word-break:break-all}}.error{{color:#b00020}}input{{width:100%;font:inherit;padding:.4rem}}\
         button{{font:inherit;padding:.5rem 1rem}}</style></head><body><h1>{}</h1>{body}</body></html>",
        esc(title),
        esc(title),
    );
    Response { status, body: html }
}

fn render(response: &Response) -> Vec<u8> {
    let reason = match response.status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Referrer-Policy: no-referrer\r\nContent-Security-Policy: {CSP}\r\nCache-Control: no-store\r\n\
         Connection: close\r\n",
        response.status,
        response.body.len(),
    );
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(response.body.as_bytes());
    out
}

enum Refused {
    /// Answer with this status, then close.
    Respond(u16),
    /// Say nothing: it was too slow, or went away.
    Drop,
}

/// Reads one request within `limit` in all, and within the size limits.
fn read_request(stream: &mut TcpStream, limit: Duration) -> Result<Request, Refused> {
    let deadline = Instant::now() + limit;
    let mut buf: Vec<u8> = Vec::new();
    let head_end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buf.len() > HEAD_MAX {
            return Err(Refused::Respond(431));
        }
        read_more(stream, &mut buf, deadline)?;
    };
    if head_end + 4 > HEAD_MAX {
        return Err(Refused::Respond(431));
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) = (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(Refused::Respond(400));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(Refused::Respond(400));
    }
    let mut length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().map_err(|_| Refused::Respond(400))?;
            }
        }
    }
    if length > BODY_MAX {
        return Err(Refused::Respond(413));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        read_more(stream, &mut body, deadline)?;
    }
    body.truncate(length);
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = parse_pairs(query).ok_or(Refused::Respond(400))?;
    Ok(Request { method: method.to_string(), path: path.to_string(), query, body })
}

fn read_more(stream: &mut TcpStream, into: &mut Vec<u8>, deadline: Instant) -> Result<(), Refused> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Refused::Drop);
    }
    stream.set_read_timeout(Some(left)).map_err(|_| Refused::Drop)?;
    let mut chunk = [0u8; 1024];
    match stream.read(&mut chunk) {
        Ok(0) | Err(_) => Err(Refused::Drop),
        Ok(n) => {
            into.extend_from_slice(&chunk[..n]);
            Ok(())
        }
    }
}

/// `a=b&c=d` made of percent-encoded text; None when a `%` is not followed by two hex digits.
fn parse_pairs(text: &str) -> Option<Vec<(String, String)>> {
    text.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (n, v) = p.split_once('=').unwrap_or((p, ""));
            Some((pct_decode(n)?, pct_decode(v)?))
        })
        .collect()
}

fn pct_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

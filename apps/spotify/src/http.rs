//! The setup server: a small plain-HTTP server, on its own thread, for the
//! phone's side of signing in. It runs only while a setup screen is shown.
//! It takes one connection at a time, each within a time limit and size
//! limits, and writes nothing but `credentials.json`.

use crate::client::Client;
use crate::credentials::{self, Credentials};
use crate::net::{Outcome, Problem};
use crate::signin::{self, Refusal, SignIn, REDIRECT_URI};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most a request's head (its first line and headers) may be.
const HEAD_MAX: usize = 8 * 1024;
/// The most a request's body may be.
const BODY_MAX: usize = 2 * 1024;
/// How often the thread looks for a connection, and for being told to stop.
const POLL: Duration = Duration::from_millis(20);

const CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; form-action 'self' https://accounts.spotify.com";

pub struct Config {
    /// Where to listen: "0.0.0.0:8480" on a unit.
    pub bind: String,
    /// The unit's address, for the QR code's URL and the sign-in's `state`.
    pub address: Ipv4Addr,
    pub client: Client,
    /// Where `credentials.json` goes.
    pub dir: PathBuf,
    /// The Client ID already saved, filled into the form.
    pub saved_client_id: Option<String>,
    /// How long a connection has, in all, to send its request.
    pub read_timeout: Duration,
}

/// Dropping the server stops it: its thread ends after the connection it is
/// on (at most `read_timeout`), and the port closes with it.
pub struct SetupServer {
    port: u16,
    url: String,
    done: Arc<Mutex<Option<Credentials>>>,
    stop: Arc<AtomicBool>,
}

impl SetupServer {
    /// Err when the port is taken, or the system has no random bytes to make a sign-in with.
    pub fn start(config: Config) -> std::io::Result<SetupServer> {
        if !signin::system_random_works() {
            return Err(std::io::Error::other("no random bytes from the system"));
        }
        let listener = TcpListener::bind(&config.bind)?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let signin = SignIn::new(config.address, &mut signin::system_random);
        let url = format!("http://{}:{}/setup?k={}", config.address, port, signin.key());
        let done = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let server = Server {
            listener,
            signin,
            client: config.client,
            dir: config.dir,
            saved_client_id: config.saved_client_id,
            read_timeout: config.read_timeout,
            done: done.clone(),
            stop: stop.clone(),
            clock: Instant::now(),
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

    /// Set once, when a sign-in finished and was saved.
    pub fn done(&self) -> Option<Credentials> {
        self.done.lock().ok().and_then(|d| d.clone())
    }
}

impl Drop for SetupServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Server {
    listener: TcpListener,
    signin: SignIn,
    client: Client,
    dir: PathBuf,
    saved_client_id: Option<String>,
    read_timeout: Duration,
    done: Arc<Mutex<Option<Credentials>>>,
    stop: Arc<AtomicBool>,
    clock: Instant,
    /// A sign-in was saved: nothing more is taken.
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
    location: Option<String>,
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

    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn route(&mut self, request: Request) -> Response {
        let k = one(&request.query, "k");
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/setup") => match k {
                Ok(Some(k)) if self.signin.key_ok(k) => {
                    self.form(self.saved_client_id.clone().unwrap_or_default(), None)
                }
                _ => not_valid(403),
            },
            ("POST", "/start") => self.start(&request.body),
            ("GET", "/callback") => self.callback(&request.query),
            (_, "/setup" | "/start" | "/callback") => page(405, "Not allowed", "<p>That is not allowed here.</p>"),
            _ => page(404, "Not found", "<p>Nothing here.</p>"),
        }
    }

    fn form(&self, client_id: String, error: Option<&str>) -> Response {
        let key = esc(self.signin.key());
        let error = error.map_or(String::new(), |e| format!("<p class=\"error\">{}</p>", esc(e)));
        page(
            200,
            "Set up Spotify",
            &format!(
                "<p>First, in the <a href=\"https://developer.spotify.com/dashboard\" rel=\"noreferrer\">Spotify \
                 developer dashboard</a>, make an app and add this as a Redirect URI:</p>\
                 <p><code>{}</code></p>\
                 <p>Then enter its Client ID:</p>{error}\
                 <form method=\"post\" action=\"/start\">\
                 <input type=\"hidden\" name=\"k\" value=\"{key}\">\
                 <p><input name=\"client_id\" value=\"{}\" size=\"36\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\"></p>\
                 <p><button type=\"submit\">Sign in to Spotify</button></p></form>",
                esc(REDIRECT_URI),
                esc(&client_id),
            ),
        )
    }

    fn start(&mut self, body: &[u8]) -> Response {
        let Some(fields) = parse_pairs(&String::from_utf8_lossy(body)) else {
            return page(400, "Not accepted", "<p>Bad form.</p>");
        };
        let (Ok(k), Ok(client_id)) = (one(&fields, "k"), one(&fields, "client_id")) else {
            return page(400, "Not accepted", "<p>Bad form.</p>");
        };
        let (k, client_id) = (k.unwrap_or(""), client_id.unwrap_or(""));
        let accounts = self.client.accounts().to_string();
        let now = self.now_ms();
        match self.signin.start(k, client_id, &accounts, now, &mut signin::system_random) {
            Ok(url) => Response { status: 303, location: Some(url), body: String::new() },
            Err(Refusal::BadClientId) => {
                self.form(client_id.to_string(), Some("That is not a Client ID: it is 32 letters and digits."))
            }
            Err(_) => not_valid(403),
        }
    }

    fn callback(&mut self, query: &[(String, String)]) -> Response {
        let (Ok(code), Ok(error), Ok(state)) = (one(query, "code"), one(query, "error"), one(query, "state")) else {
            return not_valid(400);
        };
        let now = self.now_ms();
        match self.signin.callback(code, error, state.unwrap_or(""), now) {
            Ok(granted) => self.finish(granted),
            Err(Refusal::Declined) => page(
                200,
                "Cancelled",
                "<p>Spotify sign-in was cancelled. Scan the QR code on the Nest to start again.</p>",
            ),
            Err(_) => not_valid(400),
        }
    }

    fn finish(&mut self, granted: signin::Granted) -> Response {
        match self.client.exchange_code(&granted.client_id, &granted.code, &granted.verifier) {
            Ok(token) => {
                let Some(refresh_token) = token.refresh else { return not_accepted() };
                let credentials = Credentials { client_id: granted.client_id, refresh_token };
                match credentials::save(&self.dir, &credentials) {
                    Ok(()) => {
                        if let Ok(mut done) = self.done.lock() {
                            *done = Some(credentials);
                        }
                        self.finished = true;
                        page(200, "Done", "<p>Done. You can close this page: the Nest is signed in.</p>")
                    }
                    Err(e) => {
                        eprintln!("spotify: could not save the sign-in: {e}");
                        page(
                            500,
                            "Not saved",
                            "<p>The sign-in worked, but it could not be saved on the Nest. Scan the QR code to try again.</p>",
                        )
                    }
                }
            }
            Err(Outcome::Failed(Problem::Offline)) => page(
                502,
                "No connection",
                "<p>The Nest could not reach Spotify. Check its Wi-Fi and scan the QR code to try again.</p>",
            ),
            Err(_) => not_accepted(),
        }
    }
}

fn not_accepted() -> Response {
    page(400, "Not accepted", "<p>Spotify did not accept the sign-in. Scan the QR code on the Nest to start again.</p>")
}

fn not_valid(status: u16) -> Response {
    page(
        status,
        "Not valid",
        "<p>This sign-in link is not valid, or has already been used. Scan the QR code on the Nest to start again.</p>",
    )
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
    Response { status, location: None, body: html }
}

fn render(response: &Response) -> Vec<u8> {
    let reason = match response.status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Referrer-Policy: no-referrer\r\nContent-Security-Policy: {CSP}\r\nCache-Control: no-store\r\n\
         Connection: close\r\n",
        response.status,
        response.body.len(),
    );
    if let Some(location) = &response.location {
        head.push_str(&format!("Location: {location}\r\n"));
    }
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

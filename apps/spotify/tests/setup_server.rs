//! The setup server against a local mock standing for Spotify's account host.

mod mock;

use mock::Mock;
use spotify::client::{Client, Endpoints};
use spotify::credentials::{self, Credentials};
use spotify::http::{Config, SetupServer};
use spotify::signin::{address_in, pkce_challenge};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

const ID: &str = "0123456789abcdef0123456789abcdef";
const TOKENS: &str = r#"{"access_token":"ACCESS-SECRET-1","expires_in":3600,"refresh_token":"REFRESH-SECRET-1"}"#;

struct Reply {
    status: u16,
    headers: String,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .lines()
            .find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
    }
}

fn start_with(mock: &Mock, dir: &Path, saved: Option<&str>, timeout: Duration) -> SetupServer {
    let client = Client::new(Endpoints { api: mock.base.clone(), accounts: mock.base.clone(), require_https: false });
    SetupServer::start(Config {
        bind: "127.0.0.1:0".into(),
        address: Ipv4Addr::new(192, 168, 0, 3),
        client,
        dir: dir.to_path_buf(),
        saved_client_id: saved.map(str::to_string),
        read_timeout: timeout,
    })
    .unwrap()
}

fn start(mock: &Mock, dir: &Path) -> SetupServer {
    start_with(mock, dir, None, Duration::from_secs(5))
}

/// Sends `raw` and reads the answer; a refusal that closes the connection early is fine.
fn send(server: &SetupServer, raw: &[u8]) -> Reply {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", server.port())) else {
        return Reply { status: 0, headers: String::new(), body: String::new() };
    };
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = s.write_all(raw);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Reply { status, headers: head.to_string(), body: body.to_string() }
}

fn get(server: &SetupServer, target: &str) -> Reply {
    send(server, format!("GET {target} HTTP/1.1\r\nHost: unit\r\n\r\n").as_bytes())
}

fn post(server: &SetupServer, target: &str, form: &str) -> Reply {
    let raw = format!(
        "POST {target} HTTP/1.1\r\nHost: unit\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
        form.len()
    );
    send(server, raw.as_bytes())
}

fn key_of(server: &SetupServer) -> String {
    server.url().rsplit("k=").next().unwrap().to_string()
}

fn param(url: &str, name: &str) -> String {
    let query = url.split_once('?').unwrap().1;
    query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap().to_string()
}

/// Fills the form and returns Spotify's URL and the state in it.
fn begin(server: &SetupServer) -> (String, String) {
    let r = post(server, "/start", &format!("k={}&client_id={ID}", key_of(server)));
    assert_eq!(r.status, 303, "{}", r.headers);
    let location = r.header("location").unwrap().to_string();
    let state = param(&location, "state");
    (location, state)
}

#[test]
fn the_form_needs_the_key() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    for target in ["/setup", "/setup?k=", "/setup?k=wrong"] {
        let r = get(&server, target);
        assert_eq!(r.status, 403, "{target}");
        assert!(!r.body.contains("<form"), "{target}");
    }
    let r = get(&server, &format!("/setup?k={}", key_of(&server)));
    assert_eq!(r.status, 200);
    assert!(r.body.contains("<form"));
    assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
    let csp = r.header("content-security-policy").unwrap();
    assert!(
        csp.contains("default-src 'none'") && csp.contains("form-action 'self' https://accounts.spotify.com"),
        "{csp}"
    );
    assert!(r.body.contains("https://ecarlson88.github.io/Nest-Sys/spotify/callback/"), "the redirect URI to register");
}

#[test]
fn the_form_shows_the_saved_client_id_escaped() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start_with(&mock, dir.path(), Some("\"><b>x"), Duration::from_secs(5));
    let r = get(&server, &format!("/setup?k={}", key_of(&server)));
    assert!(!r.body.contains("\"><b>"), "{}", r.body);
    assert!(r.body.contains("&quot;&gt;&lt;b&gt;x"));
    let server = start_with(&mock, dir.path(), Some(ID), Duration::from_secs(5));
    assert!(get(&server, &format!("/setup?k={}", key_of(&server))).body.contains(ID));
}

#[test]
fn a_good_form_redirects_to_spotify() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let (location, state) = begin(&server);
    assert!(location.starts_with(&format!("{}/authorize?", mock.base)), "{location}");
    assert_eq!(param(&location, "client_id"), ID);
    assert_eq!(param(&location, "code_challenge_method"), "S256");
    assert_eq!(param(&location, "response_type"), "code");
    assert!(address_in(&state).is_some());
}

#[test]
fn a_bad_form_shows_the_form_again() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let k = key_of(&server);
    assert_eq!(post(&server, "/start", &format!("k=wrong&client_id={ID}")).status, 403);
    for bad in ["", "0123456789abcdef0123456789abcde", "%22%3E%3Cscript%3E"] {
        let r = post(&server, "/start", &format!("k={k}&client_id={bad}"));
        assert_eq!(r.status, 200, "{bad:?}");
        assert!(r.header("location").is_none());
        assert!(r.body.contains("<form"));
        assert!(!r.body.contains("<script>"), "{}", r.body);
    }
}

#[test]
fn a_whole_sign_in_saves_the_credentials() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let (location, state) = begin(&server);
    assert!(server.done().is_none());
    let r = get(&server, &format!("/callback?code=CODE&state={state}"));
    assert_eq!(r.status, 200);
    assert!(r.body.contains("Done"));
    let token_requests: Vec<_> = mock.requests().into_iter().filter(|r| r.path == "/api/token").collect();
    assert_eq!(token_requests.len(), 1);
    let body = String::from_utf8(token_requests[0].body.clone()).unwrap();
    let verifier = param(&format!("?{body}"), "code_verifier");
    assert_eq!(pkce_challenge(&verifier), param(&location, "code_challenge"));
    let saved = credentials::load(dir.path()).unwrap();
    assert_eq!((saved.client_id.as_str(), saved.refresh_token.as_str()), (ID, "REFRESH-SECRET-1"));
    assert_eq!(server.done(), Some(Credentials { client_id: ID.into(), refresh_token: "REFRESH-SECRET-1".into() }));
    for page in [&r.body] {
        for secret in ["REFRESH-SECRET-1", "ACCESS-SECRET-1", verifier.as_str(), "CODE"] {
            assert!(!page.contains(secret), "{secret} in a page");
        }
    }
}

#[test]
fn a_wrong_reused_or_early_callback_is_refused() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let token_requests = || mock.requests().iter().filter(|r| r.path == "/api/token").count();
    assert_eq!(get(&server, "/callback?code=CODE&state=abc").status, 400, "before any form");
    let (_, state) = begin(&server);
    let flipped = if state.ends_with('A') { 'B' } else { 'A' };
    let other = format!("{}{flipped}", &state[..state.len() - 1]);
    assert_ne!(other, state);
    assert_eq!(get(&server, &format!("/callback?code=CODE&state={other}")).status, 400);
    assert_eq!(token_requests(), 0);
    assert_eq!(get(&server, &format!("/callback?code=CODE&state={state}")).status, 200);
    assert_eq!(token_requests(), 1);
    // The page reloaded, or a second tab: refused, not traded again.
    let again = get(&server, &format!("/callback?code=CODE&state={state}"));
    assert!(again.status == 400 || again.status == 0, "the server is closed after success: {}", again.status);
    assert_eq!(token_requests(), 1);
}

#[test]
fn a_declined_sign_in_says_so_and_keeps_what_was_saved() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let old = Credentials { client_id: ID.into(), refresh_token: "OLD".into() };
    credentials::save(dir.path(), &old).unwrap();
    let server = start(&mock, dir.path());
    let (_, state) = begin(&server);
    let r = get(&server, &format!("/callback?error=access_denied&state={state}"));
    assert!(r.body.contains("cancelled"), "{}", r.body);
    assert!(mock.requests().is_empty());
    assert_eq!(credentials::load(dir.path()), Some(old));
    assert!(server.done().is_none());
}

#[test]
fn a_refused_code_is_told_to_the_phone() {
    let mock = Mock::always(400, r#"{"error":"invalid_grant"}"#);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let (_, state) = begin(&server);
    let r = get(&server, &format!("/callback?code=CODE&state={state}"));
    assert!(r.body.contains("did not accept"), "{}", r.body);
    assert!(credentials::load(dir.path()).is_none());
    assert!(server.done().is_none());
    let again = get(&server, &format!("/callback?code=CODE&state={state}"));
    assert_ne!(again.status, 200, "the attempt is spent");
    assert_eq!(mock.requests().len(), 1);
}

#[test]
fn a_failed_save_is_told_to_the_phone() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(format!("{}.tmp", credentials::FILE))).unwrap();
    let server = start(&mock, dir.path());
    let (_, state) = begin(&server);
    let r = get(&server, &format!("/callback?code=CODE&state={state}"));
    assert!(r.body.contains("could not be saved"), "{}", r.body);
    assert!(server.done().is_none());
    assert!(!r.body.contains("REFRESH-SECRET-1"));
}

#[test]
fn too_much_is_refused_and_the_server_goes_on() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let head = format!("GET /setup HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(1 << 20));
    let r = send(&server, head.as_bytes());
    assert!(r.status == 431 || r.status == 0, "{}", r.status);
    let big = "POST /start HTTP/1.1\r\nContent-Length: 1048576\r\n\r\n";
    let r = send(&server, big.as_bytes());
    assert!(r.status == 413 || r.status == 0, "{}", r.status);
    assert_eq!(get(&server, &format!("/setup?k={}", key_of(&server))).status, 200);
}

#[test]
fn a_stalled_connection_does_not_block_for_long() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start_with(&mock, dir.path(), None, Duration::from_millis(300));
    let _stalled = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    let start = Instant::now();
    assert_eq!(get(&server, &format!("/setup?k={}", key_of(&server))).status, 200);
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
}

#[test]
fn a_connection_that_drips_is_cut_off_at_the_limit() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start_with(&mock, dir.path(), None, Duration::from_millis(300));
    let mut slow = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    let start = Instant::now();
    // One byte every 100 ms would take far longer than the limit to finish a request.
    for b in b"GET /setup HTTP/1.1\r\n" {
        if slow.write_all(&[*b]).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        if start.elapsed() > Duration::from_secs(2) {
            break;
        }
    }
    assert_eq!(get(&server, &format!("/setup?k={}", key_of(&server))).status, 200);
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn unknown_paths_and_methods() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    assert_eq!(get(&server, "/").status, 404);
    assert_eq!(get(&server, "/x").status, 404);
    let r = send(&server, b"DELETE /setup HTTP/1.1\r\n\r\n");
    assert!(r.status == 404 || r.status == 405);
    assert_eq!(send(&server, b"garbage\r\n\r\n").status, 400);
}

#[test]
fn a_taken_port_is_an_error() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(Endpoints { api: mock.base.clone(), accounts: mock.base.clone(), require_https: false });
    let result = SetupServer::start(Config {
        bind: taken.local_addr().unwrap().to_string(),
        address: Ipv4Addr::new(192, 168, 0, 3),
        client,
        dir: dir.path().to_path_buf(),
        saved_client_id: None,
        read_timeout: Duration::from_secs(1),
    });
    assert!(result.is_err());
}

#[test]
fn dropping_the_server_frees_the_port() {
    let mock = Mock::always(200, TOKENS);
    let dir = tempfile::tempdir().unwrap();
    let server = start(&mock, dir.path());
    let port = server.port();
    drop(server);
    let end = Instant::now() + Duration::from_millis(500);
    while std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < end, "the port is still taken");
        std::thread::sleep(Duration::from_millis(10));
    }
}

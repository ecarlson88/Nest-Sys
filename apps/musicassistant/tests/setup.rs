//! The setup page against the made-up server: a good token is checked and
//! saved, anything else is refused and nothing is written.

use musicassistant::credentials;
use musicassistant::fake::Server;
use musicassistant::setup::{self, Config, SetupServer};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

fn start(dir: &std::path::Path, found: Option<String>) -> SetupServer {
    SetupServer::start(Config {
        bind: "127.0.0.1:0".into(),
        address: Ipv4Addr::LOCALHOST,
        dir: dir.to_path_buf(),
        server: found,
        read_timeout: Duration::from_secs(2),
    })
    .unwrap()
}

fn send(port: u16, raw: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    s.write_all(raw).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

/// The page's path with its key, from the QR code's URL.
fn path(setup: &SetupServer) -> String {
    let url = setup.url();
    format!("/{}", url.splitn(4, '/').nth(3).unwrap())
}

fn key(setup: &SetupServer) -> String {
    setup.url().split("k=").nth(1).unwrap().to_string()
}

fn post(setup: &SetupServer, server: &str, token: &str) -> String {
    let body = format!("k={}&server={}&token={}", key(setup), setup::pct_encode(server), setup::pct_encode(token));
    let raw = format!(
        "POST / HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    send(setup.port(), raw.as_bytes())
}

#[test]
fn the_form_has_the_found_address() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), Some("192.168.1.5:8095".into()));
    let page = send(setup.port(), format!("GET {} HTTP/1.1\r\nHost: x\r\n\r\n", path(&setup)).as_bytes());
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("192.168.1.5:8095"), "{page}");
    assert!(page.contains("Profile → Security → Long-lived access tokens"), "{page}");
}

#[test]
fn a_page_without_the_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let page = send(setup.port(), b"GET /?k=wrong HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(page.starts_with("HTTP/1.1 403"), "{page}");
}

#[test]
fn a_good_token_is_saved() {
    let server = Server::start("good").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let page = post(&setup, &server.addr().to_string(), "good");
    assert!(page.contains("Saved"), "{page}");
    let saved = credentials::load(dir.path()).unwrap();
    assert_eq!(saved.server, server.addr().to_string());
    assert_eq!(saved.token, "good");
    assert_eq!(setup.done(), Some(saved));
}

#[test]
fn a_bad_token_is_refused_and_not_saved() {
    let server = Server::start("good").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let page = post(&setup, &server.addr().to_string(), "nope");
    assert!(page.contains("wasn&#39;t accepted") || page.contains("wasn't accepted"), "{page}");
    assert!(!page.contains("nope"), "the token is not sent back: {page}");
    assert!(credentials::load(dir.path()).is_none());
    assert!(setup.done().is_none());
}

#[test]
fn an_unreachable_address_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let page = post(&setup, "127.0.0.1:1", "good");
    assert!(page.contains("Couldn"), "{page}");
    assert!(credentials::load(dir.path()).is_none());
}

#[test]
fn an_address_without_a_port_uses_8095() {
    assert_eq!(setup::parse_server("192.168.1.5"), Some("192.168.1.5:8095".into()));
    assert_eq!(setup::parse_server(" 192.168.1.5:9000 "), Some("192.168.1.5:9000".into()));
    assert_eq!(setup::parse_server("http://192.168.1.5:8095/"), Some("192.168.1.5:8095".into()));
    assert_eq!(setup::parse_server("ma.local"), Some("ma.local:8095".into()));
    assert_eq!(setup::parse_server(""), None);
    assert_eq!(setup::parse_server("a b"), None);
    assert_eq!(setup::parse_server("host:notaport"), None);
}

#[test]
fn rubbish_requests_do_not_stop_it() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let _ = send(setup.port(), &[0xffu8; 4096]);
    let page = send(setup.port(), format!("GET {} HTTP/1.1\r\nHost: x\r\n\r\n", path(&setup)).as_bytes());
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
}

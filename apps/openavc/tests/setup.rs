//! The phone's page: a server that answers as OpenAVC is saved, and
//! nothing else is.

use openavc::fake::Fake;
use openavc::saved::{load_server, save_server, Server};
use openavc::setup::{self, Config, SetupServer};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

fn start(dir: &Path, server: Option<&str>) -> SetupServer {
    let (bind, dir) = ("127.0.0.1:0".to_string(), dir.to_path_buf());
    let read_timeout = Duration::from_secs(2);
    let server = server.map(str::to_string);
    SetupServer::start(Config { bind, address: Ipv4Addr::LOCALHOST, dir, server, read_timeout }).unwrap()
}

fn send(port: u16, raw: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    s.write_all(raw).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn get(setup: &SetupServer) -> String {
    let url = setup.url();
    let path = url.splitn(4, '/').nth(3).unwrap();
    send(setup.port(), format!("GET /{path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
}

fn key(setup: &SetupServer) -> String {
    setup.url().split("k=").nth(1).unwrap().to_string()
}

fn post(setup: &SetupServer, key: &str, server: &str) -> String {
    let body = format!("k={key}&server={}", setup::pct_encode(server));
    let head = "POST / HTTP/1.1\r\nHost: x\r\nContent-Type: application/x-www-form-urlencoded\r\n";
    send(setup.port(), format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
}

/// Something at an address that gives every request this answer.
fn other(answer: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(answer.as_bytes());
        }
    });
    address
}

#[test]
fn a_server_is_checked_and_saved_with_its_cookie() {
    let (fake, dir) = (Fake::start(true).unwrap(), tempfile::tempdir().unwrap());
    let setup = start(dir.path(), None);
    let page = post(&setup, &key(&setup), &format!("http://{}/", fake.address()));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("Saved") && page.contains(&fake.code()), "{page}");
    let saved = load_server(dir.path()).unwrap();
    assert_eq!(saved.address, fake.address());
    assert!(saved.cookie.is_some());
    assert_eq!(setup.done(), Some(saved));
}

#[test]
fn the_same_server_again_keeps_its_approval() {
    let (fake, dir) = (Fake::start(true).unwrap(), tempfile::tempdir().unwrap());
    let setup = start(dir.path(), None);
    post(&setup, &key(&setup), &fake.address());
    fake.approve();
    save_server(dir.path(), &Server { address: fake.address(), cookie: Some(fake.cookie()) }).unwrap();
    let setup = start(dir.path(), Some(&fake.address()));
    post(&setup, &key(&setup), &fake.address());
    assert_eq!(setup.done().unwrap().cookie, Some(fake.cookie()));
    // Another server never sees it.
    let elsewhere = Fake::start(true).unwrap();
    let setup = start(dir.path(), None);
    post(&setup, &key(&setup), &elsewhere.address());
    assert_ne!(setup.done().unwrap().cookie, Some(fake.cookie()));
}

#[test]
fn the_form_has_the_address_and_no_markup_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), Some("192.168.1.5:8080"));
    let page = get(&setup);
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("value=\"192.168.1.5:8080\""), "{page}");
    let page = post(&setup, &key(&setup), "\"><script>");
    assert!(page.contains("&quot;&gt;&lt;script&gt;") && !page.contains("<script>"), "{page}");
}

#[test]
fn without_the_key_nothing_is_shown_or_saved() {
    let (fake, dir) = (Fake::start(false).unwrap(), tempfile::tempdir().unwrap());
    let setup = start(dir.path(), None);
    assert!(send(setup.port(), b"GET /?k=wrong HTTP/1.1\r\nHost: x\r\n\r\n").starts_with("HTTP/1.1 403"));
    assert!(send(setup.port(), b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").starts_with("HTTP/1.1 403"));
    assert!(post(&setup, "wrong", &fake.address()).starts_with("HTTP/1.1 403"));
    assert_eq!((load_server(dir.path()), setup.done()), (None, None));
}

#[test]
fn says_what_is_wrong_with_an_address() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let https = "HTTP/1.1 307 Moved\r\nLocation: https://x:8443/\r\nContent-Length: 0\r\n\r\n";
    for (address, said) in [
        ("a b".to_string(), "That isn't an address: it looks like 192.168.1.5:8080."),
        ("127.0.0.1:1".to_string(), "Couldn't reach OpenAVC at that address."),
        (other("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"), "That answered, but it isn't OpenAVC."),
        (other(https), "This server needs HTTPS, which this app does not have."),
    ] {
        let page = post(&setup, &key(&setup), &address).replace("&#39;", "'");
        assert!(page.contains(said), "{address}: {page}");
    }
    assert_eq!((load_server(dir.path()), setup.done()), (None, None));
}

#[test]
fn rubbish_requests_do_not_stop_it() {
    let dir = tempfile::tempdir().unwrap();
    let setup = start(dir.path(), None);
    let _ = send(setup.port(), &[0xffu8; 4096]);
    let _ = send(setup.port(), b"POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n");
    assert!(get(&setup).starts_with("HTTP/1.1 200"));
}

#[test]
fn closing_setup_while_an_address_is_checked_saves_nothing() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let slow = l.local_addr().unwrap().to_string();
    let (asked, was_asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0u8; 1024]);
        asked.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let body = r#"{"access": "open"}"#;
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    });
    let dir = tempfile::tempdir().unwrap();
    let old = Server { address: "av:8080".into(), cookie: Some("openavc_panel_a=b".into()) };
    save_server(dir.path(), &old).unwrap();
    let setup = start(dir.path(), None);
    let (port, key) = (setup.port(), key(&setup));
    let phone = std::thread::spawn(move || {
        let body = format!("k={key}&server={slow}");
        send(port, format!("POST / HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
    });
    was_asked.recv().unwrap();
    assert_eq!(setup.close(), None);
    assert!(phone.join().unwrap().contains("Setup was closed on the Nest"));
    assert_eq!(load_server(dir.path()), Some(old));
}

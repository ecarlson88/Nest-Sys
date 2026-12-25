//! The check-in, and the two files kept on the unit.

use openavc::checkin::{check_in, parse_address, Answer, Failed};
use openavc::saved::{load_page, load_server, save_page, save_server, Server};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};

/// A server that gives one answer, and what it was asked.
fn answers(raw: String) -> (Server, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let n = s.read(&mut buf).unwrap();
        let _ = s.write_all(raw.as_bytes());
        let _ = tx.send(String::from_utf8_lossy(&buf[..n]).into_owned());
    });
    (Server { address, cookie: None }, rx)
}

fn json_answer(status: &str, extra: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {length}\r\n\r\n{body}")
}

fn ask(raw: String) -> Result<(Answer, Option<String>), Failed> {
    check_in(&answers(raw).0)
}

#[test]
fn reads_each_answer() {
    let steps: Value = serde_json::from_str(include_str!("data/check_in.json")).unwrap();
    let body = |i: usize| json_answer("200 OK", "", &steps[i]["body"].to_string());
    let pending = Answer::Pending { code: "562-103".into(), space: "Nest test room".into() };
    assert_eq!(ask(body(0)), Ok((pending, None)));
    assert_eq!(ask(body(2)), Ok((Answer::Open, None)));
    assert_eq!(ask(body(4)), Ok((Answer::Denied, None)));
    assert_eq!(ask(json_answer("200 OK", "", r#"{"access": "open"}"#)), Ok((Answer::Open, None)));
    let full = r#"{"access": "approved", "status": "unavailable"}"#;
    assert_eq!(ask(json_answer("200 OK", "", full)), Ok((Answer::Full, None)));
    let moved = json_answer("307 Temporary Redirect", "Location: https://av.local:8443/api/panel/access\r\n", "");
    assert_eq!(ask(moved), Ok((Answer::NeedsHttps, None)));
}

#[test]
fn keeps_only_the_panel_cookie() {
    let extra = "Set-Cookie: other=1\r\nset-cookie: openavc_panel_ab12=id.secret; Path=/; HttpOnly\r\n";
    let (mut server, asked) = answers(json_answer("200 OK", extra, r#"{"access": "open"}"#));
    let (_, cookie) = check_in(&server).unwrap();
    assert_eq!(cookie.as_deref(), Some("openavc_panel_ab12=id.secret"));
    assert!(!asked.recv().unwrap().contains("Cookie"));
    let (next, asked) = answers(json_answer("200 OK", "", r#"{"access": "open"}"#));
    server = Server { cookie, ..next };
    check_in(&server).unwrap();
    let asked = asked.recv().unwrap();
    assert!(asked.starts_with("GET /api/panel/access HTTP/1.1\r\n"));
    assert!(asked.contains("\r\nCookie: openavc_panel_ab12=id.secret\r\n"));
    assert!(asked.contains(&format!("\r\nHost: {}\r\n", server.address)));
}

#[test]
fn says_when_it_is_not_openavc() {
    let html = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n<html>".to_string();
    let huge = json_answer("200 OK", "", &format!("{{\"access\": \"open\", \"x\": \"{}\"}}", "x".repeat(65 * 1024)));
    let elsewhere = json_answer("302 Found", "Location: http://x/login\r\n", "");
    let odd_chunk =
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\nffffffffffffffff\r\n\r\n".to_string();
    let odd_length = "HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551615\r\n\r\nx".to_string();
    for raw in [
        html,
        json_answer("200 OK", "", "[]"),
        json_answer("404 Not Found", "", "{}"),
        huge,
        elsewhere,
        odd_chunk,
        odd_length,
        "SSH-2.0-dropbear\r\n".to_string(),
    ] {
        let shown = raw.chars().take(60).collect::<String>();
        assert_eq!(ask(raw), Err(Failed::NotOpenAvc), "{shown}");
    }
}

#[test]
fn a_server_gone_or_starting_is_unreachable() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    assert_eq!(check_in(&Server { address: closed, cookie: None }), Err(Failed::Unreachable));
    assert_eq!(ask(json_answer("503 Service Unavailable", "", "{}")), Err(Failed::Unreachable));
    assert_eq!(ask(json_answer("429 Too Many Requests", "", "{}")), Err(Failed::Unreachable));
}

#[test]
fn parses_addresses() {
    let p = |t: &str| parse_address(t);
    assert_eq!(p("192.168.1.5").as_deref(), Some("192.168.1.5:8080"));
    assert_eq!(p(" http://av.local:9000/panel ").as_deref(), Some("av.local:9000"));
    assert_eq!(p("HTTP://av-room/").as_deref(), Some("av-room:8080"));
    for bad in ["", "a b", "x:0", "x:99999", "https://x", ":80", "a:b:c", "x\r\ny", "http://", &"x".repeat(300)] {
        assert_eq!(p(bad), None, "{bad:?}");
    }
}

#[test]
fn saves_the_server_for_no_one_else() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_server(dir.path()), None);
    let mut s = Server { address: "av:8080".into(), cookie: None };
    save_server(dir.path(), &s).unwrap();
    assert_eq!(load_server(dir.path()).as_ref(), Some(&s));
    s.cookie = Some("openavc_panel_a=b.c".into());
    save_server(dir.path(), &s).unwrap();
    assert_eq!(load_server(dir.path()), Some(s));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("server.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    for bad in ["", "{\"server\": \"av:80", "[]", "{\"server\": 5}", "{\"server\": \"not an address\"}"] {
        std::fs::write(dir.path().join("server.json"), bad).unwrap();
        assert_eq!(load_server(dir.path()), None, "{bad}");
    }
    let odd = "{\"server\": \"av:8080\", \"cookie\": \"a=b\\r\\nHost: x\"}";
    std::fs::write(dir.path().join("server.json"), odd).unwrap();
    assert_eq!(load_server(dir.path()).unwrap().cookie, None);
}

#[test]
fn saves_the_page() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(load_page(dir.path()), None);
    save_page(dir.path(), "nest_room").unwrap();
    assert_eq!(load_page(dir.path()).as_deref(), Some("nest_room"));
    assert!(save_page(&dir.path().join("gone"), "x").is_err());
}

#[test]
fn a_cookie_is_not_printed() {
    let s = Server { address: "av:8080".into(), cookie: Some("openavc_panel_a=id.secret".into()) };
    assert!(!format!("{s:?}").contains("secret"));
}

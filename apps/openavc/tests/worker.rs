//! The network thread against the made-up server, in real time.

use openavc::fake::Fake;
use openavc::net::{FromServer, ToServer};
use openavc::saved::{load_server, Server};
use openavc::worker::Worker;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

struct Session {
    fake: Fake,
    worker: Worker,
    dir: tempfile::TempDir,
    got: Vec<FromServer>,
}

impl Session {
    fn new(approval: bool) -> Session {
        let fake = Fake::start(approval).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let worker = Worker::spawn(Server { address: fake.address(), cookie: None }, dir.path().into());
        Session { fake, worker, dir, got: Vec::new() }
    }

    /// Everything received up to and with the first message that `is` picks.
    fn until(&mut self, what: &str, is: impl Fn(&FromServer) -> bool) -> Vec<FromServer> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.got.extend(self.worker.received());
            if let Some(i) = self.got.iter().position(&is) {
                return self.got.drain(..=i).collect();
            }
            assert!(Instant::now() < end, "no {what}; got {:?}", self.got);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn connected(&mut self) -> Vec<FromServer> {
        self.until("pages", |m| matches!(m, FromServer::Pages(_)))
    }

    fn heard(&self, what: &Value) {
        let end = Instant::now() + Duration::from_secs(10);
        while !self.fake.heard().contains(what) {
            assert!(Instant::now() < end, "never heard {what}; heard {:?}", self.fake.heard());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn is_change(m: &FromServer, key: &str, value: Value) -> bool {
    matches!(m, FromServer::Changed(c) if c.contains(&(key.to_string(), value.clone())))
}

#[test]
fn waits_for_approval_then_connects() {
    let mut s = Session::new(true);
    let waiting = s.until("code", |m| matches!(m, FromServer::Waiting { .. }));
    assert_eq!(waiting, [FromServer::Waiting { code: s.fake.code(), space: "Nest test room".into() }]);
    let pending = load_server(s.dir.path()).unwrap().cookie.unwrap();
    s.fake.approve();
    let got = s.connected();
    assert!(
        matches!(got.as_slice(), [FromServer::Connected, FromServer::Snapshot(_), FromServer::Pages(_)]),
        "{got:?}"
    );
    let approved = load_server(s.dir.path()).unwrap().cookie.unwrap();
    assert_ne!(pending, approved);
    assert_eq!(approved, s.fake.cookie());
}

#[test]
fn passes_changes_and_presses() {
    let mut s = Session::new(false);
    s.connected();
    s.fake.set("var.temp", json!(22.5));
    s.until("change", |m| is_change(m, "var.temp", json!(22.5)));
    s.worker.send(ToServer::Press("btn_on".into()));
    s.heard(&json!({"type": "ui.press", "element_id": "btn_on"}));
    s.until("power", |m| is_change(m, "var.power", json!("on")));
    s.fake.say(&json!({"type": "ping"}).to_string());
    s.heard(&json!({"type": "pong"}));
    s.fake.say(&json!({"type": "state.delete", "keys": ["var.temp"]}).to_string());
    s.until("delete", |m| *m == FromServer::Deleted(vec!["var.temp".into()]));
    s.fake.say(&json!({"type": "ui.navigate", "page_id": "nest_volume"}).to_string());
    s.until("move", |m| *m == FromServer::Go("nest_volume".into()));
    s.fake.say(&json!({"type": "error", "message": "No", "source_type": "ui.press", "element_id": "b"}).to_string());
    s.until("refusal", |m| *m == FromServer::Refused { control: Some("b".into()), message: "No".into() });
}

#[test]
fn comes_back_after_a_drop() {
    let mut s = Session::new(false);
    s.connected();
    s.fake.drop_connections();
    s.until("loss", |m| *m == FromServer::Lost);
    s.worker.send(ToServer::Press("btn_on".into()));
    let from = Instant::now();
    s.connected();
    assert!(from.elapsed() < Duration::from_secs(5));
    s.worker.send(ToServer::Press("btn_off".into()));
    s.heard(&json!({"type": "ui.press", "element_id": "btn_off"}));
    assert!(!s.fake.heard().contains(&json!({"type": "ui.press", "element_id": "btn_on"})));
}

#[test]
fn goes_back_to_waiting_when_revoked() {
    let mut s = Session::new(true);
    s.until("code", |m| matches!(m, FromServer::Waiting { .. }));
    s.fake.approve();
    s.connected();
    s.fake.revoke();
    let got = s.until("code", |m| matches!(m, FromServer::Waiting { .. }));
    assert!(!got.contains(&FromServer::Connected), "{got:?}");
}

#[test]
fn survives_rubbish() {
    let mut s = Session::new(false);
    s.connected();
    for bad in [
        "not json",
        "[]",
        "7",
        "{\"type\": \"state.update\", \"changes\": 5}",
        "{\"type\": \"what\"}",
        "{\"type\": \"ui.navigate\"}",
        "{\"type\": \"state.delete\", \"keys\": [4]}",
    ] {
        s.fake.say(bad);
    }
    s.fake.set("var.temp", json!(1));
    let got = s.until("change", |m| is_change(m, "var.temp", json!(1)));
    assert!(!got.contains(&FromServer::Lost));
}

#[test]
fn refuses_a_huge_message() {
    let mut s = Session::new(false);
    s.connected();
    s.fake.say(&json!({"type": "x", "y": "z".repeat(4 * 1024 * 1024)}).to_string());
    s.until("loss", |m| *m == FromServer::Lost);
    s.connected();
}

#[test]
fn says_when_something_else_answers() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for s in l.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let worker = Worker::spawn(Server { address, cookie: None }, dir.path().into());
    let end = Instant::now() + Duration::from_secs(10);
    while worker.received() != [FromServer::NotOpenAvc] {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
}

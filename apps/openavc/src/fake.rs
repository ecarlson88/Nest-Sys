//! A made-up OpenAVC server for the simulator and the tests: the check-in,
//! the WebSocket and the test project (tools/project.avc), whose controls
//! change its variables as the real one's do. Not for a real network.

use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
use tungstenite::{Error, Message};

const NAME: &str = "openavc_panel_000000000000";

enum Out {
    Text(String),
    Close(u16),
    Drop,
}

struct Room {
    project: Value,
    state: Map<String, Value>,
    /// Whether panels need approval.
    approval: bool,
    /// The cookie value of the panel waiting, and of the one approved.
    pending: Option<String>,
    approved: Option<String>,
    panels: Vec<Sender<Out>>,
    heard: Vec<Value>,
}

/// Dropping it stops it.
pub struct Fake {
    room: Arc<Mutex<Room>>,
    port: u16,
    stop: Arc<AtomicBool>,
}

fn lock(room: &Mutex<Room>) -> MutexGuard<'_, Room> {
    room.lock().unwrap_or_else(|e| e.into_inner())
}

/// A code for a cookie value, as `562-103`.
fn code(value: &str) -> String {
    let n: u32 = value.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    format!("{:03}-{:03}", 562 + n % 400, 103 + n * 7 % 800)
}

impl Room {
    fn tell(&mut self, frame: &Value) {
        let text = frame.to_string();
        self.panels.retain(|p| p.send(Out::Text(text.clone())).is_ok());
    }

    fn set(&mut self, key: &str, value: Value) {
        if self.state.get(key) != Some(&value) {
            self.state.insert(key.to_string(), value.clone());
            self.tell(&json!({"type": "state.update", "changes": {key: value}}));
        }
    }

    fn element(&self, id: &str) -> Option<Value> {
        let pages = self.project["ui"]["pages"].as_array()?;
        pages.iter().flat_map(|p| p["elements"].as_array().into_iter().flatten()).find(|e| e["id"] == id).cloned()
    }

    fn act(&mut self, action: &Value, value: &Value) {
        if action["action"] == "macro" {
            let macros = self.project["macros"].as_array().cloned().unwrap_or_default();
            let steps = macros.iter().find(|m| m["id"] == action["macro"]).map(|m| m["steps"].clone());
            for step in steps.iter().flat_map(|s| s.as_array()).flatten() {
                self.act(step, value);
            }
        } else if let Some(key) = action["key"].as_str() {
            let new = if action["value"] == "$value" { value } else { &action["value"] };
            self.set(key, new.clone());
        }
    }

    /// What the server does with a panel's message.
    fn take(&mut self, m: Value) {
        let Some(e) = m["element_id"].as_str().and_then(|id| self.element(id)) else { return self.heard.push(m) };
        let kind = m["type"].as_str().unwrap_or("").trim_start_matches("ui.").to_string();
        let mut value = m["value"].clone();
        self.heard.push(m);
        let n = |key: &str| e[key].as_f64();
        if let (Some(v), Some(lo), Some(hi)) = (value.as_f64(), n("output_min"), n("output_max")) {
            let (min, max) = (n("min").unwrap_or(0.0), n("max").unwrap_or(100.0));
            value = json!(lo + (v - min) / (max - min) * (hi - lo));
        }
        let shown = &e["bindings"]["show"]["value"];
        if let (true, "change", Some(key)) = (shown["write_back"] == true, kind.as_str(), shown["key"].as_str()) {
            self.set(key, value.clone());
        }
        let actions = &e["bindings"]["do"];
        if kind == "toggle_off" {
            self.act(&actions["press"][0]["off_action"], &value);
        }
        for action in actions[&kind].as_array().into_iter().flatten() {
            self.act(action, &value);
        }
    }

    /// The check-in's answer to a cookie value, and one to set.
    fn check_in(&mut self, cookie: Option<&str>) -> (Value, Option<String>) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        if !self.approval {
            return (json!({"access": "open"}), None);
        }
        if cookie.is_some() && cookie == self.approved.as_deref() {
            return (json!({"access": "approved", "status": "approved", "name": "Nest"}), None);
        }
        // Approved since it last asked: the pending cookie is changed for the real one.
        if cookie.is_some() && cookie == self.pending.as_deref() && self.approved.is_some() {
            return (json!({"access": "approved", "status": "approved", "name": "Nest"}), self.approved.clone());
        }
        let new = (cookie.is_none() || cookie != self.pending.as_deref()).then(|| {
            self.approved = None;
            format!("waiting-{}", NEXT.fetch_add(1, Ordering::SeqCst))
        });
        if new.is_some() {
            self.pending.clone_from(&new);
        }
        let code = code(self.pending.as_deref().unwrap_or(""));
        let space = &self.project["project"]["name"];
        (json!({"access": "approved", "status": "pending", "code": code, "space": space}), new)
    }
}

fn cookie(head: &str) -> Option<String> {
    let line = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("cookie")))?;
    line.1.trim().strip_prefix(NAME)?.strip_prefix('=').map(str::to_string)
}

fn serve(mut stream: TcpStream, room: &Mutex<Room>, stop: &AtomicBool) -> Option<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut buf = [0u8; 4096];
    let n = stream.peek(&mut buf).ok()?;
    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
    if head.starts_with("GET /ws") {
        return panel(stream, cookie(&head), room, stop);
    }
    let _ = stream.read(&mut buf).ok()?;
    let (body, set) = lock(room).check_in(cookie(&head).as_deref());
    let set = set.map_or(String::new(), |v| format!("Set-Cookie: {NAME}={v}; Path=/; HttpOnly\r\n"));
    let body = body.to_string();
    let answer = format!("HTTP/1.1 200 OK\r\n{set}Content-Length: {}\r\n\r\n{body}", body.len());
    stream.write_all(answer.as_bytes()).ok()
}

fn close(code: u16) -> Option<CloseFrame> {
    Some(CloseFrame { code: CloseCode::from(code), reason: "".into() })
}

fn panel(stream: TcpStream, cookie: Option<String>, room: &Mutex<Room>, stop: &AtomicBool) -> Option<()> {
    let mut ws = tungstenite::accept(stream).ok()?;
    let (tx, rx) = channel();
    {
        let mut room = lock(room);
        if room.approval && (cookie.is_none() || cookie != room.approved) {
            ws.close(close(4010)).ok()?;
            return ws.flush().ok();
        }
        ws.send(Message::text(json!({"type": "state.snapshot", "state": room.state}).to_string())).ok()?;
        ws.send(Message::text(json!({"type": "ui.definition", "ui": room.project["ui"]}).to_string())).ok()?;
        room.panels.push(tx);
    }
    ws.get_ref().set_read_timeout(Some(Duration::from_millis(5))).ok()?;
    while !stop.load(Ordering::SeqCst) {
        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Ok(v) = serde_json::from_str(t.as_str()) {
                    lock(room).take(v);
                }
            }
            Ok(_) => {}
            Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return None,
        }
        while let Ok(out) = rx.try_recv() {
            match out {
                Out::Text(t) => ws.send(Message::text(t)).ok()?,
                Out::Close(code) => {
                    ws.close(close(code)).ok()?;
                    ws.flush().ok()?;
                }
                Out::Drop => return ws.get_ref().shutdown(Shutdown::Both).ok(),
            }
        }
    }
    None
}

impl Fake {
    /// On a port of its own on this computer; `approval`: panels wait for it.
    pub fn start(approval: bool) -> std::io::Result<Fake> {
        let project: Value = serde_json::from_str(include_str!("../tools/project.avc"))?;
        let variables = project["variables"].as_array().into_iter().flatten();
        let state =
            variables.filter_map(|v| Some((format!("var.{}", v["id"].as_str()?), v["default"].clone()))).collect();
        let (pending, approved, panels, heard) = (None, None, Vec::new(), Vec::new());
        let room = Arc::new(Mutex::new(Room { project, state, approval, pending, approved, panels, heard }));
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopping) = (room.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let (room, stop) = (shared.clone(), stopping.clone());
                std::thread::spawn(move || serve(stream, &room, &stop));
            }
        });
        Ok(Fake { room, port, stop })
    }

    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// The code of the panel waiting.
    pub fn code(&self) -> String {
        code(lock(&self.room).pending.as_deref().unwrap_or(""))
    }

    /// The approved panel's cookie, as `name=value`.
    pub fn cookie(&self) -> String {
        format!("{NAME}={}", lock(&self.room).approved.as_deref().unwrap_or(""))
    }

    pub fn approve(&self) {
        let mut room = lock(&self.room);
        room.approved = room.pending.as_ref().map(|p| format!("approved-{p}"));
    }

    pub fn revoke(&self) {
        let mut room = lock(&self.room);
        (room.approved, room.pending) = (None, None);
        for panel in room.panels.drain(..) {
            let _ = panel.send(Out::Close(4010));
        }
    }

    pub fn drop_connections(&self) {
        for panel in lock(&self.room).panels.drain(..) {
            let _ = panel.send(Out::Drop);
        }
    }

    pub fn set(&self, key: &str, value: Value) {
        lock(&self.room).set(key, value);
    }

    /// Sends every panel this text as it is.
    pub fn say(&self, text: &str) {
        for panel in &lock(&self.room).panels {
            let _ = panel.send(Out::Text(text.to_string()));
        }
    }

    /// Everything panels have sent.
    pub fn heard(&self) -> Vec<Value> {
        lock(&self.room).heard.clone()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

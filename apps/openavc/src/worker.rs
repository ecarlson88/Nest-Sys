//! The network thread: checks in until the server lets this panel in, then
//! follows it over the WebSocket, and starts again when that ends. The
//! screen never waits for it.
//!
//! Anything can answer at the address, so every message has a size limit
//! and one that makes no sense is passed over. Nothing sent while there is
//! no connection is kept for the next.

use crate::app::KEYS_MAX;
use crate::checkin::{check_in, resolve, Answer, Failed, TIMEOUT};
use crate::net::{FromServer, ToServer};
use crate::page::pages;
use crate::saved::{save_server, Server};
use serde_json::{json, Value};
use std::io::ErrorKind;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{client::client_with_config, Error, Message, WebSocket};

const QUERY: &str = "client=panel&peers=named&namespaces=device,var,ui,system,plugin,isc";
/// Close code: this panel is not, or no longer, approved.
const NOT_APPROVED: u16 = 4010;
const MESSAGE_MAX: usize = 4 * 1024 * 1024;
const RETRY: Duration = Duration::from_secs(2);
/// How often a panel waiting for approval asks.
const ASK: Duration = Duration::from_secs(3);
/// The server pings every 30 s; nothing for this long is a dead connection.
const SILENCE: Duration = Duration::from_secs(75);
/// How long a read waits, and so how late a press can go.
const TURN: Duration = Duration::from_millis(10);

/// Dropping it ends the thread, within a request's time limit.
pub struct Worker {
    to: Sender<ToServer>,
    from: Receiver<FromServer>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    /// `dir` is where a new cookie is saved, with the server's address.
    pub fn spawn(server: Server, dir: PathBuf) -> Worker {
        let (to, orders) = channel();
        let (out, from) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = Thread { server, dir, orders, out, stop: stop.clone(), state: String::new() };
        std::thread::spawn(move || thread.run());
        Worker { to, from, stop }
    }

    pub fn send(&self, m: ToServer) {
        let _ = self.to.send(m);
    }

    pub fn received(&self) -> Vec<FromServer> {
        self.from.try_iter().collect()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Thread {
    server: Server,
    dir: PathBuf,
    orders: Receiver<ToServer>,
    out: Sender<FromServer>,
    stop: Arc<AtomicBool>,
    /// What the log said last: only a change is logged.
    state: String,
}

/// A message from the server; None for one the Nest has no use for.
fn message(v: &Value) -> Option<FromServer> {
    let text = |key: &str| v[key].as_str().map(str::to_string);
    Some(match v["type"].as_str()? {
        "state.snapshot" => {
            let state = v["state"].as_object()?;
            FromServer::Snapshot(state.iter().take(KEYS_MAX).map(|(k, v)| (k.clone(), v.clone())).collect())
        }
        "ui.definition" => FromServer::Pages(pages(&v["ui"])),
        "state.update" => {
            FromServer::Changed(v["changes"].as_object()?.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        }
        "state.delete" => {
            FromServer::Deleted(v["keys"].as_array()?.iter().filter_map(Value::as_str).map(str::to_string).collect())
        }
        "ui.navigate" => FromServer::Go(text("page_id")?),
        "error" => {
            FromServer::Refused { control: text("element_id"), message: text("message")?.chars().take(200).collect() }
        }
        _ => return None,
    })
}

impl Thread {
    fn run(mut self) {
        while !self.stopping() {
            let wait = match check_in(&self.server) {
                Ok((answer, cookie)) => {
                    self.keep(cookie);
                    self.answered(answer)
                }
                Err(Failed::Unreachable) => {
                    self.log("no answer from the server");
                    RETRY
                }
                Err(Failed::NotOpenAvc) => {
                    self.say("what answers is not OpenAVC", FromServer::NotOpenAvc);
                    ASK
                }
            };
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.stopping() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn log(&mut self, state: &str) {
        if self.state != state {
            eprintln!("openavc: {state}");
            self.state = state.to_string();
        }
    }

    fn say(&mut self, state: &str, m: FromServer) {
        self.log(state);
        let _ = self.out.send(m);
    }

    fn keep(&mut self, cookie: Option<String>) {
        if cookie.is_none() || cookie == self.server.cookie || self.stopping() {
            return;
        }
        self.server.cookie = cookie;
        if let Err(e) = save_server(&self.dir, &self.server) {
            eprintln!("openavc: could not save the panel's cookie: {}", e.kind());
        }
    }

    /// Acts on the check-in's answer; how long until the next one.
    fn answered(&mut self, answer: Answer) -> Duration {
        match answer {
            Answer::Open => return self.connection(),
            Answer::Pending { code, space } => {
                self.say("waiting for approval", FromServer::Waiting { code, space });
            }
            Answer::Denied => self.say("denied", FromServer::Denied),
            Answer::Full => self.say("too many panels are waiting", FromServer::Full),
            Answer::NeedsHttps => self.say("the server needs HTTPS", FromServer::NeedsHttps),
        }
        ASK
    }

    /// One connection, from start to end.
    fn connection(&mut self) -> Duration {
        let mut ws = match self.connect() {
            Ok(ws) => ws,
            Err(why) => {
                self.log(&format!("no connection: {why}"));
                return RETRY;
            }
        };
        // What was asked for before this connection is not for it.
        while self.orders.try_recv().is_ok() {}
        let mut admitted = false;
        let end = self.follow(&mut ws, &mut admitted);
        if admitted {
            self.say(&format!("connection lost: {}", end.why), FromServer::Lost);
        } else {
            self.log(&format!("not let in: {}", end.why));
        }
        if end.not_approved && admitted {
            Duration::ZERO
        } else {
            RETRY
        }
    }

    fn connect(&self) -> Result<WebSocket<TcpStream>, String> {
        let addr = resolve(&self.server.address).ok_or("no such address")?;
        let stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| e.kind().to_string())?;
        let set = |e: std::io::Error| e.kind().to_string();
        stream.set_nodelay(true).map_err(set)?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(set)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(set)?;
        let url = format!("ws://{}/ws?{QUERY}", self.server.address);
        let mut request = url.into_client_request().map_err(|_| "no such address")?;
        if let Some(cookie) = self.server.cookie.as_deref().and_then(|c| HeaderValue::from_str(c).ok()) {
            request.headers_mut().insert("Cookie", cookie);
        }
        let config = WebSocketConfig::default().max_message_size(Some(MESSAGE_MAX)).max_frame_size(Some(MESSAGE_MAX));
        let (ws, _) = client_with_config(request, stream, Some(config)).map_err(|_| "the handshake failed")?;
        ws.get_ref().set_read_timeout(Some(TURN)).map_err(set)?;
        Ok(ws)
    }

    /// Passes messages both ways until the connection ends. The server lets
    /// a panel in with its first message, or closes.
    fn follow(&mut self, ws: &mut WebSocket<TcpStream>, admitted: &mut bool) -> End {
        let mut heard = Instant::now();
        loop {
            if self.stopping() {
                let _ = ws.close(None);
                return End::new("stopping");
            }
            match ws.read() {
                Ok(Message::Text(text)) => {
                    heard = Instant::now();
                    if !*admitted {
                        *admitted = true;
                        self.say("connected", FromServer::Connected);
                    }
                    let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                    if v["type"] == "ping" {
                        if ws.send(Message::text(json!({"type": "pong"}).to_string())).is_err() {
                            return End::new("sending failed");
                        }
                    } else if let Some(m) = message(&v) {
                        let _ = self.out.send(m);
                    }
                }
                Ok(Message::Close(frame)) => {
                    let code = frame.map_or(0, |f| u16::from(f.code));
                    return End { why: format!("closed with {code}"), not_approved: code == NOT_APPROVED };
                }
                Ok(_) => heard = Instant::now(),
                Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(Error::Io(e)) => return End::new(&e.kind().to_string()),
                Err(Error::Capacity(_)) => return End::new("a message too large"),
                Err(_) => return End::new("the connection ended"),
            }
            while let Ok(m) = self.orders.try_recv() {
                if ws.send(Message::text(m.frame().to_string())).is_err() {
                    return End::new("sending failed");
                }
            }
            if heard.elapsed() > SILENCE {
                return End::new("nothing heard");
            }
        }
    }
}

struct End {
    why: String,
    not_approved: bool,
}

impl End {
    fn new(why: &str) -> End {
        End { why: why.to_string(), not_approved: false }
    }
}

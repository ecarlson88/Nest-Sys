//! A small HTTP server for tests: it answers each request from a closure and
//! records what it was asked. It speaks plain HTTP on 127.0.0.1.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    /// The path with its query.
    pub path: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

pub enum Body {
    Bytes(Vec<u8>),
    /// No length, and bytes for as long as the client reads.
    Endless,
    /// The head is never sent: the server just sits there.
    Stall,
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Response {
    pub fn status(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Body::Bytes(Vec::new()) }
    }
    pub fn json(status: u16, body: &str) -> Response {
        Response::bytes(status, body.as_bytes().to_vec())
    }
    pub fn bytes(status: u16, body: Vec<u8>) -> Response {
        Response { status, headers: Vec::new(), body: Body::Bytes(body) }
    }
    pub fn header(mut self, name: &str, value: &str) -> Response {
        self.headers.push((name.into(), value.into()));
        self
    }
    pub fn endless(status: u16) -> Response {
        Response { status, headers: Vec::new(), body: Body::Endless }
    }
    pub fn stall() -> Response {
        Response { status: 0, headers: Vec::new(), body: Body::Stall }
    }
}

pub struct Mock {
    /// `http://127.0.0.1:<port>`
    pub base: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    endless: Arc<AtomicUsize>,
}

impl Mock {
    pub fn serve(handler: impl Fn(&Recorded) -> Response + Send + Sync + 'static) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let endless = Arc::new(AtomicUsize::new(0));
        let handler = Arc::new(handler);
        let (reqs, count) = (requests.clone(), endless.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (handler, reqs, count) = (handler.clone(), reqs.clone(), count.clone());
                std::thread::spawn(move || {
                    let _ = handle(stream, &*handler, &reqs, &count);
                });
            }
        });
        Mock { base, requests, endless }
    }

    /// Answers every request with the same canned status and body.
    pub fn always(status: u16, body: &str) -> Mock {
        let body = body.to_string();
        Mock::serve(move |_| Response::json(status, &body))
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub fn count(&self, method: &str, path_prefix: &str) -> usize {
        self.requests().iter().filter(|r| r.method == method && r.path.starts_with(path_prefix)).count()
    }

    /// Bytes written for `Body::Endless` so far.
    pub fn endless_bytes(&self) -> usize {
        self.endless.load(Ordering::SeqCst)
    }
}

/// A base URL where nothing listens.
pub fn dead_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

fn handle(
    mut stream: TcpStream,
    handler: &dyn Fn(&Recorded) -> Response,
    requests: &Mutex<Vec<Recorded>>,
    endless: &AtomicUsize,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        buf.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&buf).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_lowercase(), v.trim().to_string())).collect();
    let length: usize =
        headers.iter().find(|(n, _)| n == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body)?;
    let recorded = Recorded { method, path, headers, body };
    requests.lock().unwrap().push(recorded.clone());
    let response = handler(&recorded);
    let mut out = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", response.status);
    for (n, v) in &response.headers {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    match response.body {
        Body::Bytes(bytes) => {
            out.push_str(&format!("Content-Length: {}\r\n\r\n", bytes.len()));
            stream.write_all(out.as_bytes())?;
            stream.write_all(&bytes)?;
        }
        Body::Endless => {
            out.push_str("\r\n");
            stream.write_all(out.as_bytes())?;
            let chunk = [b'x'; 8192];
            loop {
                stream.write_all(&chunk)?;
                endless.fetch_add(chunk.len(), Ordering::SeqCst);
                // Paced, so that what was written is close to what the client read,
                // not what the kernel's buffers could hold.
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Body::Stall => std::thread::sleep(Duration::from_secs(4)),
    }
    Ok(())
}

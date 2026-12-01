//! A face shown in a browser in place of the unit's display: the mouse
//! wheel or the arrow keys turn the ring, a mouse button or the space bar
//! is the click, and on a phone a drag around the ring turns it and a tap
//! on the face clicks.
//!
//! A [`Server`] answers the page (`sim.html`), the latest frame as a PNG
//! (only once newer than the one the page has) and the page's inputs. Its
//! owner polls it between frames.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use crate::canvas::Canvas;
use crate::input::Input;

const PAGE: &str = include_str!("sim.html");

/// What the browser asked for.
enum Request {
    Page,
    /// The latest frame, unless the browser already has version `have`.
    Frame(Option<u64>),
    Input(String, i32),
    Other,
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let path = head.lines().next()?.split_whitespace().nth(1)?.to_owned();
    let (route, query) = path.split_once('?').unwrap_or((&path, ""));
    let param = |key: &str| {
        query.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('=')).map(str::to_owned))
    };
    Some(match route {
        "/" => Request::Page,
        "/frame" => Request::Frame(param("have").and_then(|v| v.parse().ok())),
        "/input" => {
            Request::Input(param("e").unwrap_or_default(), param("n").and_then(|n| n.parse().ok()).unwrap_or(0))
        }
        _ => Request::Other,
    })
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn respond_frame(stream: &mut TcpStream, version: u64, png: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nX-Version: {version}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        png.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(png);
}

/// The simulator's web server.
pub struct Server {
    listener: TcpListener,
    frame: Vec<u8>,
    version: u64,
}

impl Server {
    /// Listens on `addr` (e.g. 127.0.0.1:8480).
    pub fn bind(addr: &str) -> std::io::Result<Server> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Server { listener, frame: Vec::new(), version: 0 })
    }

    /// Answers what the browser asked since the last poll; returns the
    /// inputs it sent.
    pub fn poll(&mut self) -> Vec<Input> {
        let mut inputs = Vec::new();
        while let Ok((mut stream, _)) = self.listener.accept() {
            let _ = stream.set_nonblocking(false);
            match read_request(&mut stream) {
                Some(Request::Page) => respond(&mut stream, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes()),
                Some(Request::Frame(have)) if have == Some(self.version) => {
                    respond(&mut stream, "204 No Content", "text/plain", b"")
                }
                Some(Request::Frame(_)) => respond_frame(&mut stream, self.version, &self.frame),
                Some(Request::Input(e, n)) => {
                    match e.as_str() {
                        "turn" => inputs.push(Input::Turn(n)),
                        "down" => inputs.push(Input::Down),
                        "up" => inputs.push(Input::Up),
                        _ => {}
                    }
                    respond(&mut stream, "204 No Content", "text/plain", b"");
                }
                _ => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
            }
        }
        inputs
    }

    /// Makes `canvas` the frame the page shows next.
    pub fn show(&mut self, canvas: &Canvas) {
        self.frame = canvas.to_png();
        self.version += 1;
    }
}

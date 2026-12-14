//! The network thread. It takes the app's `Sent` requests one at a time, in
//! id order, and answers each with exactly one `Reply` of the same id,
//! whatever happens: a panic or a failure is a reply, never silence.

use crate::discover;
use crate::http;
use crate::net::{Outcome, Problem, Reply, Request, Sent};
use crate::sonos::{self, Command, SoapError};
use std::collections::VecDeque;
use std::net::{SocketAddr, SocketAddrV4};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// How a Find looks beyond the addresses it is given.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// The speakers' port: 1400, other than in tests.
    pub port: u16,
    pub ssdp: bool,
    pub sweep: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config { port: sonos::PORT, ssdp: true, sweep: true }
    }
}

pub struct Worker {
    requests: Sender<Sent>,
    replies: Receiver<Reply>,
}

impl Worker {
    pub fn spawn(config: Config) -> Worker {
        let (requests, inbox) = channel::<Sent>();
        let (outbox, replies) = channel::<Reply>();
        std::thread::spawn(move || {
            let mut pending = VecDeque::new();
            loop {
                if pending.is_empty() {
                    match inbox.recv() {
                        Ok(sent) => pending.push_back(sent),
                        Err(_) => break,
                    }
                }
                pending.extend(inbox.try_iter());
                let Some(sent) = pending.pop_front() else { continue };
                // A volume with another volume right behind it is out of
                // date: answered without a call, so that turning the ring on
                // a slow network is not a queue of calls.
                let is_volume = |r: &Request| matches!(r, Request::Command { command: Command::Volume(_), .. });
                let superseded = is_volume(&sent.request) && pending.front().is_some_and(|n| is_volume(&n.request));
                let outcome = if superseded { Outcome::Done } else { guarded(|| handle(config, &sent.request)) };
                if outbox.send(Reply { id: sent.id, outcome }).is_err() {
                    break;
                }
            }
        });
        Worker { requests, replies }
    }

    /// Queues a request; never blocks.
    pub fn send(&self, sent: Sent) {
        let _ = self.requests.send(sent);
    }

    /// The replies that have arrived, oldest first; never blocks.
    pub fn replies(&self) -> Vec<Reply> {
        self.replies.try_iter().collect()
    }
}

/// A panic in a request is a speaker that went away, not a dead thread.
fn guarded(f: impl FnOnce() -> Outcome) -> Outcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Outcome::Failed(Problem::Gone))
}

fn failed(e: SoapError) -> Outcome {
    match e {
        // The speaker answered, and said no: 701 and friends.
        SoapError::Upnp(_) | SoapError::Status(_) => Outcome::Refused,
        SoapError::Http(_) => Outcome::Failed(Problem::Gone),
    }
}

pub fn handle(config: Config, request: &Request) -> Outcome {
    match request {
        Request::Find(hosts) => find(config, hosts),
        Request::Rooms(addr) => match sonos::groups(*addr) {
            Ok(g) if !g.is_empty() => Outcome::Rooms(g),
            Ok(_) => Outcome::Failed(Problem::NotFound),
            Err(e) => failed(e),
        },
        Request::Poll { addr, room } => sonos::playback(*addr, room).map_or_else(failed, Outcome::Player),
        Request::Command { addr, command } => sonos::command(*addr, *command).map_or_else(failed, |_| Outcome::Done),
        Request::Art { url, fallback } => {
            let got = art(url).or_else(|e| {
                eprintln!("sonos: {e}");
                fallback.as_deref().ok_or(e).and_then(art)
            });
            Outcome::Art(got.map_err(|e| eprintln!("sonos: {e}")).ok())
        }
    }
}

/// The first speaker that tells us the rooms.
fn find(config: Config, hosts: &[std::net::Ipv4Addr]) -> Outcome {
    let ask = |addrs: &[SocketAddr]| addrs.iter().find_map(|a| sonos::groups(*a).ok().filter(|g| !g.is_empty()));
    let saved: Vec<SocketAddr> = hosts.iter().map(|h| SocketAddr::V4(SocketAddrV4::new(*h, config.port))).collect();
    if let Some(g) = ask(&saved) {
        return Outcome::Rooms(g);
    }
    let own = discover::own_address();
    if config.ssdp {
        if own.is_none() {
            return Outcome::Failed(Problem::NoWifi);
        }
        if let Some(g) = ask(&discover::ssdp(discover::SSDP_WAIT)) {
            return Outcome::Rooms(g);
        }
    }
    if config.sweep {
        if let Some(own) = own {
            eprintln!("sonos: no SSDP answer; sweeping the network");
            if let Some(g) = ask(&discover::sweep(own, config.port)) {
                return Outcome::Rooms(g);
            }
        }
    }
    Outcome::Failed(Problem::NotFound)
}

/// Redirects followed for art, at most.
const REDIRECTS: usize = 3;

fn art(url: &str) -> Result<nest_ui::canvas::Image, String> {
    let mut url = url.to_string();
    for _ in 0..=REDIRECTS {
        let rest = url.strip_prefix("http://").ok_or_else(|| format!("art: not plain http: {url}"))?;
        let (hostport, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
        let addrs: Vec<SocketAddr> = match hostport.parse() {
            Ok(a) => vec![a],
            Err(_) => {
                use std::net::ToSocketAddrs;
                let with_port = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
                let mut all: Vec<SocketAddr> =
                    with_port.to_socket_addrs().map_err(|e| format!("art: {hostport}: {e}"))?.collect();
                // The unit's network is IPv4: its addresses first, the rest after.
                all.sort_by_key(|a| !a.is_ipv4());
                all
            }
        };
        if addrs.is_empty() {
            return Err(format!("art: {hostport}: no address"));
        }
        let headers = [("Host", hostport)];
        let mut answer = None;
        let mut last = None;
        for addr in addrs.into_iter().take(4) {
            match http::request(addr, "GET", &path, &headers, b"", Duration::from_secs(5), crate::art::ART_MAX_BYTES) {
                Ok(r) => {
                    answer = Some(r);
                    break;
                }
                // Another address may answer where this one would not connect.
                Err(e @ http::Error::Net(_)) => last = Some(e),
                Err(e) => return Err(format!("art: {hostport}: {e:?}")),
            }
        }
        let r = answer.ok_or_else(|| format!("art: {hostport}: {:?}", last.expect("one address was tried")))?;
        match (r.status, r.location) {
            (200, _) => return crate::art::decode(&r.body),
            (301 | 302 | 303 | 307 | 308, Some(to)) => {
                // A path on the same server, or a whole URL.
                url = if to.starts_with('/') { format!("http://{hostport}{to}") } else { to };
            }
            (status, _) => return Err(format!("art: {hostport}: HTTP {status}")),
        }
    }
    Err("art: too many redirects".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that answers only for the name `localhost:PORT`, as a CDN
    /// would: /old redirects to /art.jpg, /https redirects to https.
    fn art_server() -> u16 {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0u8; 2048];
                let n = s.read(&mut b).unwrap_or(0);
                let req = String::from_utf8_lossy(&b[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let named = req.contains(&format!("Host: localhost:{port}\r\n"));
                let jpg = include_bytes!("../tests/data/art.jpg");
                let head = match (named, path.as_str()) {
                    (false, _) => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                    (true, "/old") => "HTTP/1.1 301 Moved\r\nLocation: /art.jpg\r\nContent-Length: 0\r\n\r\n".into(),
                    (true, "/https") => {
                        "HTTP/1.1 301 Moved\r\nLocation: https://x/y\r\nContent-Length: 0\r\n\r\n".into()
                    }
                    (true, "/art.jpg") => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", jpg.len()),
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into(),
                };
                let _ = s.write_all(head.as_bytes());
                if head.starts_with("HTTP/1.1 200") {
                    let _ = s.write_all(jpg);
                }
            }
        });
        port
    }

    #[test]
    fn art_sends_the_servers_name_and_follows_redirects() {
        let port = art_server();
        assert!(art(&format!("http://localhost:{port}/art.jpg")).is_ok(), "by name");
        assert!(art(&format!("http://127.0.0.1:{port}/art.jpg")).is_err(), "the server wants its name");
        assert!(art(&format!("http://localhost:{port}/old")).is_ok(), "a redirect");
        assert!(art(&format!("http://localhost:{port}/https")).is_err(), "no https");
    }

    #[test]
    fn a_name_with_an_address_that_refuses_tries_the_next() {
        // "localhost" is ::1 and 127.0.0.1 on many machines, ::1 first on
        // some; the server is on 127.0.0.1 only.
        let port = art_server();
        assert!(art(&format!("http://localhost:{port}/art.jpg")).is_ok());
    }

    #[test]
    fn failed_art_falls_back_to_the_speakers() {
        let port = art_server();
        let config = Config { port: 1, ssdp: false, sweep: false };
        let request = Request::Art {
            url: format!("http://localhost:{port}/https"),
            fallback: Some(format!("http://localhost:{port}/art.jpg")),
        };
        assert!(matches!(handle(config, &request), Outcome::Art(Some(_))));
        let request = Request::Art { url: format!("http://localhost:{port}/https"), fallback: None };
        assert!(matches!(handle(config, &request), Outcome::Art(None)));
    }

    #[test]
    fn a_panic_is_a_gone_speaker() {
        assert_eq!(guarded(|| panic!("boom")), Outcome::Failed(Problem::Gone));
    }

    #[test]
    fn nothing_to_find_is_not_found() {
        let config = Config { port: 1, ssdp: false, sweep: false };
        assert_eq!(
            handle(config, &Request::Find(vec![std::net::Ipv4Addr::LOCALHOST])),
            Outcome::Failed(Problem::NotFound)
        );
    }
}

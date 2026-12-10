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
        Request::Art(url) => Outcome::Art(art(url).map_err(|e| eprintln!("sonos: {e}")).ok()),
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

fn art(url: &str) -> Result<nest_ui::canvas::Image, String> {
    let rest = url.strip_prefix("http://").ok_or("art: not http")?;
    let (hostport, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let addr: SocketAddr = match hostport.parse() {
        Ok(a) => a,
        Err(_) => {
            use std::net::ToSocketAddrs;
            let with_port = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:80") };
            with_port.to_socket_addrs().map_err(|e| format!("art: {e}"))?.next().ok_or("art: no address")?
        }
    };
    let r = http::request(addr, "GET", &path, &[], b"", Duration::from_secs(5), crate::art::ART_MAX_BYTES)
        .map_err(|e| format!("art: {e:?}"))?;
    if r.status != 200 {
        return Err(format!("art: HTTP {}", r.status));
    }
    crate::art::decode(&r.body)
}

#[cfg(test)]
mod tests {
    use super::*;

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

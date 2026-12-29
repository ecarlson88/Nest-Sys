//! Finding Music Assistant's server when its address is not known: a sweep
//! of the unit's own /24 for the server's port. The unit's kernel has no IP
//! multicast (tools/launcher/APPS.md, "The unit"), so the server's mDNS
//! announcement (`_mass._tcp`) cannot be heard. Whatever answers the port is
//! then asked `GET /info` by the worker to see that it is Music Assistant.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::time::Duration;

/// The most addresses taken from one sweep.
const FOUND_MAX: usize = 32;
/// The sweep: threads, and how long each address is given.
const SWEEP_THREADS: usize = 32;
const SWEEP_CONNECT: Duration = Duration::from_millis(400);

/// The address this unit's default route leaves from, when it is private.
pub fn own_address() -> Option<Ipv4Addr> {
    // Connecting a UDP socket sends nothing; it only picks the route.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

/// Every address in `own`'s /24 that takes a connection on `port`.
pub fn sweep(own: Ipv4Addr, port: u16) -> Vec<SocketAddr> {
    let [a, b, c, me] = own.octets();
    let all: Vec<SocketAddr> = (1..=254u8)
        .filter(|&d| d != me)
        .map(|d| SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(a, b, c, d), port)))
        .collect();
    let (tx, rx) = mpsc::channel();
    let per = all.len().div_ceil(SWEEP_THREADS);
    let mut threads = Vec::new();
    for part in all.chunks(per.max(1)) {
        let (part, tx) = (part.to_vec(), tx.clone());
        threads.push(std::thread::spawn(move || {
            for addr in part {
                if TcpStream::connect_timeout(&addr, SWEEP_CONNECT).is_ok() {
                    let _ = tx.send(addr);
                }
            }
        }));
    }
    drop(tx);
    for t in threads {
        let _ = t.join();
    }
    let mut found: Vec<SocketAddr> = rx.try_iter().take(FOUND_MAX).collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_finds_a_listener() {
        // 127.0.0.0/24 stands in for the Wi-Fi's network.
        let l = std::net::TcpListener::bind("127.0.0.7:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let found = sweep(Ipv4Addr::new(127, 0, 0, 200), port);
        assert!(found.contains(&l.local_addr().unwrap()), "{found:?}");
    }
}

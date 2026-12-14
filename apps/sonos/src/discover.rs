//! Finding a speaker to ask for the household's rooms, three ways, each
//! tried when the one before finds nothing:
//!
//! 1. The addresses kept from last time (settings.json's `hosts`, which can
//!    also be written by hand).
//! 2. SSDP: an M-SEARCH for ZonePlayers, sent to the multicast group and
//!    to the broadcast address. Answers come back unicast, so the
//!    thermostat's kernel, which has no IP multicast, still hears them
//!    (tools/launcher/APPS.md, "The unit").
//! 3. A sweep of the unit's own /24 for port 1400.
//!
//! Any one speaker that answers is enough: it knows every room.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SSDP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const BROADCAST: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::BROADCAST, 1900);
const SEARCH: &str = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: urn:schemas-upnp-org:device:ZonePlayer:1\r\n\r\n";
/// How long SSDP answers are listened for.
pub const SSDP_WAIT: Duration = Duration::from_millis(2500);
/// The most speakers taken from one search.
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

/// A speaker's address from an SSDP answer: its `LOCATION`, and only if it
/// says it is a ZonePlayer (other UPnP devices answer broadcasts too).
pub fn parse_answer(text: &str) -> Option<SocketAddr> {
    let mut location = None;
    let mut zone_player = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("location") {
            location = Some(v);
        }
        if (k.eq_ignore_ascii_case("st") || k.eq_ignore_ascii_case("usn")) && v.contains("ZonePlayer") {
            zone_player = true;
        }
    }
    let rest = location?.strip_prefix("http://")?;
    let hostport = rest.split('/').next()?;
    let addr: SocketAddrV4 = hostport.parse().ok()?;
    zone_player.then_some(SocketAddr::V4(addr))
}

/// Speakers that answer an M-SEARCH within `wait`.
pub fn ssdp(wait: Duration) -> Vec<SocketAddr> {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return Vec::new() };
    let _ = socket.set_broadcast(true);
    let _ = socket.set_multicast_ttl_v4(2);
    // Sent twice to each: UDP on Wi-Fi gets lost.
    for _ in 0..2 {
        let _ = socket.send_to(SEARCH.as_bytes(), SSDP);
        let _ = socket.send_to(SEARCH.as_bytes(), BROADCAST);
    }
    let end = Instant::now() + wait;
    let mut found = BTreeSet::new();
    let mut buf = [0u8; 2048];
    while found.len() < FOUND_MAX {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || socket.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Some(addr) = parse_answer(&String::from_utf8_lossy(&buf[..n])) {
                    // Only a speaker's own address: an answer cannot send us elsewhere.
                    if addr.ip() == from.ip() {
                        found.insert(addr);
                    }
                }
            }
            Err(_) => break,
        }
    }
    found.into_iter().collect()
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
    fn reads_a_zone_players_answer() {
        let text = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age = 1800\r\nLOCATION: http://192.168.1.20:1400/xml/device_description.xml\r\nSERVER: Linux UPnP/1.0 Sonos/80.1-55014 (ZPS27)\r\nST: urn:schemas-upnp-org:device:ZonePlayer:1\r\nUSN: uuid:RINCON_A::urn:schemas-upnp-org:device:ZonePlayer:1\r\n\r\n";
        assert_eq!(parse_answer(text), Some("192.168.1.20:1400".parse().unwrap()));
    }

    #[test]
    fn ignores_other_devices_and_rubbish() {
        let tv = "HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.9:8080/desc.xml\r\nST: upnp:rootdevice\r\n\r\n";
        assert_eq!(parse_answer(tv), None);
        assert_eq!(parse_answer("ST: ZonePlayer\r\nLOCATION: http://name.local:1400/\r\n"), None);
        assert_eq!(parse_answer(""), None);
        assert_eq!(parse_answer("\u{0}\u{1}::::"), None);
    }

    #[test]
    fn the_sweep_finds_a_listener() {
        // 127.0.0.0/24 stands in for the Wi-Fi's network.
        let l = std::net::TcpListener::bind("127.0.0.7:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let found = sweep(Ipv4Addr::new(127, 0, 0, 200), port);
        assert!(found.contains(&l.local_addr().unwrap()), "{found:?}");
    }
}

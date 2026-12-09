//! Finding Cores: each announces itself every 2 s in a multicast datagram
//! (XML, `<QDP>`), seen from Designer's emulation (apps/qsys/HANDOFF.md).
//!
//! The thermostat's kernel is built without IP multicast: joining a group
//! sets the Wi-Fi chip's filter but tells the network nothing, and an access
//! point that forwards only what was asked for then forwards none of it. So
//! the asking (the IGMP reports) is done here, from a raw socket.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 23, 175);
const PORT: u16 = 2467;
/// Where IGMPv3 reports go.
const IGMP_V3: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 22);
/// Limits on what is taken from the network: anyone can send these.
const DATAGRAM_MAX: usize = 8192;
const NAME_MAX: usize = 64;
pub const CORES_MAX: usize = 32;
/// How many of those one address may be, so that one cannot crowd out the
/// rest; and how many of the one wanted are kept beyond them all.
const FROM_ONE_MAX: usize = 4;
const WANTED_MAX: usize = 8;
/// The longest entity, and the most text one shown character can take.
const ENTITY_MAX: usize = 10;
/// Announcements waiting to be taken: more are dropped.
const WAITING_MAX: usize = 64;
/// A Core not heard for this long is gone.
const GONE_MS: u64 = 10_000;
/// How often the reports are sent.
const REPORT_EVERY: Duration = Duration::from_secs(10);
/// With nothing heard for this long the socket is made anew: Wi-Fi may have
/// come up, or come back with another address, since.
const RENEW_AFTER: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(250);

/// What a Core says of itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Announced {
    pub name: String,
    /// The running design's name; empty if none, or not said.
    pub design: String,
    pub design_code: String,
    /// A Core; other devices may announce themselves too.
    pub core: bool,
    /// Designer emulating, rather than a Core.
    pub emulator: bool,
    /// False for the backup of a redundant pair.
    pub primary: bool,
}

/// The text between the first `<tag>` and the `</tag>` after it.
fn section<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

/// Text with XML's entities decoded; what is not one is left as it is.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let near = &rest.as_bytes()[..rest.len().min(ENTITY_MAX + 2)];
        let entity = near.iter().position(|&b| b == b';').map(|end| (&rest[1..end], end));
        let decoded = entity.and_then(|(e, end)| {
            let c = match e {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => match e.strip_prefix('#') {
                    Some(n) => match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => n.parse().ok(),
                    }
                    .and_then(char::from_u32),
                    None => None,
                },
            };
            c.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `tag`'s text in `within`, fit to show: None if it is not there, is too
/// long, or holds nothing to show.
fn text(within: &str, tag: &str) -> Option<String> {
    let raw = section(within, tag)?;
    if raw.len() > NAME_MAX * (ENTITY_MAX + 2) {
        return None;
    }
    // Nor what cannot be seen: names told apart by it look the same.
    let unseen = |c: &char| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let t: String = decode(raw).chars().filter(|c| !c.is_control() && !unseen(c)).collect();
    let t = t.trim();
    (!t.is_empty() && t.chars().count() <= NAME_MAX).then(|| t.to_owned())
}

/// Reads an announcement; None if it is not one.
pub fn parse(datagram: &[u8]) -> Option<Announced> {
    if datagram.len() > DATAGRAM_MAX {
        return None;
    }
    let qdp = section(std::str::from_utf8(datagram).ok()?, "QDP")?;
    let device = section(qdp, "device")?;
    let control = section(qdp, "control").unwrap_or("");
    Some(Announced {
        name: text(device, "name")?,
        design: text(control, "design_pretty").unwrap_or_default(),
        design_code: text(control, "design_code").unwrap_or_default(),
        core: text(device, "type").as_deref() == Some("core"),
        emulator: text(device, "type").as_deref() == Some("emulator"),
        primary: text(control, "primary").as_deref() != Some("0"),
    })
}

/// A Core heard, and where from.
#[derive(Clone, Debug, PartialEq)]
pub struct Core {
    pub said: Announced,
    pub addr: IpAddr,
}

/// The Cores heard lately.
#[derive(Default)]
pub struct Heard {
    /// The Core that is wanted is heard however many others there are.
    pub wanted: Option<String>,
    /// By name and address: what was said last, and when.
    cores: BTreeMap<(String, IpAddr), (Announced, u64)>,
}

impl Heard {
    pub fn hear(&mut self, said: Announced, addr: IpAddr, now_ms: u64) {
        self.forget(now_ms);
        let key = (said.name.clone(), addr);
        let room = if self.wanted.as_ref() == Some(&said.name) {
            self.cores.keys().filter(|(n, _)| *n == said.name).count() < WANTED_MAX
        } else {
            self.cores.len() < CORES_MAX && self.cores.keys().filter(|(_, a)| *a == addr).count() < FROM_ONE_MAX
        };
        if room || self.cores.contains_key(&key) {
            self.cores.insert(key, (said, now_ms));
        }
    }

    fn forget(&mut self, now_ms: u64) {
        self.cores.retain(|_, (_, at)| now_ms.saturating_sub(*at) < GONE_MS);
    }

    /// The Cores there now, by name and then address.
    pub fn cores(&mut self, now_ms: u64) -> Vec<Core> {
        self.forget(now_ms);
        self.cores.iter().map(|((_, addr), (said, _))| Core { said: said.clone(), addr: *addr }).collect()
    }
}

/// The IGMP messages asking for the group, and where each goes: version 3
/// and version 2 (the two sent when it worked on the unit).
pub fn igmp_reports() -> [(Vec<u8>, Ipv4Addr); 2] {
    let g = GROUP.octets();
    // Version 3: one record, "exclude nothing" (type 4), no sources.
    let mut v3 = vec![0x22, 0, 0, 0, 0, 0, 0, 1, 4, 0, 0, 0];
    v3.extend(g);
    let mut v2 = vec![0x16, 0, 0, 0];
    v2.extend(g);
    for m in [&mut v3, &mut v2] {
        let mut sum: u32 = m.chunks(2).map(|c| u32::from(u16::from_be_bytes([c[0], c[1]]))).sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        m[2..4].copy_from_slice(&(!(sum as u16)).to_be_bytes());
    }
    [(v3, IGMP_V3), (v2, GROUP)]
}

/// This unit's address on its network.
fn local() -> Option<Ipv4Addr> {
    sys::local().or_else(|| {
        let s = UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect((GROUP, PORT)).ok()?;
        match s.local_addr().ok()?.ip() {
            IpAddr::V4(a) if !a.is_unspecified() => Some(a),
            _ => None,
        }
    })
}

#[cfg(target_os = "linux")]
mod sys {
    use std::io;
    use std::net::{Ipv4Addr, UdpSocket};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    fn address(to: Ipv4Addr, port: u16) -> libc::sockaddr_in {
        // SAFETY: all zeroes is a valid sockaddr_in.
        let mut a: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        a.sin_family = libc::AF_INET as libc::sa_family_t;
        a.sin_port = port.to_be();
        a.sin_addr.s_addr = u32::from_ne_bytes(to.octets());
        a
    }

    fn check(r: libc::c_int) -> io::Result<()> {
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn set(s: &OwnedFd, level: libc::c_int, name: libc::c_int, value: &[u8]) -> io::Result<()> {
        // SAFETY: value is readable for the length given.
        check(unsafe {
            libc::setsockopt(s.as_raw_fd(), level, name, value.as_ptr().cast(), value.len() as libc::socklen_t)
        })
    }

    fn socket(kind: libc::c_int, protocol: libc::c_int) -> io::Result<OwnedFd> {
        // SAFETY: socket returns a descriptor of our own, or fails.
        let fd = unsafe { libc::socket(libc::AF_INET, kind | libc::SOCK_CLOEXEC, protocol) };
        check(fd)?;
        // SAFETY: fd was just made and is owned by nothing else.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// The address of an interface that is up and takes multicast: Wi-Fi's
    /// if it has one. (Not the one towards the group: an isolated network
    /// may have no gateway, and then there is no route to it.)
    pub fn local() -> Option<Ipv4Addr> {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills list, to be freed below, or fails.
        if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
            return None;
        }
        let wanted = (libc::IFF_UP | libc::IFF_MULTICAST) as libc::c_uint;
        let mut found: Option<(bool, Ipv4Addr)> = None;
        let mut at = list;
        while !at.is_null() {
            // SAFETY: at is an entry of the list, which lives until freed.
            let i = unsafe { &*at };
            at = i.ifa_next;
            let up = i.ifa_flags & wanted == wanted && i.ifa_flags & libc::IFF_LOOPBACK as libc::c_uint == 0;
            // SAFETY: an address there has at least its family.
            if !up || i.ifa_addr.is_null() || libc::c_int::from(unsafe { (*i.ifa_addr).sa_family }) != libc::AF_INET {
                continue;
            }
            // SAFETY: an AF_INET address is a sockaddr_in.
            let a = unsafe { std::ptr::read_unaligned(i.ifa_addr.cast::<libc::sockaddr_in>()) };
            let a = Ipv4Addr::from(a.sin_addr.s_addr.to_ne_bytes());
            // SAFETY: ifa_name is a C string of the list's.
            let wifi = unsafe { std::ffi::CStr::from_ptr(i.ifa_name) }.to_bytes().starts_with(b"wlan");
            if found.is_none_or(|(w, _)| wifi && !w) {
                found = Some((wifi, a));
            }
        }
        // SAFETY: list came from getifaddrs and is not used after.
        unsafe { libc::freeifaddrs(list) };
        found.map(|(_, a)| a)
    }

    /// A socket on `port` that others may listen on too.
    pub fn bind(port: u16) -> io::Result<UdpSocket> {
        let s = socket(libc::SOCK_DGRAM, 0)?;
        set(&s, libc::SOL_SOCKET, libc::SO_REUSEADDR, &1i32.to_ne_bytes())?;
        let a = address(Ipv4Addr::UNSPECIFIED, port);
        // SAFETY: a is a sockaddr_in of the length given.
        check(unsafe {
            libc::bind(s.as_raw_fd(), (&raw const a).cast(), std::mem::size_of_val(&a) as libc::socklen_t)
        })?;
        Ok(UdpSocket::from(s))
    }

    /// Sends the IGMP reports (as root; without it, or on any failure, the
    /// listening goes on without them).
    pub fn report(local: Ipv4Addr) -> io::Result<()> {
        let s = socket(libc::SOCK_RAW, libc::IPPROTO_IGMP)?;
        // The router alert option: what watches for these looks for it.
        set(&s, libc::IPPROTO_IP, libc::IP_OPTIONS, &[148, 4, 0, 0])?;
        set(&s, libc::IPPROTO_IP, libc::IP_MULTICAST_TTL, &1i32.to_ne_bytes())?;
        set(&s, libc::IPPROTO_IP, libc::IP_MULTICAST_IF, &local.octets())?;
        for (m, to) in super::igmp_reports() {
            let a = address(to, 0);
            // SAFETY: m and a are readable for the lengths given.
            let n = unsafe {
                libc::sendto(
                    s.as_raw_fd(),
                    m.as_ptr().cast(),
                    m.len(),
                    0,
                    (&raw const a).cast(),
                    std::mem::size_of_val(&a) as libc::socklen_t,
                )
            };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod sys {
    use std::io;
    use std::net::{Ipv4Addr, UdpSocket};

    pub fn bind(port: u16) -> io::Result<UdpSocket> {
        UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
    }

    pub fn local() -> Option<Ipv4Addr> {
        None
    }

    /// The system sends its own.
    pub fn report(_local: Ipv4Addr) -> io::Result<()> {
        Ok(())
    }
}

/// Passes on the announcements arriving at `socket` until told to stop,
/// nobody takes them (then false), or none came for `renew`.
pub fn receive(socket: &UdpSocket, to: &SyncSender<(Announced, IpAddr)>, stop: &AtomicBool, renew: Duration) -> bool {
    if socket.set_read_timeout(Some(POLL)).is_err() {
        std::thread::sleep(POLL * 4);
        return true;
    }
    // One more than is taken, so that what is too long shows.
    let mut buf = vec![0u8; DATAGRAM_MAX + 1];
    let mut last = Instant::now();
    let mut reported: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) && last.elapsed() < renew {
        if reported.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
            reported = Some(Instant::now());
            if let Some(local) = local() {
                let _ = sys::report(local);
            }
        }
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Some(said) = parse(&buf[..n]) {
                    last = Instant::now();
                    if let Err(TrySendError::Disconnected(_)) = to.try_send((said, from.ip())) {
                        return false;
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            // Windows reports a datagram too long for the buffer as an error.
            Err(_) => std::thread::sleep(POLL / 10),
        }
    }
    true
}

/// Listens on a thread of its own, until `stop` is set or the receiver is
/// dropped. It keeps at it whatever fails: at boot, Wi-Fi is not up yet.
pub fn listen(stop: Arc<AtomicBool>) -> Receiver<(Announced, IpAddr)> {
    let (tx, rx) = mpsc::sync_channel(WAITING_MAX);
    std::thread::spawn(move || {
        let mut said: Option<String> = None;
        while !stop.load(Ordering::SeqCst) {
            let Some(local) = local() else {
                std::thread::sleep(POLL * 4);
                continue;
            };
            let socket = sys::bind(PORT).and_then(|s| s.join_multicast_v4(&GROUP, &local).map(|()| s));
            match socket {
                Ok(s) => {
                    if !receive(&s, &tx, &stop, RENEW_AFTER) {
                        return;
                    }
                }
                Err(e) => {
                    let e = e.to_string();
                    if said.as_ref() != Some(&e) {
                        eprintln!("looking for Cores: port {PORT}: {e}; trying again every second");
                        said = Some(e);
                    }
                    std::thread::sleep(POLL * 4);
                }
            }
        }
    });
    rx
}

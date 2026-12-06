//! Where the unit's time zone comes from (tools/launcher/TIME.md): the
//! zone picked in Settings, else one Nest left on the unit, else one an IP
//! geolocation service names, else none (UTC).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use nest_ui::clock::Zone;

use crate::zones;

/// The lookup service: plain HTTP, as TLS on the unit is untried.
const LOOKUP_HOST: &str = "ip-api.com";
const LOOKUP_PATH: &str = "/json?fields=timezone";
/// More than any reply the lookup gives; anything longer is not one.
const MAX_REPLY: u64 = 4096;
/// More than any TZif file; anything longer is not one.
const MAX_TZIF: u64 = 1 << 20;

/// Where a zone came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Manual,
    Unit,
    Network,
}

impl From {
    /// As state.json keeps it, and Settings shows it.
    pub fn key(self) -> &'static str {
        match self {
            From::Manual => "manual",
            From::Unit => "unit",
            From::Network => "network",
        }
    }

    pub fn parse(key: &str) -> Option<From> {
        [From::Manual, From::Unit, From::Network].into_iter().find(|f| f.key() == key)
    }
}

/// A zone and where it came from. A zone read from the unit may have a
/// rule and no name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: Option<String>,
    pub rule: String,
    pub from: From,
}

/// The zone in a TZif file such as `/etc/localtime`: the POSIX rule of its
/// footer, and its name when it is a link into a `zoneinfo` folder. None for
/// UTC.
pub fn from_localtime(path: &Path) -> Option<Found> {
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_TZIF + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_TZIF || !bytes.starts_with(b"TZif") || bytes.get(4).is_none_or(|&v| v < b'2') {
        return None;
    }
    let body = bytes.strip_suffix(b"\n")?;
    let start = body.iter().rposition(|&b| b == b'\n')? + 1;
    let rule = std::str::from_utf8(&body[start..]).ok()?;
    // UTC is what an image ships when nobody set a zone: not an answer, so
    // the lookup still runs.
    if Zone::parse(rule)? == Zone::utc() {
        return None;
    }
    let name = std::fs::read_link(path).ok().and_then(|target| {
        let target = target.to_string_lossy().into_owned();
        let name = &target[target.rfind("zoneinfo/")? + "zoneinfo/".len()..];
        zones::rule_of(name).map(|_| name.to_owned())
    });
    Some(Found { name, rule: rule.to_owned(), from: From::Unit })
}

/// The zone name in the lookup service's whole reply, if the reply is a
/// good one and the table knows the name.
pub fn lookup_reply(reply: &[u8]) -> Option<String> {
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&reply[..split]).ok()?;
    let mut status = head.lines().next()?.split(' ');
    if !status.next()?.starts_with("HTTP/1.") || status.next()? != "200" {
        return None;
    }
    let body: serde_json::Value = serde_json::from_slice(&reply[split + 4..]).ok()?;
    let name = body.get("timezone")?.as_str()?;
    zones::rule_of(name).map(|_| name.to_owned())
}

/// Asks the lookup service for the zone of the unit's public address.
pub fn lookup(timeout: Duration) -> Result<String, String> {
    let addr = (LOOKUP_HOST, 80)
        .to_socket_addrs()
        .map_err(|e| format!("{LOOKUP_HOST}: {e}"))?
        .next()
        .ok_or_else(|| format!("{LOOKUP_HOST}: no address"))?;
    let mut s = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("{LOOKUP_HOST}: {e}"))?;
    s.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    let request = format!("GET {LOOKUP_PATH} HTTP/1.0\r\nHost: {LOOKUP_HOST}\r\nConnection: close\r\n\r\n");
    s.write_all(request.as_bytes()).map_err(|e| format!("{LOOKUP_HOST}: {e}"))?;
    let mut reply = Vec::new();
    s.take(MAX_REPLY + 1).read_to_end(&mut reply).map_err(|e| format!("{LOOKUP_HOST}: {e}"))?;
    if reply.len() as u64 > MAX_REPLY {
        return Err(format!("{LOOKUP_HOST}: reply too long"));
    }
    lookup_reply(&reply).ok_or_else(|| format!("{LOOKUP_HOST}: no zone in the reply"))
}

/// The zone in use: the manual one if the table knows it, else the one
/// found if its rule is good, else none (UTC).
pub fn resolve(manual: Option<&str>, found: Option<&Found>) -> Option<Found> {
    if let Some(rule) = manual.and_then(zones::rule_of) {
        return Some(Found { name: manual.map(str::to_owned), rule: rule.to_owned(), from: From::Manual });
    }
    found.filter(|f| Zone::parse(&f.rule).is_some()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal TZif v2 file: header and empty bodies, then the footer.
    fn tzif_with_footer(rule: &str) -> Vec<u8> {
        let mut v = Vec::new();
        for _ in 0..2 {
            v.extend_from_slice(b"TZif2");
            v.extend_from_slice(&[0; 15]);
            v.extend_from_slice(&[0; 24]);
        }
        v.extend_from_slice(format!("\n{rule}\n").as_bytes());
        v
    }

    #[test]
    fn lookup_reply_rejects_bad_answers() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"timezone\":\"America/Chicago\"}";
        assert_eq!(lookup_reply(ok).as_deref(), Some("America/Chicago"));
        let bad: [&[u8]; 5] = [
            b"HTTP/1.1 500 Oops\r\n\r\n{\"timezone\":\"America/Chicago\"}",
            b"HTTP/1.1 200 OK\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n\r\n{\"timezone\":\"Mars/Base\"}",
            b"HTTP/1.1 200 OK\r\n\r\n{\"timezone\":\"../etc/passwd\"}",
            b"garbage",
        ];
        for b in bad {
            assert_eq!(lookup_reply(b), None, "{}", String::from_utf8_lossy(b));
        }
    }

    #[test]
    fn reads_the_rule_from_a_tzif_file() {
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), tzif_with_footer("CST6CDT,M3.2.0,M11.1.0")).unwrap();
        let got = from_localtime(f.path()).unwrap();
        assert_eq!((got.rule.as_str(), got.from, got.name), ("CST6CDT,M3.2.0,M11.1.0", From::Unit, None));
        std::fs::write(f.path(), tzif_with_footer("")).unwrap();
        assert_eq!(from_localtime(f.path()), None);
        std::fs::write(f.path(), b"not a tzif file\nCST6\n").unwrap();
        assert_eq!(from_localtime(f.path()), None);
        for utc in ["UTC0", "GMT0", "<+00>0"] {
            std::fs::write(f.path(), tzif_with_footer(utc)).unwrap();
            assert_eq!(from_localtime(f.path()), None, "{utc}: an image's default, not a zone picked");
        }
    }

    #[cfg(unix)]
    #[test]
    fn names_the_zone_a_localtime_link_points_at() {
        let dir = tempfile::tempdir().unwrap();
        let zone = dir.path().join("zoneinfo/America/Chicago");
        std::fs::create_dir_all(zone.parent().unwrap()).unwrap();
        std::fs::write(&zone, tzif_with_footer("CST6CDT,M3.2.0,M11.1.0")).unwrap();
        let link = dir.path().join("localtime");
        std::os::unix::fs::symlink(&zone, &link).unwrap();
        assert_eq!(from_localtime(&link).unwrap().name.as_deref(), Some("America/Chicago"));
    }

    #[test]
    fn resolve_never_waits_on_the_network() {
        let net =
            Found { name: Some("America/Chicago".into()), rule: "CST6CDT,M3.2.0,M11.1.0".into(), from: From::Network };
        let manual = resolve(Some("Asia/Tokyo"), Some(&net)).unwrap();
        assert_eq!((manual.from, manual.rule.as_str()), (From::Manual, "JST-9"));
        assert_eq!(resolve(Some("Mars/Base"), Some(&net)), Some(net.clone()));
        let broken = Found { rule: "nope".into(), ..net };
        assert_eq!(resolve(None, Some(&broken)), None);
        assert_eq!(resolve(None, None), None);
    }

    #[test]
    fn from_keys_round_trip() {
        for f in [From::Manual, From::Unit, From::Network] {
            assert_eq!(From::parse(f.key()), Some(f));
        }
        assert_eq!(From::parse("cloud"), None);
    }
}

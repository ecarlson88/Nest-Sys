//! A small HTTP/1.1 client for the check-in: plain HTTP on the local
//! network, one request a connection. Every
//! connection, read and write has a time limit, and every answer a size
//! limit, as anything on the network may be slow, gone or hostile.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const HEAD_MAX: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Could not connect, or the connection failed or timed out.
    Net(std::io::ErrorKind),
    /// The answer was not HTTP, or too large.
    Bad(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    /// A redirect's `Location`, as given.
    pub location: Option<String>,
    /// Each `Set-Cookie`'s `name=value`, without its attributes.
    pub cookies: Vec<String>,
    pub body: Vec<u8>,
}

/// One request: `GET` without a body, else the method given with `body`.
/// The `Host` line is `addr` unless `headers` gives one: a server found by
/// name needs its name there (a CDN answers an address with an error).
pub fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout: Duration,
    max: usize,
) -> Result<Response, Error> {
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| Error::Net(e.kind()))?;
    let _ = stream.set_nodelay(true);
    let left = || deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    stream.set_write_timeout(Some(left())).map_err(|e| Error::Net(e.kind()))?;
    let host =
        headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("host")).map_or(addr.to_string(), |(_, v)| v.to_string());
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nUser-Agent: Nest-Sys\r\n");
    for (k, v) in headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("host")) {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if method != "GET" || !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(|e| Error::Net(e.kind()))?;
    stream.write_all(body).map_err(|e| Error::Net(e.kind()))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        if Instant::now() >= deadline {
            return Err(Error::Net(std::io::ErrorKind::TimedOut));
        }
        stream.set_read_timeout(Some(left())).map_err(|e| Error::Net(e.kind()))?;
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > max + HEAD_MAX {
                    return Err(Error::Bad("answer too large"));
                }
                // With a length given, stop once it is all here: some servers
                // keep the connection open for a moment after.
                if let Some(done) = complete(&raw) {
                    raw.truncate(done);
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Net(e.kind())),
        }
    }
    parse(&raw, max)
}

/// The length of a whole response with a Content-Length, once it is all in `raw`.
fn complete(raw: &[u8]) -> Option<usize> {
    let end = find(raw, b"\r\n\r\n")? + 4;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let length: usize = header(head, "content-length")?.parse().ok()?;
    end.checked_add(length).filter(|all| raw.len() >= *all)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A header's value, its name in lower case.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// A whole response as read off the wire.
pub fn parse(raw: &[u8], max: usize) -> Result<Response, Error> {
    let end = find(raw, b"\r\n\r\n").ok_or(Error::Bad("no end of head"))?;
    if end > HEAD_MAX {
        return Err(Error::Bad("head too large"));
    }
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| Error::Bad("head not text"))?;
    let status_line = head.lines().next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    if !parts.next().unwrap_or("").starts_with("HTTP/1.") {
        return Err(Error::Bad("not HTTP"));
    }
    let status = parts.next().and_then(|s| s.parse().ok()).ok_or(Error::Bad("no status"))?;
    let rest = &raw[end + 4..];
    let chunked = header(head, "transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    let body = if chunked {
        dechunk(rest, max)?
    } else {
        match header(head, "content-length").and_then(|v| v.parse::<usize>().ok()) {
            Some(n) if n > max => return Err(Error::Bad("answer too large")),
            Some(n) if rest.len() < n => return Err(Error::Bad("answer cut short")),
            Some(n) => rest[..n].to_vec(),
            None if rest.len() > max => return Err(Error::Bad("answer too large")),
            None => rest.to_vec(),
        }
    };
    let content_type = header(head, "content-type").unwrap_or("").to_ascii_lowercase();
    let location = header(head, "location").map(String::from);
    let set = head.lines().skip(1).filter_map(|l| l.split_once(':'));
    let cookies = set
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("set-cookie"))
        .map(|(_, v)| v.split(';').next().unwrap_or("").trim().to_string())
        .collect();
    Ok(Response { status, content_type, location, cookies, body })
}

fn dechunk(mut rest: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    loop {
        let line_end = find(rest, b"\r\n").ok_or(Error::Bad("chunk cut short"))?;
        let line = std::str::from_utf8(&rest[..line_end]).map_err(|_| Error::Bad("chunk size"))?;
        let size_text = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| Error::Bad("chunk size"))?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Ok(body);
        }
        if size > max - body.len() {
            return Err(Error::Bad("answer too large"));
        }
        if rest.len() < size + 2 {
            return Err(Error::Bad("chunk cut short"));
        }
        body.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_plain_answer() {
        let r = parse(b"HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: 5\r\n\r\nhello", 100).unwrap();
        assert_eq!((r.status, r.content_type.as_str(), r.body.as_slice()), (200, "text/xml", &b"hello"[..]));
    }

    #[test]
    fn reads_a_chunked_answer() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhel\r\n2;x=y\r\nlo\r\n0\r\n\r\n";
        assert_eq!(parse(raw, 100).unwrap().body, b"hello");
    }

    #[test]
    fn refuses_what_is_too_large_or_short_or_not_http() {
        assert!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\nx", 100).is_err());
        assert!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nxy", 100).is_err());
        assert!(parse(b"SSH-2.0\r\n\r\n", 100).is_err());
        assert!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nfff\r\nxx", 100).is_err());
        assert!(parse(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", 100).is_err());
        assert!(parse(b"", 100).is_err());
    }

    #[test]
    fn talks_to_a_server_and_times_out_on_a_silent_one() {
        use std::net::TcpListener;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            // First: answers. Second: says nothing.
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 1024];
            let _ = s.read(&mut b);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            let (_s2, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_secs(2));
        });
        let r = request(addr, "GET", "/", &[], b"", Duration::from_secs(2), 100).unwrap();
        assert_eq!(r.body, b"ok");
        let t = Instant::now();
        let e = request(addr, "GET", "/", &[], b"", Duration::from_millis(300), 100);
        assert!(matches!(e, Err(Error::Net(_))));
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}

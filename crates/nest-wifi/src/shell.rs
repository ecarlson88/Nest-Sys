//! Commands on the unit's USB root shell (unfr0zen's `--usb-shell`: init
//! runs `/bin/sh -l` on the gadget's serial port, no login).
//!
//! The shell echoes what is typed, with a prompt, and may redraw a long line
//! with cursor codes, so its output is found by markers: each command is
//! sent as
//!
//! ```sh
//! printf '\n__NW_%s_%s__\n' S 7; (COMMAND) 2>&1; printf '\n__NW_%s_%s_%s__\n' E 7 $?
//! ```
//!
//! and what the shell prints between `__NW_S_7__` and `__NW_E_7_<status>__`
//! is the command's output. The markers are put together by printf, so they
//! never appear as such in the echo of the line typed.

use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// The most output kept from one command.
pub const OUTPUT_MAX: usize = 256 * 1024;
/// Longest line typed at once: BusyBox's line editor keeps 1024 by default.
pub const LINE_MAX: usize = 900;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// No end marker within the time given.
    Timeout {
        command: String,
        partial: String,
    },
    TooLong(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "the serial port: {e}"),
            Error::Timeout { command, partial } => {
                write!(f, "the unit did not finish `{command}` in time")?;
                if !partial.trim().is_empty() {
                    write!(f, " (it said: {})", partial.trim())?;
                }
                Ok(())
            }
            Error::TooLong(n) => write!(f, "a command of {n} characters is too long to type"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub text: String,
    pub status: i32,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.status == 0
    }
}

/// A shell at the other end of `link`, which reads with a short timeout
/// (a read that times out returns `TimedOut` or `WouldBlock`).
pub struct Shell<L: Read + Write> {
    link: L,
    next: u64,
    buf: Vec<u8>,
}

/// Drops terminal codes (ESC [ ... letter) and carriage returns.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if n.is_ascii_alphabetic() || n == '~' {
                            break;
                        }
                    }
                }
            }
            '\r' | '\x07' => {}
            c => out.push(c),
        }
    }
    out
}

impl<L: Read + Write> Shell<L> {
    pub fn new(link: L) -> Shell<L> {
        Shell { link, next: 1, buf: Vec::new() }
    }

    /// Gets the shell to a fresh prompt: anything half typed is cancelled.
    pub fn wake(&mut self, timeout: Duration) -> Result<(), Error> {
        self.link.write_all(b"\x03\n")?;
        self.link.flush()?;
        std::thread::sleep(Duration::from_millis(200));
        self.drain();
        // A command that answers proves the shell is there.
        self.run("true", timeout).map(|_| ())
    }

    fn drain(&mut self) {
        let mut chunk = [0u8; 4096];
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            match self.link.read(&mut chunk) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        self.buf.clear();
    }

    /// Runs `command` (one line of sh), its stdout and stderr together.
    pub fn run(&mut self, command: &str, timeout: Duration) -> Result<Output, Error> {
        let n = self.next;
        self.next += 1;
        let line =
            format!("printf '\\n__NW_%s_%s__\\n' S {n}; ({command}) 2>&1; printf '\\n__NW_%s_%s_%s__\\n' E {n} $?\n");
        if line.len() > LINE_MAX {
            return Err(Error::TooLong(line.len()));
        }
        self.link.write_all(line.as_bytes())?;
        self.link.flush()?;
        let start = format!("__NW_S_{n}__");
        let end = format!("__NW_E_{n}_");
        let deadline = Instant::now() + timeout;
        let mut chunk = [0u8; 4096];
        loop {
            let text = clean(&String::from_utf8_lossy(&self.buf));
            if let Some(out) = parse(&text, &start, &end) {
                self.buf.clear();
                return Ok(out);
            }
            if Instant::now() >= deadline {
                let _ = self.link.write_all(b"\x03\n");
                let partial = text.rsplit(&start).next().unwrap_or("").to_string();
                self.buf.clear();
                return Err(Error::Timeout { command: command.chars().take(60).collect(), partial });
            }
            match self.link.read(&mut chunk) {
                Ok(0) => std::thread::sleep(Duration::from_millis(20)),
                Ok(got) => {
                    self.buf.extend_from_slice(&chunk[..got]);
                    if self.buf.len() > OUTPUT_MAX + LINE_MAX * 2 {
                        let cut = self.buf.len() - OUTPUT_MAX;
                        self.buf.drain(..cut);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// The output between the start marker (a line of its own) and the end
/// marker followed by digits, if both are there.
fn parse(text: &str, start: &str, end: &str) -> Option<Output> {
    let mut from = 0;
    let body_at = loop {
        let at = from + text[from..].find(start)?;
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let after = at + start.len();
        let line_end = text[after..].find('\n').map_or(text.len(), |i| after + i);
        // printf's line holds the marker alone; the echo has it nowhere.
        if text[line_start..at].trim().is_empty() && text[after..line_end].trim().is_empty() {
            break (line_end + 1).min(text.len());
        }
        from = after;
    };
    let rest = &text[body_at..];
    let mut search = 0;
    while let Some(i) = rest[search..].find(end) {
        let at = search + i;
        let digits: String = rest[at + end.len()..].chars().take_while(|c| c.is_ascii_digit()).collect();
        let closes = rest[at + end.len() + digits.len()..].starts_with("__");
        if !digits.is_empty() && closes {
            // Trailing newlines dropped, as $(...) does: printf put one there.
            let mut text = rest[..at].trim_end_matches('\n').to_string();
            text.truncate(OUTPUT_MAX);
            return Some(Output { text, status: digits.parse().unwrap_or(-1) });
        }
        search = at + end.len();
    }
    None
}

/// `printf` lines that write `bytes` to `path`, every byte as an octal
/// escape, so that no byte of a name or password is ever read by the shell
/// as anything but itself. More than one line when it is long.
pub fn write_file_lines(bytes: &[u8], path: &str) -> Vec<String> {
    // 4 characters a byte, inside the run markers, under LINE_MAX.
    const PER_LINE: usize = 160;
    let mut lines = Vec::new();
    for (i, part) in bytes.chunks(PER_LINE).enumerate() {
        let escaped: String = part.iter().map(|b| format!("\\{b:03o}")).collect();
        let redirect = if i == 0 { ">" } else { ">>" };
        lines.push(format!("printf '{escaped}' {redirect} '{path}'"));
    }
    if lines.is_empty() {
        lines.push(format!(": > '{path}'"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_output_between_markers_in_an_echoing_shell() {
        let typed = "printf '\\n__NW_%s_%s__\\n' S 3; (ls) 2>&1; printf '\\n__NW_%s_%s_%s__\\n' E 3 $?";
        let screen = format!("# {typed}\r\n\r\n__NW_S_3__\r\na\r\nb\r\n\r\n__NW_E_3_0__\r\n# ");
        let out = parse(&clean(&screen), "__NW_S_3__", "__NW_E_3_").unwrap();
        assert_eq!(out, Output { text: "a\nb".into(), status: 0 });
    }

    #[test]
    fn output_without_a_newline_and_a_failure() {
        let screen = "\n__NW_S_4__\nno newline\n__NW_E_4_127__\n";
        assert_eq!(parse(screen, "__NW_S_4__", "__NW_E_4_"), Some(Output { text: "no newline".into(), status: 127 }));
        assert_eq!(parse("\n__NW_S_4__\nhalf", "__NW_S_4__", "__NW_E_4_"), None);
        assert_eq!(parse("\n__NW_S_4__\nx\n__NW_E_4_", "__NW_S_4__", "__NW_E_4_"), None, "status not yet in");
    }

    #[test]
    fn terminal_codes_are_dropped() {
        assert_eq!(clean("a\x1b[2K\x1b[1;5Hb\r\nc\x07"), "ab\nc");
    }

    #[test]
    fn escapes_every_byte() {
        let lines = write_file_lines(b"a'\\\n", "/x");
        assert_eq!(lines, [r"printf '\141\047\134\012' > '/x'"]);
        assert_eq!(write_file_lines(&[b'z'; 900], "/x").len(), 6);
        for line in write_file_lines(&[0xff; 500], "/var/lib/connman/.nestsys-wifi.tmp") {
            // With the markers run() adds around it.
            assert!(line.len() + 120 < LINE_MAX, "{}", line.len());
        }
    }
}

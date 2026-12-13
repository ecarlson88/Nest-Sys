//! nest-wifi against a real shell standing in for the unit's USB console:
//! `sh` on pipes, with what is typed echoed back after a prompt as a
//! terminal would, fake `ip` and `connmanctl` on its PATH, and connman's
//! folder under a temporary root.

use nest_wifi::config::Network;
use nest_wifi::shell::Shell;
use nest_wifi::unit::{self, Unit};
use std::io::{ErrorKind, Read, Write};
use std::net::Ipv4Addr;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct FakeConsole {
    _child: Child,
    stdin: ChildStdin,
    from_shell: Receiver<Vec<u8>>,
    echo: Sender<Vec<u8>>,
    pending: Vec<u8>,
    /// Everything that crossed the "cable", both ways.
    transcript: Arc<Mutex<Vec<u8>>>,
}

impl FakeConsole {
    fn start(path_dir: &std::path::Path) -> FakeConsole {
        let path = format!("{}:{}", path_dir.display(), std::env::var("PATH").unwrap_or_default());
        let mut child = Command::new("sh")
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (tx, from_shell) = channel();
        let echo = tx.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut b) {
                if n == 0 || tx.send(b[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        FakeConsole { _child: child, stdin, from_shell, echo, pending: Vec::new(), transcript: Arc::default() }
    }
}

impl Read for FakeConsole {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pending.is_empty() {
            match self.from_shell.recv_timeout(Duration::from_millis(50)) {
                Ok(b) => self.pending = b,
                Err(_) => return Err(ErrorKind::TimedOut.into()),
            }
        }
        let n = buf.len().min(self.pending.len());
        buf[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        self.transcript.lock().unwrap().extend_from_slice(&buf[..n]);
        Ok(n)
    }
}

impl Write for FakeConsole {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.transcript.lock().unwrap().extend_from_slice(buf);
        // A terminal echoes what is typed, after a prompt; ^C is shown as ^C.
        let shown: Vec<u8> = buf.iter().flat_map(|&b| if b == 3 { b"^C".to_vec() } else { vec![b] }).collect();
        let _ = self.echo.send([b"# ".as_slice(), &shown].concat());
        let typed: Vec<u8> = buf.iter().copied().filter(|&b| b != 3).collect();
        self.stdin.write_all(&typed)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdin.flush()
    }
}

struct Setup {
    unit: Unit<FakeConsole>,
    root: tempfile::TempDir,
    _bin: tempfile::TempDir,
    transcript: Arc<Mutex<Vec<u8>>>,
}

/// With `address`, the fake `ip` reports it once connmanctl was asked to
/// enable Wi-Fi; without, wlan0 never gets one.
fn setup(address: Option<&str>) -> Setup {
    let root = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let flag = root.path().join("enabled");
    let write_tool = |name: &str, body: String| {
        let p = bin.path().join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    write_tool(
        "connmanctl",
        format!(
            "case \"$1\" in enable) touch '{}';; services) echo '*AO Home   wifi_1_486f6d65_managed_psk'; echo '    Cafe      wifi_1_43616665_managed_none';; esac",
            flag.display()
        ),
    );
    let ip = match address {
        Some(a) => format!("[ -f '{}' ] && echo '3: wlan0    inet {a}/24 brd x scope global wlan0'", flag.display()),
        None => "echo '3: wlan0: <NO-CARRIER>'".into(),
    };
    write_tool("ip", ip);
    let console = FakeConsole::start(bin.path());
    let transcript = Arc::clone(&console.transcript);
    let mut unit = Unit { shell: Shell::new(console), root: root.path().display().to_string() };
    unit.shell.wake(Duration::from_secs(5)).unwrap();
    Setup { unit, root, _bin: bin, transcript }
}

fn home() -> Network {
    Network {
        ssid: b"Home 'n' \"Away\" $HOME".to_vec(),
        passphrase: Some(r"p@ss\word $(reboot) `x` 'q'".into()),
        hidden: false,
    }
}

fn saved(s: &Setup) -> std::path::PathBuf {
    s.root.path().join("var/lib/connman/nestsys-wifi.config")
}

#[test]
fn runs_commands_through_the_echo() {
    let mut s = setup(None);
    let o = s.unit.shell.run("echo hello; echo there", Duration::from_secs(5)).unwrap();
    assert_eq!((o.text.as_str(), o.status), ("hello\nthere", 0));
    let o = s.unit.shell.run("printf 'no newline'; exit 3", Duration::from_secs(5)).unwrap();
    assert_eq!((o.text.as_str(), o.status), ("no newline", 3));
    let o = s.unit.shell.run("echo after", Duration::from_secs(5)).unwrap();
    assert_eq!(o.text, "after", "an exit in a command leaves the shell");
}

#[test]
fn joins_writing_the_file_byte_for_byte() {
    let mut s = setup(Some("192.168.1.37"));
    let ip = s.unit.join(&home(), Duration::from_secs(10), |_| {}).unwrap();
    assert_eq!(ip, Ipv4Addr::new(192, 168, 1, 37));
    assert_eq!(std::fs::read_to_string(saved(&s)).unwrap(), home().file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(saved(&s)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(!s.root.path().join("var/lib/connman/.nestsys-wifi.tmp").exists());
    let crossed = String::from_utf8_lossy(&s.transcript.lock().unwrap()).into_owned();
    assert!(!crossed.contains("p@ss"), "the password crosses only as octal escapes");
}

#[test]
fn no_address_is_an_error_but_the_network_stays_saved() {
    let mut s = setup(None);
    let e = s.unit.join(&home(), Duration::from_secs(3), |_| {}).unwrap_err();
    assert!(e.contains("no address"), "{e}");
    assert!(saved(&s).exists());
    assert!(s.unit.forget().unwrap());
    assert!(!saved(&s).exists());
    assert!(!s.unit.forget().unwrap());
}

#[test]
fn status_shows_nests_networks_but_never_their_passwords() {
    let mut s = setup(Some("10.0.0.5"));
    let dir = s.root.path().join("var/lib/connman");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nest.config"), "[service_x]\nType = wifi\nSSID = 4f6c64\nPassphrase = topsecret99\n")
        .unwrap();
    let st = s.unit.status().unwrap();
    assert_eq!(st.nest_networks, [("Old".to_string(), true)]);
    assert!(!st.ours);
    assert!(st.tools.contains(&"connmanctl".to_string()));
    let crossed = String::from_utf8_lossy(&s.transcript.lock().unwrap()).into_owned();
    assert!(!crossed.contains("topsecret"));
}

#[test]
fn scans_with_connmanctl() {
    let mut s = setup(None);
    assert_eq!(s.unit.scan().unwrap(), ["Home", "Cafe"]);
}

#[test]
fn the_paste_in_script_writes_the_same_file() {
    let root = tempfile::tempdir().unwrap();
    let script = unit::script(&home()).replace("/var/lib/connman", &root.path().join("c").display().to_string());
    // Without the waiting and the tools, which the unit has.
    let script: String = script.lines().take_while(|l| !l.starts_with("connmanctl")).collect::<Vec<_>>().join("\n");
    let ok = Command::new("sh").arg("-c").arg(&script).status().unwrap();
    assert!(ok.success());
    assert_eq!(std::fs::read_to_string(root.path().join("c/nestsys-wifi.config")).unwrap(), home().file());
}

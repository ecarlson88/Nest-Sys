//! The connman provisioning file that puts the unit on a network.
//!
//! connman reads every `*.config` in its storage folder, `/var/lib/connman`,
//! and joins the networks they describe (tools/launcher/HARDWARE.md: Nest's
//! own `nest.config` there has the same keys). This file is ours alone:
//! Nest's is never touched, and `forget` takes ours away again.
//!
//! ```text
//! [service_nestsys_wifi]
//! Type = wifi
//! SSID = 486f6d65      (the name in hex: any bytes, spaces and all)
//! Security = psk
//! Passphrase = ...
//! ```
//!
//! connman reads values with GLib's key file reader, which turns `\\` into
//! `\` and strips leading spaces; the passphrase is escaped for it.

pub const DIR: &str = "/var/lib/connman";
pub const FILE: &str = "nestsys-wifi.config";
/// Written first, then renamed: connman never sees half a file.
pub const TEMP: &str = ".nestsys-wifi.tmp";
/// Nest's own file, read only to report what it holds.
pub const NEST_FILE: &str = "nest.config";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub ssid: Vec<u8>,
    /// None: an open network.
    pub passphrase: Option<String>,
    /// The network does not announce its name.
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoName,
    NameTooLong,
    PasswordLength,
    PasswordCharacters,
    PasswordSpaces,
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Invalid::NoName => "the network's name is empty",
            Invalid::NameTooLong => "a network's name is at most 32 bytes",
            Invalid::PasswordLength => "a WPA password has 8 to 63 characters (or is 64 hex digits)",
            Invalid::PasswordCharacters => "a WPA password has only printable ASCII characters",
            Invalid::PasswordSpaces => {
                "this tool can't write a password that starts or ends with a space (connman would drop it)"
            }
        })
    }
}

impl Network {
    pub fn check(&self) -> Result<(), Invalid> {
        if self.ssid.is_empty() {
            return Err(Invalid::NoName);
        }
        if self.ssid.len() > 32 {
            return Err(Invalid::NameTooLong);
        }
        if let Some(p) = &self.passphrase {
            if !p.bytes().all(|b| (0x20..0x7f).contains(&b)) {
                return Err(Invalid::PasswordCharacters);
            }
            let hex_key = p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit());
            if !(8..=63).contains(&p.len()) && !hex_key {
                return Err(Invalid::PasswordLength);
            }
            if p.starts_with(' ') || p.ends_with(' ') {
                return Err(Invalid::PasswordSpaces);
            }
        }
        Ok(())
    }

    /// The file's text. Call `check` first.
    pub fn file(&self) -> String {
        let mut s = String::from("# Written by nest-wifi (Nest-Sys). Remove it with: nest-wifi forget\n");
        s.push_str("[service_nestsys_wifi]\nType = wifi\n");
        s.push_str(&format!("SSID = {}\n", hex(&self.ssid)));
        match &self.passphrase {
            Some(p) => {
                s.push_str("Security = psk\n");
                s.push_str(&format!("Passphrase = {}\n", p.replace('\\', "\\\\")));
            }
            None => s.push_str("Security = none\n"),
        }
        if self.hidden {
            s.push_str("Hidden = true\n");
        }
        s
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A hex SSID back to text, for showing; None if it is not hex.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let t = text.trim();
    if !t.len().is_multiple_of(2) || t.is_empty() {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(t.get(i..i + 2)?, 16).ok()).collect()
}

/// A provisioning file's networks, as (name, has a passphrase): what
/// `status` shows of Nest's file, never the passphrase itself.
pub fn networks(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut current: Option<(String, bool)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            out.extend(current.take());
            // Only services are networks; [global] names the file.
            current = line.starts_with("[service").then(|| (String::new(), false));
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let Some(c) = current.as_mut() else { continue };
        match k {
            "SSID" => c.0 = unhex(v).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_else(|| v.into()),
            "Name" if c.0.is_empty() => c.0 = v.into(),
            "Passphrase" => c.1 = !v.is_empty(),
            _ => {}
        }
    }
    out.extend(current);
    out.retain(|(name, _)| !name.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ssid: &str, pass: Option<&str>) -> Network {
        Network { ssid: ssid.as_bytes().to_vec(), passphrase: pass.map(String::from), hidden: false }
    }

    #[test]
    fn writes_a_wpa_network() {
        let n = net("Home 5G", Some(r"pa\ss#word"));
        assert_eq!(n.check(), Ok(()));
        assert_eq!(
            n.file(),
            "# Written by nest-wifi (Nest-Sys). Remove it with: nest-wifi forget\n[service_nestsys_wifi]\nType = wifi\nSSID = 486f6d65203547\nSecurity = psk\nPassphrase = pa\\\\ss#word\nHidden = true\n"
                .replace("Hidden = true\n", "")
        );
    }

    #[test]
    fn writes_open_and_hidden() {
        let n = Network { hidden: true, ..net("cafe", None) };
        assert!(n.file().ends_with("Security = none\nHidden = true\n"));
    }

    #[test]
    fn refuses_what_wpa_or_connman_would() {
        assert_eq!(net("", None).check(), Err(Invalid::NoName));
        assert_eq!(net(&"x".repeat(33), None).check(), Err(Invalid::NameTooLong));
        assert_eq!(net("a", Some("short")).check(), Err(Invalid::PasswordLength));
        assert_eq!(net("a", Some(&"x".repeat(64))).check(), Err(Invalid::PasswordLength));
        assert_eq!(net("a", Some(&"ab".repeat(32))).check(), Ok(()), "a 64-digit hex key");
        assert_eq!(net("a", Some("pässwort123")).check(), Err(Invalid::PasswordCharacters));
        assert_eq!(net("a", Some("line\nbreak!")).check(), Err(Invalid::PasswordCharacters));
        assert_eq!(net("a", Some(" leading1")).check(), Err(Invalid::PasswordSpaces));
        assert_eq!(net("a", Some("inner space ok")).check(), Ok(()));
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(unhex(&hex(b"Caf\xc3\xa9 \x00")).unwrap(), b"Caf\xc3\xa9 \x00");
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("abc"), None);
    }

    #[test]
    fn reads_nests_file_without_its_passwords() {
        let text = "[global]\nName = Nest\n[service_home]\nType = wifi\nSecurity = psk\nSSID = 486f6d65\nPassphrase = secret\n[service_guest]\nType=wifi\nName=Guest\n";
        assert_eq!(networks(text), [("Home".into(), true), ("Guest".into(), false)]);
    }
}

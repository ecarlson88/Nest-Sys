//! Wi-Fi for the Settings page (tools/launcher/WIFI.md): the networks the
//! launcher saved, kept as connman provisioning sections in a file of its
//! own, and the networks nearby as the page lists them.
//!
//! connman joins a saved network by itself when it is in range. Nest's own
//! `nest.config` is read, never written.

use std::path::Path;

/// Where connman keeps its provisioning files.
pub const CONNMAN_DIR: &str = "/var/lib/connman";
/// The launcher's file there.
pub const OUR_FILE: &str = "nest-sys.config";
/// Nest's file there, read only.
pub const NEST_FILE: &str = "nest.config";

/// A network's security, as far as the page allows it: hidden, enterprise
/// and WEP networks are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Security {
    Open,
    Psk,
    Sae,
}

impl Security {
    /// connman's name for it; `None` for one the page leaves out.
    pub fn from_connman(s: &str) -> Option<Security> {
        match s {
            "none" => Some(Security::Open),
            "psk" => Some(Security::Psk),
            "sae" => Some(Security::Sae),
            _ => None,
        }
    }

    pub fn as_connman(self) -> &'static str {
        match self {
            Security::Open => "none",
            Security::Psk => "psk",
            Security::Sae => "sae",
        }
    }

    /// The shortest password it takes.
    pub fn min_password(self) -> usize {
        match self {
            Security::Open => 0,
            Security::Psk | Security::Sae => 8,
        }
    }
}

/// A saved network.
#[derive(Clone, PartialEq, Eq)]
pub struct Saved {
    pub ssid: Vec<u8>,
    pub security: Security,
    pub passphrase: Option<String>,
    /// Saved by Nest, in `nest.config`.
    pub from_nest: bool,
}

/// Without the password, so that it can be logged.
impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saved")
            .field("ssid", &String::from_utf8_lossy(&self.ssid))
            .field("security", &self.security)
            .field("passphrase", &self.passphrase.as_ref().map(|_| "…"))
            .field("from_nest", &self.from_nest)
            .finish()
    }
}

/// A saved-network file: the sections it understands and, as they were,
/// the ones it does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedFile {
    sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq)]
enum Section {
    /// A network, and its text as read (`None` once written by us).
    Ours(Saved, Option<String>),
    /// Anything else, as read.
    Other(String),
}

impl SavedFile {
    /// Reads a file's text. Nothing in it is an error: what is not a
    /// network the page allows is kept as text.
    pub fn parse(text: &str) -> SavedFile {
        let mut sections = Vec::new();
        let mut current = String::new();
        for line in text.split_inclusive('\n') {
            if line.starts_with('[') && !current.is_empty() {
                sections.push(Section::read(std::mem::take(&mut current)));
            }
            current.push_str(line);
        }
        if !current.is_empty() {
            sections.push(Section::read(current));
        }
        SavedFile { sections }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for section in &self.sections {
            match section {
                Section::Ours(_, Some(raw)) | Section::Other(raw) => out.push_str(raw),
                Section::Ours(s, None) => {
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
                    }
                    out.push_str(&write_section(s));
                }
            }
        }
        out
    }

    pub fn networks(&self) -> Vec<Saved> {
        self.sections
            .iter()
            .filter_map(|s| match s {
                Section::Ours(saved, _) => Some(saved.clone()),
                Section::Other(_) => None,
            })
            .collect()
    }

    /// Saves `s`, in place of any network with the same name.
    pub fn put(&mut self, s: Saved) {
        let s = Saved { from_nest: false, ..s };
        match self.sections.iter_mut().find(|x| matches!(x, Section::Ours(o, _) if o.ssid == s.ssid)) {
            Some(x) => *x = Section::Ours(s, None),
            None => self.sections.push(Section::Ours(s, None)),
        }
    }

    pub fn remove(&mut self, ssid: &[u8]) -> Option<Saved> {
        let at = self.sections.iter().position(|x| matches!(x, Section::Ours(o, _) if o.ssid == ssid))?;
        match self.sections.remove(at) {
            Section::Ours(saved, _) => Some(saved),
            Section::Other(_) => None,
        }
    }
}

impl Section {
    fn read(raw: String) -> Section {
        match Section::network(&raw) {
            Some(saved) => Section::Ours(saved, Some(raw)),
            None => Section::Other(raw),
        }
    }

    /// The network a `[service_*]` section of `Type = wifi` describes, if
    /// the page allows it.
    fn network(raw: &str) -> Option<Saved> {
        let mut lines = raw.lines();
        let header = lines.next()?.trim();
        if !(header.starts_with("[service_") && header.ends_with(']')) {
            return None;
        }
        let (mut kind, mut ssid, mut security, mut passphrase) = (None, None, None, None);
        for line in lines {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = unescape(value.trim_start_matches([' ', '\t']).trim_end_matches([' ', '\t', '\r']));
            match key.trim() {
                "Type" => kind = Some(value),
                "SSID" => ssid = from_hex(&value),
                "Security" => security = Security::from_connman(&value),
                "Passphrase" => passphrase = Some(value),
                _ => {}
            }
        }
        let (ssid, security) = (ssid.filter(|s| !s.is_empty())?, security?);
        if kind.as_deref() != Some("wifi") || (security != Security::Open && passphrase.is_none()) {
            return None;
        }
        let passphrase = if security == Security::Open { None } else { passphrase };
        Some(Saved { ssid, security, passphrase, from_nest: false })
    }
}

fn write_section(s: &Saved) -> String {
    let hex = to_hex(&s.ssid);
    let mut out = format!("[service_ns_{hex}]\nType = wifi\nSSID = {hex}\nSecurity = {}\n", s.security.as_connman());
    if let Some(p) = s.passphrase.as_deref().filter(|_| s.security != Security::Open) {
        out.push_str(&format!("Passphrase = {}\n", escape(p)));
    }
    out
}

/// A value as GLib's key files write it, which is how connman reads it:
/// spaces at either end would otherwise be dropped.
fn escape(value: &str) -> String {
    let n = value.chars().count();
    let lead = value.chars().take_while(|&c| c == ' ').count();
    let trail = if lead == n { 0 } else { value.chars().rev().take_while(|&c| c == ' ').count() };
    let mut out = String::new();
    for (i, c) in value.chars().enumerate() {
        match c {
            ' ' if i < lead || i >= n - trail => out.push_str("\\s"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// A password, kept out of logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// The network the unit is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Current {
    pub ssid: Vec<u8>,
    pub name: String,
    pub address: Option<String>,
}

/// Why a join did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinError {
    WrongPassword,
    OutOfRange,
    Cancelled,
    Other(String),
}

impl JoinError {
    /// As the page says it.
    pub fn text(&self) -> &str {
        match self {
            JoinError::WrongPassword => "Wrong password",
            JoinError::OutOfRange => "Out of range",
            JoinError::Cancelled => "Cancelled",
            JoinError::Other(_) => "Could not join",
        }
    }
}

/// What the page asks of the Wi-Fi worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Look for networks; answered by Nearby and Current.
    Scan,
    /// Join `network` now. `new`: save it first, and take it out again if
    /// the join does not work.
    Join {
        network: Saved,
        new: bool,
    },
    /// Stop the join under way.
    Cancel,
    Forget(Vec<u8>),
}

/// What the Wi-Fi worker tells the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    Nearby(Vec<Network>),
    /// Every saved network: ours, then Nest's.
    Saved(Vec<Saved>),
    Current(Option<Current>),
    Joined(Result<Current, JoinError>),
}

/// A network nearby, as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub ssid: Vec<u8>,
    pub name: String,
    pub security: Security,
    /// 0 to 100.
    pub strength: u8,
    pub saved: bool,
    pub connected: bool,
}

/// What a scan found, as the page lists it: each name and security once,
/// at its strongest, hidden networks left out, marked when saved; the
/// network the unit is on first, then the strongest.
pub fn nearby(found: Vec<Network>, saved: &[Saved]) -> Vec<Network> {
    let mut list: Vec<Network> = Vec::new();
    for n in found.into_iter().filter(|n| !n.ssid.is_empty()) {
        match list.iter_mut().find(|x| x.ssid == n.ssid && x.security == n.security) {
            Some(x) => {
                x.strength = x.strength.max(n.strength);
                x.connected |= n.connected;
            }
            None => list.push(n),
        }
    }
    for n in &mut list {
        n.saved = saved.iter().any(|s| s.ssid == n.ssid && s.security == n.security);
    }
    list.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.strength.cmp(&a.strength)).then(a.name.cmp(&b.name)));
    list
}

/// Our file (empty when missing) and the networks Nest saved.
pub fn read_saved(dir: &Path) -> (SavedFile, Vec<Saved>) {
    let read = |name: &str| SavedFile::parse(&std::fs::read_to_string(dir.join(name)).unwrap_or_default());
    let nest = read(NEST_FILE).networks().into_iter().map(|s| Saved { from_nest: true, ..s }).collect();
    (read(OUR_FILE), nest)
}

/// Writes our file whole, readable by root only, so that connman never
/// reads half of one.
pub fn write_saved(dir: &Path, file: &SavedFile) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = dir.join(format!("{OUR_FILE}.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut f = options.open(&tmp)?;
    f.write_all(file.render().as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, dir.join(OUR_FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(ssid: &[u8], security: Security, passphrase: Option<&str>) -> Saved {
        Saved { ssid: ssid.to_vec(), security, passphrase: passphrase.map(Into::into), from_nest: false }
    }

    #[test]
    fn a_saved_network_round_trips() {
        let mut f = SavedFile::parse("");
        f.put(saved(b"Venue", Security::Psk, Some("c0ffee12")));
        let text = f.render();
        assert!(text.contains("[service_ns_56656e7565]"), "{text}");
        assert!(text.contains("Type = wifi"), "{text}");
        assert!(text.contains("SSID = 56656e7565"), "{text}");
        assert!(text.contains("Security = psk"), "{text}");
        assert_eq!(SavedFile::parse(&text).networks(), [saved(b"Venue", Security::Psk, Some("c0ffee12"))]);
    }

    #[test]
    fn passphrases_survive_any_printable_ascii() {
        let all: String = (0x20u8..=0x7e).map(char::from).collect();
        for p in ["a=b#c;d[e]", "  spaced  ", "\"quoted\"", "back\\slash\\s", " ", all.as_str()] {
            let mut f = SavedFile::parse("");
            f.put(saved(b"x", Security::Psk, Some(p)));
            let text = f.render();
            assert_eq!(SavedFile::parse(&text).networks()[0].passphrase.as_deref(), Some(p), "{text}");
        }
    }

    #[test]
    fn values_are_escaped_as_connman_reads_them() {
        let mut f = SavedFile::parse("");
        f.put(saved(b"x", Security::Psk, Some(" a\\b ")));
        assert!(f.render().contains("Passphrase = \\sa\\\\b\\s\n"), "{}", f.render());
    }

    #[test]
    fn sections_it_cannot_read_are_kept() {
        let text = "# by hand\n[global]\nName = x\n\n[service_odd]\nType = ethernet\n";
        let mut f = SavedFile::parse(text);
        assert!(f.networks().is_empty());
        assert_eq!(f.render(), text);
        f.put(saved(b"a", Security::Open, None));
        let out = f.render();
        assert!(out.starts_with(text), "{out}");
        assert!(out.contains("Security = none") && !out.contains("Passphrase"), "{out}");
    }

    #[test]
    fn a_section_read_is_written_back_as_it_was() {
        let text = "[service_home]\nType = wifi\nSecurity = psk\nSSID = 686f6d65\nPassphrase = secret12\nIPv4 = dhcp\n";
        let mut f = SavedFile::parse(text);
        assert_eq!(f.networks(), [saved(b"home", Security::Psk, Some("secret12"))]);
        f.put(saved(b"b", Security::Open, None));
        f.remove(b"b");
        assert_eq!(f.render(), text);
    }

    #[test]
    fn unreadable_wifi_sections_are_not_networks() {
        let text = "[service_a]\nType = wifi\nSSID = zz\nSecurity = psk\n\n\
                    [service_b]\nType = wifi\nSSID = 61\nSecurity = ieee8021x\n\n\
                    [service_c]\nType = wifi\nSecurity = none\n\n\
                    [service_d]\nType = wifi\nSSID = 64\nSecurity = psk\n";
        let f = SavedFile::parse(text);
        assert!(f.networks().is_empty(), "{:?}", f.networks());
        assert_eq!(f.render(), text);
    }

    #[test]
    fn put_replaces_and_remove_forgets() {
        let mut f = SavedFile::parse("");
        f.put(saved(b"a", Security::Psk, Some("11111111")));
        f.put(saved(b"a", Security::Psk, Some("22222222")));
        assert_eq!(f.networks(), [saved(b"a", Security::Psk, Some("22222222"))]);
        assert_eq!(f.remove(b"a"), Some(saved(b"a", Security::Psk, Some("22222222"))));
        assert!(f.networks().is_empty());
        assert_eq!(f.remove(b"a"), None);
    }

    #[test]
    fn non_utf8_names_are_kept_as_bytes() {
        let mut f = SavedFile::parse("");
        f.put(saved(&[0xff, 0x41], Security::Open, None));
        assert!(f.render().contains("SSID = ff41"));
        assert_eq!(SavedFile::parse(&f.render()).networks()[0].ssid, [0xff, 0x41]);
    }

    #[test]
    fn passwords_are_not_in_debug_output() {
        let s = format!("{:?}", saved(b"a", Security::Psk, Some("hunter22")));
        assert!(!s.contains("hunter22"), "{s}");
    }

    #[test]
    fn securities_are_connmans_names() {
        assert_eq!(Security::from_connman("none"), Some(Security::Open));
        assert_eq!(Security::from_connman("psk"), Some(Security::Psk));
        assert_eq!(Security::from_connman("sae"), Some(Security::Sae));
        for s in ["wep", "ieee8021x", "wps", ""] {
            assert_eq!(Security::from_connman(s), None, "{s}");
        }
        assert_eq!(Security::Psk.as_connman(), "psk");
        assert_eq!((Security::Open.min_password(), Security::Psk.min_password()), (0, 8));
    }

    fn net(name: &str, security: Security, strength: u8) -> Network {
        Network { ssid: name.into(), name: name.into(), security, strength, saved: false, connected: false }
    }

    #[test]
    fn nearby_lists_each_network_once_strongest_first() {
        let list = nearby(
            vec![
                net("A", Security::Psk, 40),
                net("B", Security::Open, 70),
                net("A", Security::Psk, 80),
                net("A", Security::Open, 30),
                net("", Security::Psk, 99),
            ],
            &[],
        );
        let got: Vec<(&str, Security, u8)> = list.iter().map(|x| (x.name.as_str(), x.security, x.strength)).collect();
        assert_eq!(got, [("A", Security::Psk, 80), ("B", Security::Open, 70), ("A", Security::Open, 30)]);
    }

    #[test]
    fn nearby_marks_saved_and_puts_the_connected_first() {
        let mut home = net("Home", Security::Psk, 20);
        home.connected = true;
        let list = nearby(vec![net("Cafe", Security::Open, 90), home], &[saved(b"Cafe", Security::Open, None)]);
        assert_eq!(list[0].name, "Home");
        assert!(list[1].saved && !list[0].saved);
    }

    #[test]
    fn write_saved_is_private_and_whole() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(NEST_FILE), "[service_n]\nType = wifi\nSSID = 6e\nSecurity = none\n").unwrap();
        let (mut ours, nest) = read_saved(dir.path());
        assert!(ours.networks().is_empty());
        assert_eq!(nest, [Saved { from_nest: true, ..saved(b"n", Security::Open, None) }]);
        ours.put(saved(b"a", Security::Psk, Some("password")));
        write_saved(dir.path(), &ours).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(OUR_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert_eq!(read_saved(dir.path()).0.networks(), ours.networks());
    }
}

//! The app package: one `.nestapp` file per app, a gzip-compressed tar.
//!
//! Its members are `manifest.json` (the format, the app's id and version,
//! and the SHA-256 and mode of every other member), `manifest.sig` (the
//! manifest's Ed25519 signature, if signed), `app.json` (what the app is),
//! `icon.png` (optional), and the app's programs and data under `bin/`.
//!
//! [`pack`] builds one, [`read`] checks one into a folder; [`keys`] holds
//! the signing and the trusted keys; [`published`] is the signed list of
//! packages a unit can get.

pub mod keys;
pub mod pack;
pub mod published;
pub mod read;
pub mod store;

use std::fmt;

use serde_json::Value;

/// The device the launcher runs on.
pub const DEVICE: &str = "diamond3";

/// This launcher's version: an app whose `min_launcher` is above it is not
/// installed. Raised for every launcher published.
pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The id of the launcher's own package.
pub const LAUNCHER_ID: &str = "launcher";

pub const MANIFEST: &str = "manifest.json";
pub const SIGNATURE: &str = "manifest.sig";
pub const APP_JSON: &str = "app.json";
pub const ICON: &str = "icon.png";

/// The largest unpacked size of a whole package.
pub const MAX_TOTAL: u64 = 100 << 20;
/// The most entries a package may hold.
pub const MAX_FILES: usize = 1000;
/// The largest `app.json`, `manifest.json` or `manifest.sig`.
pub const MAX_SMALL: u64 = 64 << 10;

/// Why a package could not be packed, read or installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        Error(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error(message.into()))
}

/// Whether an error is a full volume's.
pub(crate) fn is_no_space(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ENOSPC) {
        return true;
    }
    error.kind() == std::io::ErrorKind::StorageFull
}

fn no_space(id: &str) -> Error {
    Error(format!("no space left on the unit for {id}"))
}

/// An app's id: 1 to 32 characters of `a-z`, `0-9` and `-`, not starting
/// with `-`. `nest-launcher` is the launcher's own name, not an id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id(String);

impl Id {
    pub fn parse(text: &str) -> Result<Id> {
        let valid = (1..=32).contains(&text.len())
            && !text.starts_with('-')
            && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !valid {
            return err(format!("bad app id {text:?}: 1 to 32 of a-z, 0-9 and -, not starting with -"));
        }
        if text == "nest-launcher" {
            return err("nest-launcher is not an app id");
        }
        Ok(Id(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An app's version: 1 to 4 dot-separated numbers. Compared number by
/// number with a missing number counting as 0, so `1.2` equals `1.2.0`;
/// shown as it was written.
#[derive(Clone, Debug)]
pub struct Version {
    numbers: [u32; 4],
    text: String,
}

impl Version {
    pub fn parse(text: &str) -> Result<Version> {
        let bad = || Error(format!("bad version {text:?}: 1 to 4 dot-separated numbers"));
        let mut numbers = [0u32; 4];
        for (count, part) in text.split('.').enumerate() {
            if count == 4 || part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            numbers[count] = part.parse().map_err(|_| bad())?;
        }
        Ok(Version { numbers, text: text.to_string() })
    }

    /// How many numbers the text has.
    pub fn numbers_written(&self) -> usize {
        self.text.split('.').count()
    }

    /// This version with a build number as its fourth number, written out
    /// to three numbers first (`1.2` with 417 is `1.2.0.417`), so it sorts
    /// below every later three-number version; refused if it already has
    /// four.
    pub fn with_build(&self, build: u32) -> Result<Version> {
        if self.numbers_written() == 4 {
            return err(format!("version {self} already has 4 numbers, so it has no room for a build number"));
        }
        let [a, b, c, _] = self.numbers;
        Version::parse(&format!("{a}.{b}.{c}.{build}"))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Version) -> bool {
        self.numbers == other.numbers
    }
}

impl Eq for Version {}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> std::cmp::Ordering {
        self.numbers.cmp(&other.numbers)
    }
}

/// What a package holds: an app, or the launcher itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    Launcher,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::App => "app",
            Kind::Launcher => "launcher",
        }
    }
}

/// Which catalog list a package is published to: `beta` for builds of
/// what is on `main`, `stable` for versions someone chose to release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Beta,
    Stable,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Beta => "beta",
            Channel::Stable => "stable",
        }
    }

    pub fn parse(text: &str) -> Result<Channel> {
        match text {
            "beta" => Ok(Channel::Beta),
            "stable" => Ok(Channel::Stable),
            other => err(format!("{APP_JSON}: channel {other:?} is neither \"beta\" nor \"stable\"")),
        }
    }
}

/// Where a package was built from: a branch and a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub branch: String,
    pub commit: String,
}

impl Source {
    pub fn to_json(&self) -> Value {
        serde_json::json!({ "branch": self.branch, "commit": self.commit })
    }

    /// `{"branch": ..., "commit": ...}`, both text.
    pub fn from_json(value: &Value) -> Option<Source> {
        let field = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        Some(Source { branch: field("branch")?, commit: field("commit")? })
    }
}

/// What `app.json` says: the app's id, name, version, program and
/// arguments, and the devices it runs on (any, if left out).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMeta {
    pub id: Id,
    /// What the list shows; the id if left out.
    pub name: String,
    pub version: Version,
    /// The program, relative to the app's package and inside `bin/`.
    pub exec: String,
    pub args: Vec<String>,
    pub devices: Option<Vec<String>>,
    /// `app` if left out; `launcher` only with the id `launcher`.
    pub kind: Kind,
    /// One line on what it does, for Get apps.
    pub summary: Option<String>,
    /// The oldest launcher it runs under.
    pub min_launcher: Option<Version>,
    /// Where it was built from, as `nest-app pack` records it.
    pub source: Option<Source>,
    /// `beta` if left out.
    pub channel: Channel,
}

/// Whether `exec` is a relative path inside `bin/`, with no empty, `.` or
/// `..` part.
pub fn exec_inside_bin(exec: &str) -> bool {
    exec.starts_with("bin/") && exec.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

impl AppMeta {
    pub fn parse(bytes: &[u8]) -> Result<AppMeta> {
        let value: Value = serde_json::from_slice(bytes).map_err(|e| Error(format!("{APP_JSON}: {e}")))?;
        let field = |key: &str| value.get(key).and_then(Value::as_str);
        let id = Id::parse(field("id").map_or_else(|| err(format!("{APP_JSON}: no id")), Ok)?)?;
        let version = Version::parse(field("version").map_or_else(|| err(format!("{APP_JSON}: no version")), Ok)?)?;
        let exec = field("exec").map_or_else(|| err(format!("{APP_JSON}: no exec")), Ok)?;
        if !exec_inside_bin(exec) {
            return err(format!("{APP_JSON}: exec {exec:?} must be a relative path inside bin/"));
        }
        let strings = |key: &str| -> Result<Option<Vec<String>>> {
            match value.get(key) {
                None => Ok(None),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()
                    .map(Some)
                    .map_or_else(|| err(format!("{APP_JSON}: {key} must be a list of strings")), Ok),
                Some(_) => err(format!("{APP_JSON}: {key} must be a list of strings")),
            }
        };
        let name = field("name").filter(|name| !name.is_empty()).unwrap_or(id.as_str()).to_string();
        let kind = match value.get("kind") {
            None => Kind::App,
            Some(Value::String(kind)) if kind == "app" => Kind::App,
            Some(Value::String(kind)) if kind == "launcher" => Kind::Launcher,
            Some(other) => return err(format!("{APP_JSON}: kind {other} is neither \"app\" nor \"launcher\"")),
        };
        if (kind == Kind::Launcher) != (id.as_str() == LAUNCHER_ID) {
            return err(format!("{APP_JSON}: the id {LAUNCHER_ID} is the launcher's, and only its"));
        }
        let min_launcher = match value.get("min_launcher") {
            None => None,
            Some(Value::String(text)) => Some(Version::parse(text)?),
            Some(other) => return err(format!("{APP_JSON}: min_launcher {other} is not a version")),
        };
        let source = match value.get("source") {
            None => None,
            Some(source) => Some(
                Source::from_json(source)
                    .map_or_else(|| err(format!("{APP_JSON}: source needs a branch and a commit")), Ok)?,
            ),
        };
        let channel = match value.get("channel") {
            None => Channel::Beta,
            Some(Value::String(text)) => Channel::parse(text)?,
            Some(other) => return err(format!("{APP_JSON}: channel {other} is neither \"beta\" nor \"stable\"")),
        };
        Ok(AppMeta {
            id,
            name,
            version,
            exec: exec.to_string(),
            args: strings("args")?.unwrap_or_default(),
            devices: strings("devices")?,
            kind,
            summary: field("summary").filter(|summary| !summary.is_empty()).map(str::to_string),
            min_launcher,
            source,
            channel,
        })
    }

    /// Whether this launcher is new enough for it.
    pub fn runs_on_this_launcher(&self) -> bool {
        self.min_launcher.as_ref().is_none_or(|min| *min <= launcher_version())
    }
}

/// [`LAUNCHER_VERSION`] as a version.
pub fn launcher_version() -> Version {
    Version::parse(LAUNCHER_VERSION).expect("the crate's version is dotted numbers")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_number_is_a_fourth_number() {
        let v = Version::parse("0.2.0").unwrap().with_build(417).unwrap();
        assert_eq!(v.to_string(), "0.2.0.417");
        assert!(v > Version::parse("0.2.0").unwrap());
        assert!(v < Version::parse("0.2.1").unwrap());
        assert!(Version::parse("0.2.0.1").unwrap().with_build(2).is_err());
    }

    #[test]
    fn a_build_number_goes_after_three_numbers_however_many_are_written() {
        let built = |text: &str| Version::parse(text).unwrap().with_build(417).unwrap().to_string();
        assert_eq!(built("1"), "1.0.0.417");
        assert_eq!(built("1.2"), "1.2.0.417");
        let beta = Version::parse("1.2").unwrap().with_build(417).unwrap();
        assert!(beta < Version::parse("1.2.1").unwrap().with_build(418).unwrap());
        assert!(beta < Version::parse("1.2.1").unwrap());
    }

    #[test]
    fn the_channel_is_beta_unless_app_json_says_stable() {
        let meta =
            |extra: &str| AppMeta::parse(format!(r#"{{"id":"a","version":"1","exec":"bin/a"{extra}}}"#).as_bytes());
        assert_eq!(meta("").unwrap().channel, Channel::Beta);
        assert_eq!(meta(r#","channel":"stable""#).unwrap().channel, Channel::Stable);
        assert!(meta(r#","channel":"nightly""#).is_err());
    }

    #[test]
    fn ids_are_lower_case_letters_digits_and_dashes() {
        for ok in ["hello", "q-sys", "a1", &"x".repeat(32)] {
            assert!(Id::parse(ok).is_ok(), "{ok}");
        }
        for bad in ["", "-a", "Hello", "a_b", "a.b", ".boot", "a/b", "nest-launcher", &"x".repeat(33)] {
            assert!(Id::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn versions_compare_number_by_number() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("1.10") > v("1.9"));
        assert_eq!(v("1.2"), v("1.2.0"));
        assert!(v("2") > v("1.99.99.99"));
        assert_eq!(v("1.2").to_string(), "1.2");
        for bad in ["", "1.", ".1", "1..2", "1.2.3.4.5", "v1", "1.-2", "4294967296"] {
            assert!(Version::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn app_json_needs_id_version_and_exec_inside_bin() {
        let ok = AppMeta::parse(br#"{"id":"hello","version":"1.2.0","exec":"bin/hello"}"#).unwrap();
        assert_eq!((ok.name.as_str(), ok.args.len(), ok.devices), ("hello", 0, None));
        for bad in [
            r#"{"version":"1","exec":"bin/x"}"#,
            r#"{"id":"x","exec":"bin/x"}"#,
            r#"{"id":"x","version":"1"}"#,
            r#"{"id":"x","version":"1","exec":"/bin/x"}"#,
            r#"{"id":"x","version":"1","exec":"bin/../x"}"#,
            r#"{"id":"x","version":"1","exec":"x"}"#,
            r#"{"id":"x","version":"1","exec":"bin/x","devices":"diamond3"}"#,
        ] {
            assert!(AppMeta::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn app_json_reads_kind_summary_min_launcher_and_source() {
        let meta = AppMeta::parse(
            br#"{"id":"hello","version":"1","exec":"bin/hello","summary":"Says hello","min_launcher":"0.1",
                 "source":{"branch":"main","commit":"abc"}}"#,
        )
        .unwrap();
        assert_eq!(meta.kind, Kind::App);
        assert_eq!(meta.summary.as_deref(), Some("Says hello"));
        assert_eq!(meta.min_launcher, Some(Version::parse("0.1").unwrap()));
        assert_eq!(meta.source, Some(Source { branch: "main".into(), commit: "abc".into() }));
        assert!(meta.runs_on_this_launcher());

        let launcher = AppMeta::parse(br#"{"id":"launcher","kind":"launcher","version":"1","exec":"bin/x"}"#);
        assert_eq!(launcher.unwrap().kind, Kind::Launcher);
    }

    #[test]
    fn the_launcher_id_and_kind_go_together() {
        for bad in [
            r#"{"id":"launcher","version":"1","exec":"bin/x"}"#,
            r#"{"id":"hello","kind":"launcher","version":"1","exec":"bin/x"}"#,
            r#"{"id":"hello","kind":"tool","version":"1","exec":"bin/x"}"#,
            r#"{"id":"hello","version":"1","exec":"bin/x","min_launcher":"new"}"#,
            r#"{"id":"hello","version":"1","exec":"bin/x","source":{"branch":"main"}}"#,
        ] {
            assert!(AppMeta::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_app_needing_a_newer_launcher_says_so() {
        let meta = AppMeta::parse(br#"{"id":"hello","version":"1","exec":"bin/x","min_launcher":"999"}"#).unwrap();
        assert!(!meta.runs_on_this_launcher());
    }
}

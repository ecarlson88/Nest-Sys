//! The published catalog: every package a unit can get, as `catalog.json`,
//! with its Ed25519 signature in `catalog.sig` (base64, as a manifest's).
//! Both are files of the GitHub release `apps`, beside the packages.
//!
//! ```json
//! { "format": 1, "serial": 42, "apps": [ { "id": "hello", "kind": "app",
//!   "name": "Hello", "version": "1.2.0", "summary": "...",
//!   "url": "https://.../hello-1.2.0.nestapp", "sha256": "...",
//!   "size": 123456, "devices": ["diamond3"], "min_launcher": "0.2.0",
//!   "source": { "branch": "main", "commit": "..." } } ] }
//! ```
//!
//! `serial` rises with every publish; a unit refuses a catalog below the
//! highest it has accepted, so an old signed one cannot be served again.
//! A catalog is refused whole for an unknown format, a bad signature or
//! more than [`MAX_SIZE`] bytes; an entry that does not read is skipped,
//! with why.

use ed25519_dalek::{SigningKey, VerifyingKey};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::read::{self, Signatures};
use super::{err, keys, AppMeta, Error, Id, Kind, Result, Source, Version, DEVICE, LAUNCHER_ID};

/// The release whose files are the catalog and the packages.
pub const RELEASE: &str = "apps";
/// The repository holding the release.
pub const REPOSITORY: &str = "ecarlson88/Nest-Sys";
pub const CATALOG: &str = "catalog.json";
pub const CATALOG_SIG: &str = "catalog.sig";
/// The largest catalog a unit reads.
pub const MAX_SIZE: usize = 256 << 10;
const FORMAT: u64 = 1;

/// Where the release's files are downloaded from.
pub fn release_url() -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{RELEASE}")
}

/// The catalog's own URL.
pub fn catalog_url() -> String {
    format!("{}/{CATALOG}", release_url())
}

/// The signature's URL beside a catalog's: its last part replaced.
pub fn signature_url(catalog_url: &str) -> String {
    match catalog_url.rfind('/') {
        Some(slash) => format!("{}/{CATALOG_SIG}", &catalog_url[..slash]),
        None => CATALOG_SIG.to_string(),
    }
}

/// One package in the catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: Id,
    pub kind: Kind,
    pub name: String,
    pub version: Version,
    pub summary: Option<String>,
    /// HTTPS only.
    pub url: String,
    /// The package file's SHA-256, lowercase hex.
    pub sha256: String,
    /// The package file's size in bytes.
    pub size: u64,
    /// Any device, if left out.
    pub devices: Option<Vec<String>>,
    pub min_launcher: Option<Version>,
    pub source: Option<Source>,
}

impl Entry {
    /// The entry for a package: what its `app.json` says, and the file's
    /// URL, hash and size.
    pub fn for_package(meta: &AppMeta, url: String, sha256: String, size: u64) -> Entry {
        Entry {
            id: meta.id.clone(),
            kind: meta.kind,
            name: meta.name.clone(),
            version: meta.version.clone(),
            summary: meta.summary.clone(),
            url,
            sha256,
            size,
            devices: meta.devices.clone(),
            min_launcher: meta.min_launcher.clone(),
            source: meta.source.clone(),
        }
    }

    /// The entry for a package file to be published at the release: read
    /// whole, and refused unless signed by `key`. Its file name in the
    /// release is [`Entry::file_name`].
    pub fn for_published_package(bytes: &[u8], key: &VerifyingKey) -> Result<Entry> {
        let scratch = tempfile::tempdir()?;
        let unpacked = read::unpack_with(bytes, &scratch.path().join("package"), &[*key], Signatures::Require)
            .map_err(|e| Error(format!("not a package signed by this key: {e}")))?;
        let meta = unpacked.meta;
        let sha256: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{}-{}.nestapp", meta.id, meta.version);
        Ok(Entry::for_package(&meta, format!("{}/{name}", release_url()), sha256, bytes.len() as u64))
    }

    /// The package's file name in the release: the last part of its URL.
    pub fn file_name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or(&self.url)
    }

    /// Whether it is for this device.
    pub fn for_this_device(&self) -> bool {
        self.devices.as_ref().is_none_or(|devices| devices.iter().any(|d| d == DEVICE))
    }

    /// Whether this launcher is new enough for it.
    pub fn runs_on_this_launcher(&self) -> bool {
        self.min_launcher.as_ref().is_none_or(|min| *min <= super::launcher_version())
    }

    fn parse(value: &Value) -> Result<Entry> {
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let needed = |key: &str| text(key).map_or_else(|| err(format!("no {key}")), Ok);
        let id = Id::parse(needed("id")?)?;
        let kind = match text("kind") {
            None | Some("app") => Kind::App,
            Some("launcher") => Kind::Launcher,
            Some(other) => return err(format!("{id}: unknown kind {other:?}")),
        };
        if (kind == Kind::Launcher) != (id.as_str() == LAUNCHER_ID) {
            return err(format!("{id}: the id {LAUNCHER_ID} is the launcher's, and only its"));
        }
        let version = Version::parse(needed("version")?).map_err(|e| Error(format!("{id}: {e}")))?;
        let url = needed("url")?;
        if !url.starts_with("https://") {
            return err(format!("{id}: url {url:?} is not https"));
        }
        let sha256 = needed("sha256")?;
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return err(format!("{id}: sha256 is not 64 lowercase hex digits"));
        }
        let size = value.get("size").and_then(Value::as_u64).map_or_else(|| err(format!("{id}: no size")), Ok)?;
        let devices = match value.get("devices") {
            None => None,
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()
                    .map_or_else(|| err(format!("{id}: devices must be a list of text")), Ok)?,
            ),
            Some(_) => return err(format!("{id}: devices must be a list of text")),
        };
        let min_launcher = match text("min_launcher") {
            None => None,
            Some(min) => Some(Version::parse(min).map_err(|e| Error(format!("{id}: min_launcher: {e}")))?),
        };
        Ok(Entry {
            name: text("name").filter(|name| !name.is_empty()).unwrap_or(id.as_str()).to_string(),
            summary: text("summary").filter(|summary| !summary.is_empty()).map(str::to_string),
            source: value.get("source").and_then(Source::from_json),
            id,
            kind,
            version,
            url: url.to_string(),
            sha256: sha256.to_string(),
            size,
            devices,
            min_launcher,
        })
    }

    fn to_json(&self) -> Value {
        let mut entry = Map::new();
        entry.insert("id".into(), json!(self.id.as_str()));
        entry.insert("kind".into(), json!(self.kind.as_str()));
        entry.insert("name".into(), json!(self.name));
        entry.insert("version".into(), json!(self.version.to_string()));
        if let Some(summary) = &self.summary {
            entry.insert("summary".into(), json!(summary));
        }
        entry.insert("url".into(), json!(self.url));
        entry.insert("sha256".into(), json!(self.sha256));
        entry.insert("size".into(), json!(self.size));
        if let Some(devices) = &self.devices {
            entry.insert("devices".into(), json!(devices));
        }
        if let Some(min) = &self.min_launcher {
            entry.insert("min_launcher".into(), json!(min.to_string()));
        }
        if let Some(source) = &self.source {
            entry.insert("source".into(), source.to_json());
        }
        Value::Object(entry)
    }
}

/// A catalog, read or being made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Published {
    pub serial: u64,
    /// In the order published, one per id.
    pub apps: Vec<Entry>,
    /// Entries that did not read, and why.
    pub skipped: Vec<String>,
}

impl Published {
    /// Reads a catalog's bytes. Refused whole: more than [`MAX_SIZE`], not
    /// JSON, an unknown format, no serial. An entry that does not read, or
    /// repeats an id, is skipped.
    pub fn parse(bytes: &[u8]) -> Result<Published> {
        if bytes.len() > MAX_SIZE {
            return err(format!("the catalog is over {} KB", MAX_SIZE >> 10));
        }
        let value: Value = serde_json::from_slice(bytes).map_err(|e| Error(format!("{CATALOG}: {e}")))?;
        match value.get("format").and_then(Value::as_u64) {
            Some(FORMAT) => {}
            other => return err(format!("{CATALOG}: format {other:?} is not {FORMAT}")),
        }
        let serial = value.get("serial").and_then(Value::as_u64).ok_or(Error(format!("{CATALOG}: no serial")))?;
        let items = value.get("apps").and_then(Value::as_array).ok_or(Error(format!("{CATALOG}: no apps")))?;
        let mut published = Published { serial, ..Published::default() };
        for item in items {
            match Entry::parse(item) {
                Ok(entry) if published.entry(entry.id.as_str()).is_some() => {
                    published.skipped.push(format!("{}: listed twice", entry.id));
                }
                Ok(entry) => published.apps.push(entry),
                Err(e) => published.skipped.push(e.0),
            }
        }
        Ok(published)
    }

    /// Reads a catalog whose signature, by one of `trusted`, is checked
    /// first.
    pub fn verify(bytes: &[u8], signature: &str, trusted: &[VerifyingKey]) -> Result<Published> {
        if bytes.len() > MAX_SIZE {
            return err(format!("the catalog is over {} KB", MAX_SIZE >> 10));
        }
        keys::signer(bytes, signature, trusted).map_err(|_| Error("the catalog's signature is wrong".into()))?;
        Published::parse(bytes)
    }

    /// The catalog's bytes, as published.
    pub fn to_json(&self) -> Vec<u8> {
        let apps: Vec<Value> = self.apps.iter().map(Entry::to_json).collect();
        let mut bytes = serde_json::to_vec_pretty(&json!({ "format": FORMAT, "serial": self.serial, "apps": apps }))
            .expect("a catalog is JSON");
        bytes.push(b'\n');
        bytes
    }

    /// The catalog's bytes and their signature.
    pub fn signed(&self, key: &SigningKey) -> (Vec<u8>, String) {
        let bytes = self.to_json();
        let signature = keys::sign(key, &bytes);
        (bytes, signature)
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.apps.iter().find(|entry| entry.id.as_str() == id)
    }

    /// Adds `entry`, or replaces the one of its id with it, and raises the
    /// serial. Refuses a version not newer than the one there.
    pub fn put(&mut self, entry: Entry) -> Result<()> {
        match self.apps.iter_mut().find(|old| old.id == entry.id) {
            Some(old) if entry.version <= old.version => {
                return err(format!("{} {} is published; {} is not newer", entry.id, old.version, entry.version));
            }
            Some(old) => *old = entry,
            None => self.apps.push(entry),
        }
        self.serial += 1;
        Ok(())
    }

    /// Takes `id`'s entry out, and raises the serial.
    pub fn take(&mut self, id: &str) -> Result<Entry> {
        let Some(at) = self.apps.iter().position(|entry| entry.id.as_str() == id) else {
            return err(format!("{id} is not in the catalog"));
        };
        self.serial += 1;
        Ok(self.apps.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn entry(id: &str, version: &str) -> Entry {
        let kind = if id == LAUNCHER_ID { "launcher" } else { "app" };
        let json = format!(r#"{{"id":"{id}","kind":"{kind}","version":"{version}","exec":"bin/x"}}"#);
        let meta = AppMeta::parse(json.as_bytes()).unwrap();
        Entry::for_package(&meta, format!("https://example.com/{id}-{version}.nestapp"), HASH.into(), 100)
    }

    #[test]
    fn a_catalog_reads_back_as_it_was_written() {
        let mut published = Published::default();
        let mut hello = entry("hello", "1.0");
        hello.summary = Some("Says hello".into());
        hello.devices = Some(vec!["diamond3".into()]);
        hello.min_launcher = Some(Version::parse("0.1").unwrap());
        hello.source = Some(Source { branch: "main".into(), commit: "abc".into() });
        published.put(hello).unwrap();
        published.put(entry("launcher", "0.2")).unwrap();
        assert_eq!(published.serial, 2);

        let read = Published::parse(&published.to_json()).unwrap();
        assert_eq!(read, published);
        assert_eq!(read.entry("launcher").unwrap().kind, Kind::Launcher);
    }

    #[test]
    fn put_replaces_only_with_a_newer_version() {
        let mut published = Published::default();
        published.put(entry("hello", "1.0")).unwrap();
        assert!(published.put(entry("hello", "1.0.0")).is_err());
        assert!(published.put(entry("hello", "0.9")).is_err());
        assert_eq!(published.serial, 1);
        published.put(entry("hello", "1.1")).unwrap();
        assert_eq!((published.apps.len(), published.serial), (1, 2));
        assert_eq!(published.apps[0].version.to_string(), "1.1");
    }

    #[test]
    fn take_removes_an_entry_and_raises_the_serial() {
        let mut published = Published::default();
        published.put(entry("hello", "1.0")).unwrap();
        assert!(published.take("other").is_err());
        assert_eq!(published.take("hello").unwrap().id.as_str(), "hello");
        assert_eq!((published.apps.len(), published.serial), (0, 2));
    }

    #[test]
    fn a_catalog_is_refused_whole_for_its_format_size_or_serial() {
        for bad in [
            r#"{"format":2,"serial":1,"apps":[]}"#.to_string(),
            r#"{"serial":1,"apps":[]}"#.to_string(),
            r#"{"format":1,"apps":[]}"#.to_string(),
            r#"{"format":1,"serial":1}"#.to_string(),
            "not json".to_string(),
            format!(r#"{{"format":1,"serial":1,"apps":[],"pad":"{}"}}"#, "x".repeat(MAX_SIZE)),
        ] {
            assert!(Published::parse(bad.as_bytes()).is_err(), "{}", &bad[..bad.len().min(60)]);
        }
    }

    #[test]
    fn entries_that_do_not_read_are_skipped_one_by_one() {
        let good = entry("hello", "1.0").to_json();
        let with = |key: &str, value: Value| {
            let mut bad = good.clone();
            bad[key] = value;
            bad
        };
        let catalog = json!({ "format": 1, "serial": 3, "apps": [
            good,
            with("id", json!("Bad Id")),
            with("url", json!("http://example.com/x.nestapp")),
            with("sha256", json!("ABC")),
            with("version", json!("v1")),
            with("kind", json!("launcher")),
            with("size", json!(-1)),
            good.clone(),
        ]});
        let read = Published::parse(&serde_json::to_vec(&catalog).unwrap()).unwrap();
        assert_eq!(read.apps.len(), 1);
        assert_eq!(read.skipped.len(), 7, "{:?}", read.skipped);
        assert!(read.skipped[6].contains("twice"));
    }

    #[test]
    fn a_catalog_is_read_only_with_a_trusted_signature() {
        let key = SigningKey::from_bytes(&[3; 32]);
        let other = SigningKey::from_bytes(&[4; 32]);
        let mut published = Published::default();
        published.put(entry("hello", "1.0")).unwrap();
        let (bytes, signature) = published.signed(&key);
        assert_eq!(Published::verify(&bytes, &signature, &[key.verifying_key()]).unwrap(), published);
        assert!(Published::verify(&bytes, &signature, &[other.verifying_key()]).is_err());
        let mut changed = bytes.clone();
        changed[0] = b' ';
        assert!(Published::verify(&changed, &signature, &[key.verifying_key()]).is_err());
    }

    #[test]
    fn entries_say_whether_they_suit_this_unit() {
        let mut hello = entry("hello", "1.0");
        assert!(hello.for_this_device() && hello.runs_on_this_launcher());
        hello.devices = Some(vec!["other".into()]);
        hello.min_launcher = Some(Version::parse("999").unwrap());
        assert!(!hello.for_this_device() && !hello.runs_on_this_launcher());
    }

    #[test]
    fn a_package_is_published_only_when_signed_by_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("app.json"), r#"{"id":"hello","version":"1.2","exec":"bin/hello"}"#).unwrap();
        std::fs::create_dir(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/hello"), b"program").unwrap();
        let input = super::super::pack::Input { folder: root.to_path_buf(), programs: vec![] };
        let key = SigningKey::from_bytes(&[5; 32]);
        let (mut signed, mut unsigned) = (Vec::new(), Vec::new());
        super::super::pack::pack(&input, Some(&key), &mut signed).unwrap();
        super::super::pack::pack(&input, None, &mut unsigned).unwrap();

        let entry = Entry::for_published_package(&signed, &key.verifying_key()).unwrap();
        assert_eq!(entry.file_name(), "hello-1.2.nestapp");
        assert_eq!(entry.url, format!("{}/hello-1.2.nestapp", release_url()));
        assert_eq!(entry.size, signed.len() as u64);
        let digest: String = Sha256::digest(&signed).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(entry.sha256, digest);

        let other = SigningKey::from_bytes(&[6; 32]).verifying_key();
        assert!(Entry::for_published_package(&signed, &other).is_err());
        assert!(Entry::for_published_package(&unsigned, &key.verifying_key()).is_err());
    }

    #[test]
    fn the_signature_sits_beside_the_catalog() {
        assert_eq!(signature_url("https://h/a/b/catalog.json"), "https://h/a/b/catalog.sig");
        assert_eq!(catalog_url(), "https://github.com/ecarlson88/Nest-Sys/releases/download/apps/catalog.json");
    }
}

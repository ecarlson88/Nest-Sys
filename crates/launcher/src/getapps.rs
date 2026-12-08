//! Get apps: the published catalog fetched over HTTPS, kept, and apps
//! installed from it (tools/launcher/CATALOG.md).
//!
//! The last catalog accepted is kept in `programs/.catalog/kept`: its
//! signature on the first line, its bytes after, written whole by rename.
//! A catalog whose serial is below the kept one's is refused. A package is
//! downloaded to `programs/.download/`, no bigger than the catalog says,
//! its SHA-256 checked against the catalog's, then installed as over SSH
//! but with a signature required.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ed25519_dalek::VerifyingKey;
use sha2::{Digest, Sha256};

use crate::package::published::{self, Entry, Published};
use crate::package::store::{self, Installed, Layout};
use crate::package::{Error, Kind, Result, Version};

/// A clock before this (2026-12-01) is not set yet: certificates cannot
/// be checked against it.
const CLOCK_FLOOR: u64 = 1_796_083_200;
/// How long the catalog and its signature may take, each.
pub const CATALOG_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a package may take.
pub const PACKAGE_TIMEOUT: Duration = Duration::from_secs(180);
/// The largest `catalog.sig`.
const MAX_SIGNATURE: u64 = 1024;
/// The most redirects followed (GitHub sends one, to its file host).
const MAX_REDIRECTS: u32 = 4;

pub const NO_CLOCK: &str = "Waiting for the clock";
/// A file the server does not have.
pub const NOT_FOUND: &str = "The server answered 404";

fn err<T>(message: impl Into<String>) -> Result<T> {
    Err(Error(message.into()))
}

/// Whether the clock is set well enough to check certificates.
pub fn clock_is_set(now: SystemTime) -> bool {
    now.duration_since(UNIX_EPOCH).is_ok_and(|since| since.as_secs() >= CLOCK_FLOOR)
}

/// Getting a URL's body.
pub trait Fetch {
    /// Writes the body of `url` to `out`, at most `max` bytes, within
    /// `timeout`, calling `progress` with the bytes so far. Returns how many
    /// bytes it wrote; more than `max` is an error.
    fn fetch(
        &self,
        url: &str,
        max: u64,
        timeout: Duration,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64>;
}

/// HTTPS with the launcher's own roots, following a few redirects.
pub struct Https;

impl Fetch for Https {
    fn fetch(
        &self,
        url: &str,
        max: u64,
        timeout: Duration,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .max_redirects(MAX_REDIRECTS)
            .https_only(true)
            .http_status_as_error(false)
            .user_agent(concat!("nest-launcher/", env!("CARGO_PKG_VERSION")))
            .build();
        let agent = ureq::Agent::new_with_config(config);
        let mut response = agent.get(url).call().map_err(|e| Error(said(&e)))?;
        let status = response.status().as_u16();
        if status != 200 {
            return err(if status == 404 { NOT_FOUND.to_owned() } else { format!("The server answered {status}") });
        }
        let mut reader = response.body_mut().with_config().limit(max.saturating_add(1)).reader();
        copy_limited(&mut reader, max, out, progress)
    }
}

/// What a failed request is, in a line for the screen.
fn said(error: &ureq::Error) -> String {
    match error {
        ureq::Error::HostNotFound => "No network, or no name server".into(),
        ureq::Error::Timeout(_) => "The server took too long".into(),
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "Can't reach the server".into(),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "Secure connection failed".into(),
        ureq::Error::TooManyRedirects => "Too many redirects".into(),
        other => other.to_string(),
    }
}

/// Copies at most `max` bytes, refusing more, calling `progress` as it goes.
fn copy_limited(source: &mut dyn Read, max: u64, out: &mut dyn Write, progress: &mut dyn FnMut(u64)) -> Result<u64> {
    let mut buffer = [0u8; 16 << 10];
    let mut total = 0u64;
    loop {
        let n = match source.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::TimedOut => return err("The server took too long"),
            Err(e) => return err(format!("The download broke off: {e}")),
        };
        total += n as u64;
        if total > max {
            return err("The download is bigger than the catalog says");
        }
        out.write_all(&buffer[..n]).map_err(|e| written(&e))?;
        progress(total);
    }
}

fn written(e: &io::Error) -> Error {
    if crate::package::is_no_space(e) {
        Error("Not enough space on the unit".into())
    } else {
        Error(format!("Saving the download failed: {e}"))
    }
}

/// Where Get apps keeps its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// The last catalog accepted.
    pub kept: PathBuf,
    /// Packages being downloaded.
    pub download: PathBuf,
    /// If there, holds a catalog URL used in place of the published one.
    pub url_file: PathBuf,
}

impl Paths {
    pub fn of(layout: &Layout) -> Paths {
        Paths {
            kept: layout.programs.join(".catalog").join("kept"),
            download: layout.programs.join(".download"),
            url_file: layout.apps.join(".catalog-url"),
        }
    }

    /// The catalog's URL: `url_file`'s first line, or the published one.
    pub fn catalog_url(&self) -> String {
        fs::read_to_string(&self.url_file)
            .ok()
            .and_then(|text| text.lines().next().map(str::trim).filter(|url| !url.is_empty()).map(str::to_owned))
            .unwrap_or_else(published::catalog_url)
    }
}

/// The catalog kept from the last fetch, if it is there and its signature
/// holds.
pub fn kept(paths: &Paths, trusted: &[VerifyingKey]) -> Option<Published> {
    let bytes = fs::read(&paths.kept).ok()?;
    let newline = bytes.iter().position(|&b| b == b'\n')?;
    let signature = std::str::from_utf8(&bytes[..newline]).ok()?;
    Published::verify(&bytes[newline + 1..], signature, trusted).ok()
}

fn keep(paths: &Paths, catalog: &[u8], signature: &str) -> io::Result<()> {
    let folder = paths.kept.parent().expect("kept is in a folder");
    fs::create_dir_all(folder)?;
    let next = folder.join("kept.new");
    let mut file = File::create(&next)?;
    file.write_all(signature.trim().as_bytes())?;
    file.write_all(b"\n")?;
    file.write_all(catalog)?;
    file.sync_all()?;
    fs::rename(&next, &paths.kept)?;
    File::open(folder)?.sync_all()
}

/// Fetches the catalog and its signature, checks them, refuses one older
/// than the kept one, and keeps it.
pub fn refresh(fetch: &dyn Fetch, paths: &Paths, trusted: &[VerifyingKey], now: SystemTime) -> Result<Published> {
    if !clock_is_set(now) {
        return err(NO_CLOCK);
    }
    let url = paths.catalog_url();
    let mut bytes = Vec::new();
    fetch.fetch(&url, published::MAX_SIZE as u64, CATALOG_TIMEOUT, &mut bytes, &mut |_| {}).map_err(|e| {
        if e.0 == NOT_FOUND {
            Error("No apps published yet".into())
        } else {
            e
        }
    })?;
    let mut signature = Vec::new();
    fetch.fetch(&published::signature_url(&url), MAX_SIGNATURE, CATALOG_TIMEOUT, &mut signature, &mut |_| {})?;
    let signature = String::from_utf8_lossy(&signature).into_owned();
    let catalog = Published::verify(&bytes, &signature, trusted)?;
    if let Some(old) = kept(paths, trusted).filter(|old| catalog.serial < old.serial) {
        return err(format!("The server's catalog is older than this unit's ({} < {})", catalog.serial, old.serial));
    }
    if let Err(e) = keep(paths, &bytes, &signature) {
        eprintln!("getapps: keeping the catalog: {e}");
    }
    Ok(catalog)
}

/// What Get apps offers for an entry, given the version installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    Install,
    Update,
    /// Installed, and no newer.
    Current,
    /// Needs this launcher version or newer.
    NeedsLauncher(String),
    /// For another device.
    NotHere,
}

pub fn offer(entry: &Entry, installed: Option<&Version>) -> Offer {
    if !entry.for_this_device() {
        return Offer::NotHere;
    }
    let newer = installed.is_none_or(|installed| entry.version > *installed);
    if newer && !entry.runs_on_this_launcher() {
        let min = entry.min_launcher.as_ref().map(ToString::to_string).unwrap_or_default();
        return Offer::NeedsLauncher(min);
    }
    match installed {
        None => Offer::Install,
        Some(_) if newer => Offer::Update,
        Some(_) => Offer::Current,
    }
}

/// A writer that hashes what goes through it.
struct Hashing<W> {
    inner: W,
    sha: Sha256,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(bytes)?;
        self.sha.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Downloads `entry`'s package, checks its size and hash against the
/// catalog's, and installs it with its signature required. The download is
/// removed after, whatever happens.
pub fn get(
    fetch: &dyn Fetch,
    paths: &Paths,
    layout: &Layout,
    entry: &Entry,
    trusted: &[VerifyingKey],
    progress: &mut dyn FnMut(u64),
) -> Result<Installed> {
    if entry.kind != Kind::App {
        return err("The launcher is updated over SSH for now");
    }
    if !entry.for_this_device() {
        return err(format!("{} is not for this unit", entry.name));
    }
    if !entry.runs_on_this_launcher() {
        let min = entry.min_launcher.as_ref().map(ToString::to_string).unwrap_or_default();
        return err(format!("Needs launcher {min}"));
    }
    fs::create_dir_all(&paths.download).map_err(|e| written(&e))?;
    let file = paths.download.join(format!("{}.nestapp", entry.id));
    let result = download_and_install(fetch, &file, layout, entry, trusted, progress);
    let _ = fs::remove_file(&file);
    result
}

fn download_and_install(
    fetch: &dyn Fetch,
    file: &Path,
    layout: &Layout,
    entry: &Entry,
    trusted: &[VerifyingKey],
    progress: &mut dyn FnMut(u64),
) -> Result<Installed> {
    let mut out = Hashing { inner: File::create(file).map_err(|e| written(&e))?, sha: Sha256::new() };
    let size = fetch.fetch(&entry.url, entry.size, PACKAGE_TIMEOUT, &mut out, progress)?;
    if size != entry.size {
        return err("The download is not the size the catalog says");
    }
    let Hashing { inner, sha } = out;
    let sha256: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sha256 != entry.sha256 {
        return err("The download is not the package the catalog names");
    }
    inner.sync_all().map_err(|e| written(&e))?;
    drop(inner);
    let source = File::open(file).map_err(|e| Error(format!("{}: {e}", file.display())))?;
    let installed = store::install(layout, source, trusted, true)?;
    if installed.id != entry.id.as_str() {
        eprintln!("getapps: {} installed {}", entry.id, installed.id);
    }
    Ok(installed)
}

/// What the screen asks of the worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Refresh,
    Get(Box<Entry>),
    Remove(String),
}

/// What the worker tells the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// A fetch ended: the catalog, or why not.
    Catalog(std::result::Result<Published, String>),
    /// Bytes of `id`'s package downloaded so far.
    Progress { id: String, done: u64 },
    /// `id`'s package is downloaded and being installed.
    Installing(String),
    /// A get or remove ended: what was done, or why not.
    Done { id: String, result: std::result::Result<String, String> },
}

/// The thread that fetches, downloads, installs and removes, one thing at a
/// time, so the screen's loop never waits on the network or the disk.
pub struct Worker {
    commands: std::sync::mpsc::Sender<Command>,
    reports: std::sync::mpsc::Receiver<Report>,
}

/// The least time between two progress reports.
const PROGRESS_EVERY: Duration = Duration::from_millis(150);

impl Worker {
    pub fn spawn(
        fetch: Box<dyn Fetch + Send>,
        paths: Paths,
        layout: Layout,
        trusted: Vec<VerifyingKey>,
        clock: fn() -> SystemTime,
    ) -> Worker {
        let (commands, inbox) = std::sync::mpsc::channel::<Command>();
        let (outbox, reports) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for command in inbox {
                let report = match command {
                    Command::Refresh => {
                        Report::Catalog(refresh(fetch.as_ref(), &paths, &trusted, clock()).map_err(|e| e.to_string()))
                    }
                    Command::Get(entry) => {
                        let id = entry.id.to_string();
                        let mut last = std::time::Instant::now();
                        let mut progress = |done: u64| {
                            if done == entry.size || last.elapsed() >= PROGRESS_EVERY {
                                last = std::time::Instant::now();
                                let _ = outbox.send(Report::Progress { id: id.clone(), done });
                                if done == entry.size {
                                    let _ = outbox.send(Report::Installing(id.clone()));
                                }
                            }
                        };
                        let result = get(fetch.as_ref(), &paths, &layout, &entry, &trusted, &mut progress)
                            .map(|installed| installed.version)
                            .map_err(|e| e.to_string());
                        Report::Done { id, result }
                    }
                    Command::Remove(id) => {
                        let result = store::remove(&layout, &id, false).map(|()| String::new()).map_err(|e| e.0);
                        Report::Done { id, result }
                    }
                };
                if outbox.send(report).is_err() {
                    return;
                }
            }
        });
        Worker { commands, reports }
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// The next report, if one is waiting.
    pub fn try_recv(&self) -> Option<Report> {
        self.reports.try_recv().ok()
    }
}

/// A folder standing in for the server, for the simulator: a URL is
/// answered with the file in the folder named as the URL's last part.
pub struct Folder(pub PathBuf);

impl Fetch for Folder {
    fn fetch(
        &self,
        url: &str,
        max: u64,
        _timeout: Duration,
        out: &mut dyn Write,
        progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let name = url.rsplit('/').next().unwrap_or(url);
        let mut file = File::open(self.0.join(name)).map_err(|_| Error(NOT_FOUND.into()))?;
        copy_limited(&mut file, max, out, progress)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::package::pack::{pack, Input};
    use crate::package::Channel;

    /// URLs and their bodies; records what was asked.
    #[derive(Default)]
    struct Fake {
        bodies: HashMap<String, Vec<u8>>,
        asked: RefCell<Vec<String>>,
    }

    impl Fetch for Fake {
        fn fetch(
            &self,
            url: &str,
            max: u64,
            _timeout: Duration,
            out: &mut dyn Write,
            progress: &mut dyn FnMut(u64),
        ) -> Result<u64> {
            self.asked.borrow_mut().push(url.to_owned());
            let Some(body) = self.bodies.get(url) else { return err(NOT_FOUND) };
            copy_limited(&mut &body[..], max, out, progress)
        }
    }

    const NOW: u64 = CLOCK_FLOOR + 86_400;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW)
    }

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[9; 32])
    }

    fn layout() -> (tempfile::TempDir, Layout, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout { apps: dir.path().join("apps"), programs: dir.path().join("programs") };
        fs::create_dir_all(&layout.apps).unwrap();
        fs::create_dir_all(&layout.programs).unwrap();
        let paths = Paths::of(&layout);
        (dir, layout, paths)
    }

    fn package(version: &str, key: Option<&SigningKey>) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let app = format!(r#"{{"id":"hello","name":"Hello","version":"{version}","exec":"bin/hello"}}"#);
        fs::write(root.join("app.json"), app).unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        fs::write(root.join("bin/hello"), format!("program {version}")).unwrap();
        let mut out = Vec::new();
        pack(&Input { folder: root.to_path_buf(), programs: vec![] }, key, &mut out).unwrap();
        out
    }

    /// A server with `hello` at `version` published, signed by `key`, at
    /// catalog serial `serial`.
    fn server(version: &str, serial: u64) -> (Fake, Published) {
        let bytes = package(version, Some(&key()));
        let mut entry = Entry::for_published_package(&bytes, &key().verifying_key(), Channel::Beta).unwrap();
        entry.url = format!("https://files.test/hello-{version}.nestapp");
        let mut catalog = Published { serial: serial - 1, ..Published::default() };
        catalog.put(entry.clone()).unwrap();
        let (json, signature) = catalog.signed(&key());
        let mut fake = Fake::default();
        fake.bodies.insert(published::catalog_url(), json);
        fake.bodies.insert(published::signature_url(&published::catalog_url()), signature.into_bytes());
        fake.bodies.insert(entry.url.clone(), bytes);
        (fake, catalog)
    }

    #[test]
    fn a_catalog_is_fetched_checked_and_kept() {
        let (_dir, _layout, paths) = layout();
        let (fake, catalog) = server("1.0", 5);
        let trusted = [key().verifying_key()];
        assert_eq!(kept(&paths, &trusted), None);
        assert_eq!(refresh(&fake, &paths, &trusted, now()).unwrap(), catalog);
        assert_eq!(kept(&paths, &trusted), Some(catalog));
        // Kept only while its signature holds.
        assert_eq!(kept(&paths, &[SigningKey::from_bytes(&[1; 32]).verifying_key()]), None);
    }

    #[test]
    fn an_older_catalog_than_the_kept_one_is_refused() {
        let (_dir, _layout, paths) = layout();
        let trusted = [key().verifying_key()];
        refresh(&server("1.1", 6).0, &paths, &trusted, now()).unwrap();
        let error = refresh(&server("1.0", 5).0, &paths, &trusted, now()).unwrap_err();
        assert!(error.0.contains("older"), "{error}");
        assert_eq!(kept(&paths, &trusted).unwrap().serial, 6);
        refresh(&server("1.1", 6).0, &paths, &trusted, now()).unwrap();
    }

    #[test]
    fn a_catalog_signed_by_another_key_is_refused() {
        let (_dir, _layout, paths) = layout();
        let other = [SigningKey::from_bytes(&[1; 32]).verifying_key()];
        assert!(refresh(&server("1.0", 1).0, &paths, &other, now()).is_err());
        assert!(!paths.kept.exists());
    }

    #[test]
    fn nothing_is_fetched_before_the_clock_is_set() {
        let (_dir, _layout, paths) = layout();
        let (fake, _) = server("1.0", 1);
        let error = refresh(&fake, &paths, &[key().verifying_key()], UNIX_EPOCH).unwrap_err();
        assert_eq!(error.0, NO_CLOCK);
        assert!(fake.asked.borrow().is_empty());
    }

    #[test]
    fn no_catalog_on_the_server_is_nothing_published_yet() {
        let (_dir, _layout, paths) = layout();
        let error = refresh(&Fake::default(), &paths, &[key().verifying_key()], now()).unwrap_err();
        assert_eq!(error.0, "No apps published yet");
    }

    #[test]
    fn a_url_file_names_another_catalog() {
        let (_dir, _layout, paths) = layout();
        assert_eq!(paths.catalog_url(), published::catalog_url());
        fs::write(&paths.url_file, "https://test.example/c/catalog.json\n").unwrap();
        assert_eq!(paths.catalog_url(), "https://test.example/c/catalog.json");
    }

    #[test]
    fn an_app_is_downloaded_checked_and_installed_with_its_signature() {
        let (_dir, layout, paths) = layout();
        let (fake, catalog) = server("1.0", 1);
        let trusted = [key().verifying_key()];
        let mut seen = 0;
        let installed = get(&fake, &paths, &layout, &catalog.apps[0], &trusted, &mut |n| seen = n).unwrap();
        assert_eq!((installed.id.as_str(), installed.version.as_str()), ("hello", "1.0"));
        assert_eq!(seen, catalog.apps[0].size);
        assert_eq!(fs::read(layout.programs.join("hello/bin/hello")).unwrap(), b"program 1.0");
        assert_eq!(fs::read_dir(&paths.download).unwrap().count(), 0);
    }

    #[test]
    fn a_download_that_is_not_the_catalogs_package_is_not_installed() {
        let (_dir, layout, paths) = layout();
        let (mut fake, catalog) = server("1.0", 1);
        let trusted = [key().verifying_key()];
        let entry = &catalog.apps[0];

        let mut other = package("1.0", Some(&key()));
        other.truncate(entry.size as usize - 1);
        fake.bodies.insert(entry.url.clone(), other);
        let error = get(&fake, &paths, &layout, entry, &trusted, &mut |_| {}).unwrap_err();
        assert!(error.0.contains("size"), "{error}");

        let mut longer = fake.bodies[&entry.url].clone();
        longer.extend_from_slice(b"xx");
        fake.bodies.insert(entry.url.clone(), longer);
        let error = get(&fake, &paths, &layout, entry, &trusted, &mut |_| {}).unwrap_err();
        assert!(error.0.contains("bigger"), "{error}");

        let mut changed = entry.clone();
        changed.sha256 = "0".repeat(64);
        fake.bodies.insert(entry.url.clone(), package("1.0", Some(&key())));
        let error = get(&fake, &paths, &layout, &changed, &trusted, &mut |_| {}).unwrap_err();
        assert!(error.0.contains("not the package"), "{error}");

        assert!(!layout.programs.join("hello").exists());
        assert_eq!(fs::read_dir(&paths.download).unwrap().count(), 0);
    }

    #[test]
    fn an_unsigned_package_is_not_installed_even_when_its_hash_matches() {
        let (_dir, layout, paths) = layout();
        let (mut fake, catalog) = server("1.0", 1);
        let unsigned = package("1.0", None);
        let mut entry = catalog.apps[0].clone();
        entry.size = unsigned.len() as u64;
        entry.sha256 = Sha256::digest(&unsigned).iter().map(|b| format!("{b:02x}")).collect();
        fake.bodies.insert(entry.url.clone(), unsigned);
        assert!(get(&fake, &paths, &layout, &entry, &[key().verifying_key()], &mut |_| {}).is_err());
        assert!(!layout.programs.join("hello").exists());
    }

    #[test]
    fn the_worker_fetches_installs_and_removes_in_turn() {
        let (_dir, layout, paths) = layout();
        let (fake, catalog) = server("1.0", 1);
        let folder = tempfile::tempdir().unwrap();
        for (url, body) in &fake.bodies {
            fs::write(folder.path().join(url.rsplit('/').next().unwrap()), body).unwrap();
        }
        let worker = Worker::spawn(
            Box::new(Folder(folder.path().to_path_buf())),
            paths,
            layout.clone(),
            vec![key().verifying_key()],
            now,
        );
        worker.send(Command::Refresh);
        worker.send(Command::Get(Box::new(catalog.apps[0].clone())));
        worker.send(Command::Remove("hello".into()));
        let mut reports = Vec::new();
        while reports.len() < 20 {
            match worker.reports.recv_timeout(Duration::from_secs(10)) {
                Ok(report @ Report::Done { .. }) if reports.iter().any(|r| matches!(r, Report::Done { .. })) => {
                    reports.push(report);
                    break;
                }
                Ok(report) => reports.push(report),
                Err(e) => panic!("{e}: {reports:?}"),
            }
        }
        assert_eq!(reports[0], Report::Catalog(Ok(catalog.clone())));
        let size = catalog.apps[0].size;
        assert!(reports.contains(&Report::Progress { id: "hello".into(), done: size }), "{reports:?}");
        assert!(reports.contains(&Report::Installing("hello".into())));
        let done: Vec<&Report> = reports.iter().filter(|r| matches!(r, Report::Done { .. })).collect();
        assert_eq!(done[0], &Report::Done { id: "hello".into(), result: Ok("1.0".into()) });
        assert_eq!(done[1], &Report::Done { id: "hello".into(), result: Ok(String::new()) });
        assert!(!layout.apps.join("hello").exists());
    }

    #[test]
    fn offers_follow_the_installed_version_device_and_launcher() {
        let (_, catalog) = server("1.2", 1);
        let mut entry = catalog.apps[0].clone();
        let v = |text| Version::parse(text).unwrap();
        assert_eq!(offer(&entry, None), Offer::Install);
        assert_eq!(offer(&entry, Some(&v("1.1"))), Offer::Update);
        assert_eq!(offer(&entry, Some(&v("1.2.0"))), Offer::Current);
        assert_eq!(offer(&entry, Some(&v("2"))), Offer::Current);
        entry.min_launcher = Some(v("999"));
        assert_eq!(offer(&entry, Some(&v("1.1"))), Offer::NeedsLauncher("999".into()));
        assert_eq!(offer(&entry, Some(&v("1.2"))), Offer::Current);
        entry.devices = Some(vec!["other".into()]);
        assert_eq!(offer(&entry, None), Offer::NotHere);
    }
}

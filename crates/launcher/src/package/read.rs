//! Reading a `.nestapp` into a folder, checking every member against the
//! manifest and the manifest against its signature.
//!
//! Every member is written as it is read, with the running total checked
//! against [`MAX_TOTAL`] on the bytes themselves; the checks that need the
//! whole package follow the last member. Whatever fails, the folder is
//! removed again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use ed25519_dalek::VerifyingKey;
use flate2::read::GzDecoder;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    err, is_no_space, keys, no_space, AppMeta, Error, Id, Result, Version, APP_JSON, MANIFEST, MAX_FILES, MAX_SMALL,
    MAX_TOTAL, SIGNATURE,
};

/// A package read into its folder.
#[derive(Debug)]
pub struct Unpacked {
    pub meta: AppMeta,
    pub manifest: Vec<u8>,
    /// The index in the trusted keys of the key that signed it.
    pub signer: Option<usize>,
}

/// What a package's signature must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signatures {
    /// Signed by one of the trusted keys.
    Require,
    /// Unsigned, or signed by one of the trusted keys.
    IfPresent,
    /// Unsigned, or signed in a readable way by any key: the signature is
    /// not matched against keys. Every other check still runs.
    Ignore,
}

/// The deepest a member's path goes, in components.
const MAX_DEPTH: usize = 8;
/// The longest GNU long name, in bytes.
const MAX_LONG_NAME: u64 = 4096;
const EXECUTABLE: u32 = 0o755;
const PLAIN: u32 = 0o644;

#[cfg(test)]
thread_local! {
    /// For tests: when not 0, writing a member fails as a full volume does
    /// once the member passes this many bytes. Per thread, so that other
    /// tests unpacking at the same time are not touched.
    pub(crate) static FAIL_AFTER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Reads the package from `source` into `into`, which must not exist yet,
/// and checks it: only regular files at plain relative paths, each once and
/// listed in the manifest with its hash and mode, `app.json` agreeing with
/// the manifest, and the signature, if any, by one of `trusted`. Members
/// get their manifest mode (`manifest.json` and `manifest.sig` 0644), and
/// everything is synced. On an error `into` is removed; a full volume is
/// said as such, naming the app once its manifest has been read.
pub fn unpack(source: impl Read, into: &Path, trusted: &[VerifyingKey], require_signature: bool) -> Result<Unpacked> {
    let policy = if require_signature { Signatures::Require } else { Signatures::IfPresent };
    unpack_with(source, into, trusted, policy)
}

/// [`unpack`] with the signature policy spelled out.
pub fn unpack_with(source: impl Read, into: &Path, trusted: &[VerifyingKey], policy: Signatures) -> Result<Unpacked> {
    std::fs::create_dir(into).map_err(|e| Error(format!("{}: {e}", into.display())))?;
    let result = unpack_into(source, into, trusted, policy);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(into);
    }
    result
}

fn unpack_into(source: impl Read, into: &Path, trusted: &[VerifyingKey], policy: Signatures) -> Result<Unpacked> {
    let mut total = 0u64;
    let mut written: BTreeMap<String, String> = BTreeMap::new();
    let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
    let (mut manifest, mut signature, mut app_json) = (None, None, None);
    // What a full volume's error names: the manifest's id once it is read.
    let mut app = String::from("the app");
    let failed = |app: &str, path: &str, e: io::Error| {
        if is_no_space(&e) {
            no_space(app)
        } else {
            Error(format!("{path}: {e}"))
        }
    };

    let mut archive = tar::Archive::new(GzDecoder::new(source));
    let mut long_name: Option<Vec<u8>> = None;
    let mut count = 0;
    // Raw, so that GNU long names come here, to be read within a limit, and
    // any other extension header is refused as not a regular file.
    for entry in archive.entries()?.raw(true) {
        let entry = entry?;
        let kind = entry.header().entry_type();
        let size = entry.size();
        if size > MAX_TOTAL - total {
            return err(format!("package too large: more than {MAX_TOTAL} bytes unpacked"));
        }
        if kind.is_gnu_longname() {
            if long_name.is_some() || size > MAX_LONG_NAME {
                return err("bad long name");
            }
            let mut name = Vec::new();
            Counted { inner: entry, total: &mut total }.read_to_end(&mut name)?;
            if name.last() == Some(&0) {
                name.pop();
            }
            long_name = Some(name);
            continue;
        }
        count += 1;
        if count > MAX_FILES {
            return err(format!("too many files: more than {MAX_FILES}"));
        }
        let raw = long_name.take().unwrap_or_else(|| entry.path_bytes().into_owned());
        let directory = kind == tar::EntryType::Directory;
        let path = member_path(&raw, directory)?;
        let mut entry = Counted { inner: entry, total: &mut total };
        if directory {
            io::copy(&mut entry, &mut io::sink())?;
            continue;
        }
        if kind != tar::EntryType::Regular {
            return err(format!("{path}: not a regular file"));
        }
        if written.contains_key(&path) {
            return err(format!("{path}: in the package twice"));
        }
        let target = into.join(&path);
        let mut parent = target.parent().map(Path::to_path_buf);
        while let Some(folder) = parent.filter(|folder| folder.as_path() != into) {
            parent = folder.parent().map(Path::to_path_buf);
            folders.insert(folder);
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| failed(&app, &path, e))?;
        }
        let small = [MANIFEST, SIGNATURE, APP_JSON].contains(&path.as_str());
        let hash = if small {
            if size > MAX_SMALL {
                return err(format!("{path} too large: more than {MAX_SMALL} bytes"));
            }
            let mut bytes = Vec::new();
            entry.by_ref().take(MAX_SMALL + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_SMALL {
                return err(format!("{path} too large: more than {MAX_SMALL} bytes"));
            }
            if path == MANIFEST {
                let id = serde_json::from_slice::<Value>(&bytes)
                    .ok()
                    .and_then(|value| value.get("id").and_then(Value::as_str).and_then(|id| Id::parse(id).ok()));
                if let Some(id) = id {
                    app = id.to_string();
                }
            }
            let hash = write_file(&target, &mut bytes.as_slice()).map_err(|e| failed(&app, &path, e))?;
            match path.as_str() {
                MANIFEST => manifest = Some(bytes),
                SIGNATURE => signature = Some(bytes),
                _ => app_json = Some(bytes),
            }
            hash
        } else {
            write_file(&target, &mut entry).map_err(|e| failed(&app, &path, e))?
        };
        written.insert(path, hash);
    }
    if long_name.is_some() {
        return err("a long name with no member");
    }
    // The rest of the stream holds the end of the tar and gzip's checksum.
    let mut rest = archive.into_inner();
    io::copy(&mut Counted { inner: &mut rest, total: &mut total }, &mut io::sink())?;

    let Some(manifest) = manifest else { return err(format!("no {MANIFEST}")) };
    let Some(app_json) = app_json else { return err(format!("no {APP_JSON}")) };
    let signer = match (signature, policy) {
        (Some(signature), policy) => {
            let untrusted = || Error("signed by a key this launcher does not trust".into());
            let text = std::str::from_utf8(&signature).map_err(|_| untrusted())?;
            if policy == Signatures::Ignore {
                keys::signature_bytes(text).map_err(|_| Error(format!("{SIGNATURE}: not a signature")))?;
                None
            } else {
                Some(keys::signer(&manifest, text, trusted).map_err(|_| untrusted())?)
            }
        }
        (None, Signatures::Require) => return err("unsigned: only signed packages install here"),
        (None, _) => None,
    };

    let value: Value = serde_json::from_slice(&manifest).map_err(|e| Error(format!("{MANIFEST}: {e}")))?;
    let modes = check_manifest(&value, &written)?;
    let meta = AppMeta::parse(&app_json)?;
    let listed = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
    if listed("id") != meta.id.as_str() {
        return err(format!("{APP_JSON}: id {} is not the manifest's {:?}", meta.id, listed("id")));
    }
    if Version::parse(listed("version")).ok().as_ref() != Some(&meta.version) {
        return err(format!("{APP_JSON}: version {} is not the manifest's {:?}", meta.version, listed("version")));
    }
    if modes.get(&meta.exec) != Some(&EXECUTABLE) {
        return err(format!("{APP_JSON}: exec {} is not an executable file of the package", meta.exec));
    }

    for path in written.keys() {
        let mode = modes.get(path).copied().unwrap_or(PLAIN);
        set_mode(&into.join(path), mode).map_err(|e| failed(&app, path, e))?;
    }
    for folder in folders.iter().rev() {
        sync_folder(folder).map_err(|e| failed(&app, &folder.display().to_string(), e))?;
    }
    sync_folder(into).map_err(|e| failed(&app, &into.display().to_string(), e))?;
    Ok(Unpacked { meta, manifest, signer })
}

/// The manifest's checks against what was written: format 1, and its
/// `files` exactly the members other than itself and the signature, each
/// with its SHA-256 and mode 0755 or 0644. Returns each file's mode.
fn check_manifest(value: &Value, written: &BTreeMap<String, String>) -> Result<BTreeMap<String, u32>> {
    if value.get("format").and_then(Value::as_u64) != Some(1) {
        return err(format!("{MANIFEST}: not format 1"));
    }
    let Some(files) = value.get("files").and_then(Value::as_object) else {
        return err(format!("{MANIFEST}: no files"));
    };
    let mut modes = BTreeMap::new();
    for (path, file) in files {
        let Some(hash) = written.get(path).filter(|_| path != MANIFEST && path != SIGNATURE) else {
            return err(format!("{path}: listed in {MANIFEST} but not in the package"));
        };
        if file.get("sha256").and_then(Value::as_str) != Some(hash.as_str()) {
            return err(format!("{path}: its SHA-256 is not the one in {MANIFEST}"));
        }
        let mode = match file.get("mode").and_then(Value::as_u64) {
            Some(mode) if mode == u64::from(EXECUTABLE) || mode == u64::from(PLAIN) => mode as u32,
            _ => return err(format!("{path}: mode in {MANIFEST} must be 493 or 420")),
        };
        modes.insert(path.clone(), mode);
    }
    if let Some(path) =
        written.keys().find(|path| *path != MANIFEST && *path != SIGNATURE && !modes.contains_key(*path))
    {
        return err(format!("{path}: in the package but not listed in {MANIFEST}"));
    }
    Ok(modes)
}

/// A member's path, checked: UTF-8, relative, at most [`MAX_DEPTH`]
/// components, each a plain name (no `.`, `..`, empty component, backslash
/// or control character). A directory's may end in `/`.
fn member_path(raw: &[u8], directory: bool) -> Result<String> {
    let bad = || Error(format!("bad path {:?}", String::from_utf8_lossy(raw)));
    let text = std::str::from_utf8(raw).map_err(|_| bad())?;
    let text = if directory { text.strip_suffix('/').unwrap_or(text) } else { text };
    let parts: Vec<&str> = text.split('/').collect();
    let plain = |part: &&str| {
        !part.is_empty() && *part != "." && *part != ".." && !part.chars().any(|c| c == '\\' || c.is_control())
    };
    if parts.len() > MAX_DEPTH || !parts.iter().all(plain) {
        return Err(bad());
    }
    Ok(text.to_string())
}

/// Writes a new file from `source`, synced, and returns its SHA-256 as hex.
fn write_file(path: &Path, source: &mut impl Read) -> io::Result<String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 << 10];
    #[cfg(test)]
    let mut size = 0u64;
    loop {
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        #[cfg(test)]
        {
            size += read as u64;
            let limit = FAIL_AFTER.with(std::cell::Cell::get);
            if limit != 0 && size > limit {
                return Err(io::ErrorKind::StorageFull.into());
            }
        }
        hasher.update(&buffer[..read]);
        file.write_all(&buffer[..read])?;
    }
    file.sync_all()?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Reads through, adding to a running total and failing once it passes
/// [`MAX_TOTAL`].
struct Counted<'a, R> {
    inner: R,
    total: &'a mut u64,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buffer)?;
        *self.total += read as u64;
        if *self.total > MAX_TOTAL {
            return Err(io::Error::other(format!("package too large: more than {MAX_TOTAL} bytes unpacked")));
        }
        Ok(read)
    }
}

/// Gives a written file its mode, synced.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let file = std::fs::File::open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    file.sync_all()
}

/// Nothing to do: there are no modes, and [`write_file`] synced the
/// contents. (Windows refuses to sync a file opened only for reading.)
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub(super) fn sync_folder(folder: &Path) -> io::Result<()> {
    std::fs::File::open(folder)?.sync_all()
}

#[cfg(not(unix))]
pub(super) fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::path::PathBuf;

    use ed25519_dalek::SigningKey;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use tar::{EntryType, Header};

    use super::super::pack::{pack, Input};
    use super::super::ICON;
    use super::*;

    const APP: &str = r#"{"id":"hello","version":"1.0","exec":"bin/hello"}"#;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A packed `hello`: `app.json`, `icon.png` and `bin/hello`.
    fn packed(key: Option<&SigningKey>) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("app.json"), APP).unwrap();
        std::fs::write(root.join("icon.png"), b"png").unwrap();
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/hello"), b"elf").unwrap();
        let input = Input { folder: root.to_path_buf(), programs: vec![root.join("build/hello")] };
        let mut out = Vec::new();
        pack(&input, key, &mut out).unwrap();
        out
    }

    /// A member written by hand: its name goes into the header as is.
    struct Member<'a> {
        name: &'a str,
        kind: EntryType,
        data: &'a [u8],
        link: Option<&'a str>,
    }

    fn file<'a>(name: &'a str, data: &'a [u8]) -> Member<'a> {
        Member { name, kind: EntryType::Regular, data, link: None }
    }

    fn manifest(app_json: &str, files: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let meta = AppMeta::parse(app_json.as_bytes()).unwrap();
        let files: serde_json::Map<String, serde_json::Value> = files
            .iter()
            .map(|(name, data, mode)| (name.to_string(), json!({ "sha256": hex(&Sha256::digest(data)), "mode": mode })))
            .collect();
        serde_json::to_vec(&json!({
            "format": 1, "id": meta.id.as_str(), "version": meta.version.to_string(), "files": files,
        }))
        .unwrap()
    }

    fn build(members: &[Member]) -> Vec<u8> {
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        for member in members {
            let mut header = Header::new_old();
            let name = member.name.as_bytes();
            header.as_old_mut().name[..name.len()].copy_from_slice(name);
            header.set_entry_type(member.kind);
            header.set_size(member.data.len() as u64);
            header.set_mode(0o755);
            if let Some(link) = member.link {
                header.set_link_name(link).unwrap();
            }
            header.set_cksum();
            tar.append(&header, member.data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// `hello` written by hand, with `extra` added to its members and its
    /// manifest.
    fn by_hand(extra: &[(&str, &[u8])]) -> Vec<u8> {
        let mut listed: Vec<(&str, &[u8], u32)> = vec![(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493)];
        listed.extend(extra.iter().map(|(name, data)| (*name, *data, 420)));
        let manifest = manifest(APP, &listed);
        let mut members = vec![file(MANIFEST, &manifest)];
        members.extend(listed.iter().map(|(name, data, _)| file(name, data)));
        build(&members)
    }

    fn target() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let into = dir.path().join("staging");
        (dir, into)
    }

    fn refused(package: &[u8]) -> Error {
        let (_dir, into) = target();
        let error = unpack(package, &into, &[], false).unwrap_err();
        assert!(!into.exists(), "{error}");
        error
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn a_good_package_unpacks_with_its_modes() {
        let (_dir, into) = target();
        let unpacked = unpack(&packed(None)[..], &into, &[], false).unwrap();
        assert_eq!(unpacked.meta.id.as_str(), "hello");
        assert_eq!(unpacked.signer, None);
        assert_eq!(std::fs::read(into.join(MANIFEST)).unwrap(), unpacked.manifest);
        assert_eq!(std::fs::read(into.join("bin/hello")).unwrap(), b"elf");
        assert_eq!(std::fs::read(into.join(APP_JSON)).unwrap(), APP.as_bytes());
        assert_eq!(std::fs::read(into.join(ICON)).unwrap(), b"png");
        #[cfg(unix)]
        {
            assert_eq!(mode(&into.join("bin/hello")), 0o755);
            assert_eq!(mode(&into.join(APP_JSON)), 0o644);
            assert_eq!(mode(&into.join(MANIFEST)), 0o644);
        }
    }

    #[test]
    fn a_signed_package_names_its_signer() {
        let (k0, k1) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let trusted = [k0.verifying_key(), k1.verifying_key()];
        let (_dir, into) = target();
        let unpacked = unpack(&packed(Some(&k1))[..], &into, &trusted, true).unwrap();
        assert_eq!(unpacked.signer, Some(1));
        assert!(into.join(SIGNATURE).is_file());
    }

    #[test]
    fn an_unsigned_package_is_refused_where_signatures_are_required() {
        let trusted = [SigningKey::from_bytes(&[1; 32]).verifying_key()];
        let (_dir, into) = target();
        let error = unpack(&packed(None)[..], &into, &trusted, true).unwrap_err();
        assert_eq!(error.0, "unsigned: only signed packages install here");
        assert!(!into.exists());
    }

    #[test]
    fn a_signature_by_an_untrusted_key_is_refused_even_when_not_required() {
        let trusted = [SigningKey::from_bytes(&[1; 32]).verifying_key()];
        let package = packed(Some(&SigningKey::from_bytes(&[9; 32])));
        for required in [false, true] {
            let (_dir, into) = target();
            let error = unpack(&package[..], &into, &trusted, required).unwrap_err();
            assert_eq!(error.0, "signed by a key this launcher does not trust");
            assert!(!into.exists());
        }
    }

    #[test]
    fn hostile_paths_are_refused() {
        for path in ["../x", "/etc/x", "bin/../../x", "a/b/c/d/e/f/g/h/i", "./x", "bin//x", "bin/x/"] {
            let (dir, into) = target();
            let error = unpack(&by_hand(&[(path, b"x")])[..], &into, &[], false).unwrap_err();
            assert!(!into.exists(), "{path}: {error}");
            assert!(!dir.path().join("x").exists(), "{path}");
            assert!(error.0.contains(path), "{path}: {error}");
        }
        // The same package with a plain path unpacks.
        let (_dir, into) = target();
        unpack(&by_hand(&[("a/b/c/d/e/f/g/h", b"x")])[..], &into, &[], false).unwrap();
    }

    #[test]
    fn long_names_are_read_up_to_a_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let deep = format!("bin/{}/{}", "a".repeat(80), "b".repeat(80));
        std::fs::write(root.join("app.json"), APP).unwrap();
        std::fs::create_dir_all(root.join(&deep)).unwrap();
        std::fs::write(root.join(&deep).join("data"), b"d").unwrap();
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/hello"), b"elf").unwrap();
        let input = Input { folder: root.to_path_buf(), programs: vec![root.join("build/hello")] };
        let mut package = Vec::new();
        pack(&input, None, &mut package).unwrap();
        let (_dir, into) = target();
        unpack(&package[..], &into, &[], false).unwrap();
        assert_eq!(std::fs::read(into.join(&deep).join("data")).unwrap(), b"d");

        let name = vec![b'a'; 5000];
        let mut long = Header::new_gnu();
        long.as_gnu_mut().unwrap().name[..13].copy_from_slice(b"././@LongLink");
        long.set_entry_type(EntryType::GNULongName);
        long.set_size(name.len() as u64);
        long.set_cksum();
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        tar.append(&long, &name[..]).unwrap();
        let mut header = Header::new_gnu();
        header.set_path("x").unwrap();
        header.set_cksum();
        tar.append(&header, &b""[..]).unwrap();
        refused(&tar.into_inner().unwrap().finish().unwrap());
    }

    #[test]
    fn links_and_devices_are_refused() {
        let manifest = manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"", 493)]);
        for (kind, link) in
            [(EntryType::Symlink, Some("/bin/sh")), (EntryType::Link, Some("app.json")), (EntryType::Char, None)]
        {
            let package = build(&[
                file(MANIFEST, &manifest),
                file(APP_JSON, APP.as_bytes()),
                Member { name: "bin/hello", kind, data: b"", link },
            ]);
            let error = refused(&package);
            assert!(error.0.contains("bin/hello"), "{kind:?}: {error}");
        }
    }

    #[test]
    fn a_file_the_manifest_does_not_list_is_refused() {
        let manifest = manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let package = build(&[
            file(MANIFEST, &manifest),
            file(APP_JSON, APP.as_bytes()),
            file("bin/hello", b"elf"),
            file("bin/extra", b"x"),
        ]);
        assert!(refused(&package).0.contains("bin/extra"));
    }

    #[test]
    fn a_file_whose_hash_differs_is_refused() {
        let manifest = manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let package = build(&[file(MANIFEST, &manifest), file(APP_JSON, APP.as_bytes()), file("bin/hello", b"evil")]);
        assert!(refused(&package).0.contains("bin/hello"));
    }

    #[test]
    fn a_listed_file_that_is_missing_is_refused() {
        let manifest =
            manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493), ("bin/data", b"d", 420)]);
        let package = build(&[file(MANIFEST, &manifest), file(APP_JSON, APP.as_bytes()), file("bin/hello", b"elf")]);
        assert!(refused(&package).0.contains("bin/data"));
    }

    #[test]
    fn the_same_path_twice_is_refused() {
        let manifest = manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let package = build(&[
            file(MANIFEST, &manifest),
            file(APP_JSON, APP.as_bytes()),
            file("bin/hello", b"elf"),
            file("bin/hello", b"elf"),
        ]);
        assert!(refused(&package).0.contains("bin/hello"));
    }

    #[test]
    fn a_package_larger_than_the_limit_is_refused() {
        // Compressed as it is read, so neither the package nor its member
        // is ever whole in memory or on disk.
        let size = MAX_TOTAL + 1;
        let mut header = Header::new_gnu();
        header.set_path("bin/big").unwrap();
        header.set_size(size);
        header.set_mode(0o644);
        header.set_cksum();
        let padding = (512 - size % 512) % 512;
        let tar =
            std::io::Cursor::new(header.as_bytes().to_vec()).chain(std::io::repeat(0).take(size + padding + 1024));
        let package = flate2::read::GzEncoder::new(tar, Compression::fast());

        let (_dir, into) = target();
        let error = unpack(package, &into, &[], false).unwrap_err();
        assert!(error.0.contains("too large"), "{error}");
        assert!(!into.exists());
    }

    #[test]
    fn data_past_the_end_of_the_tar_counts_towards_the_limit() {
        let mut tar = Vec::new();
        flate2::read::GzDecoder::new(&by_hand(&[])[..]).read_to_end(&mut tar).unwrap();
        let long = std::io::Cursor::new(tar).chain(std::io::repeat(0).take(MAX_TOTAL + 1));
        let package = flate2::read::GzEncoder::new(long, Compression::fast());
        let (_dir, into) = target();
        let error = unpack(package, &into, &[], false).unwrap_err();
        assert!(error.0.contains("too large"), "{error}");
        assert!(!into.exists());
    }

    #[test]
    fn more_than_the_most_entries_is_refused() {
        // The manifest, app.json and bin/hello, and folders: a manifest
        // listing a file for each would pass its own limit first.
        let manifest = manifest(APP, &[(APP_JSON, APP.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let names: Vec<String> = (0..MAX_FILES - 2).map(|n| format!("bin/d{n}/")).collect();
        let package = |folders: &[String]| {
            let mut members =
                vec![file(MANIFEST, &manifest), file(APP_JSON, APP.as_bytes()), file("bin/hello", b"elf")];
            members.extend(folders.iter().map(|name| Member {
                name,
                kind: EntryType::Directory,
                data: b"",
                link: None,
            }));
            build(&members)
        };
        let error = refused(&package(&names));
        assert!(error.0.contains("too many files"), "{error}");
        let (_dir, into) = target();
        unpack(&package(&names[1..])[..], &into, &[], false).unwrap();
    }

    #[test]
    fn an_app_json_over_the_small_limit_is_refused() {
        let pad = "x".repeat(MAX_SMALL as usize);
        let big = format!(r#"{{"id":"hello","version":"1.0","exec":"bin/hello","pad":"{pad}"}}"#);
        let manifest = manifest(&big, &[(APP_JSON, big.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let package = build(&[file(MANIFEST, &manifest), file(APP_JSON, big.as_bytes()), file("bin/hello", b"elf")]);
        let error = refused(&package);
        assert!(error.0.contains("app.json too large"), "{error}");
    }

    #[test]
    fn app_json_and_manifest_must_agree() {
        let newer = r#"{"id":"hello","version":"1.1","exec":"bin/hello"}"#;
        let manifest = manifest(APP, &[(APP_JSON, newer.as_bytes(), 420), ("bin/hello", b"elf", 493)]);
        let package = build(&[file(MANIFEST, &manifest), file(APP_JSON, newer.as_bytes()), file("bin/hello", b"elf")]);
        assert!(refused(&package).0.contains("version"));
    }

    #[test]
    fn rubbish_is_refused() {
        let good = packed(None);
        for rubbish in [&b"not a package"[..], b"", &good[..good.len() / 2], &good[..good.len() - 4]] {
            refused(rubbish);
        }
    }
}

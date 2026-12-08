//! Building a `.nestapp`: the app's folder and programs into one gzip tar,
//! with a manifest of every member's hash and mode, signed if given a key.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::{err, keys, AppMeta, Error, Result, Source, APP_JSON, ICON, MANIFEST, SIGNATURE};

/// What goes into a package.
pub struct Input {
    /// Holds `app.json`, optionally `icon.png`, and optionally `bin/`.
    pub folder: PathBuf,
    /// Programs, each stored as `bin/<file name>`.
    pub programs: Vec<PathBuf>,
}

const EXECUTABLE: u32 = 0o755;
const PLAIN: u32 = 0o644;

/// Writes the package to `out` and returns what `app.json` says.
///
/// Members: `app.json` and `icon.png` from the folder, each program at
/// `bin/<file name>`, and every file under the folder's `bin/` at its own
/// relative path; `bin/` files are mode 0755, the others 0644. The manifest
/// goes first, then the signature (if there is a key), then the members in
/// sorted order.
pub fn pack(input: &Input, key: Option<&SigningKey>, out: impl Write) -> Result<AppMeta> {
    pack_from(input, None, None, key, out)
}

/// [`pack`], with `source` recorded and the version given `build` as its
/// fourth number in the package's `app.json` (the folder's own is left as
/// it is).
pub fn pack_from(
    input: &Input,
    source: Option<&Source>,
    build: Option<u32>,
    key: Option<&SigningKey>,
    out: impl Write,
) -> Result<AppMeta> {
    let mut app_json = std::fs::read(input.folder.join(APP_JSON))
        .map_err(|e| Error(format!("{}: {e}", input.folder.join(APP_JSON).display())))?;
    let folder_meta = AppMeta::parse(&app_json)?;
    if source.is_some() || build.is_some() {
        let mut value: Value = serde_json::from_slice(&app_json).map_err(|e| Error(format!("{APP_JSON}: {e}")))?;
        if let Some(source) = source {
            value["source"] = source.to_json();
        }
        if let Some(build) = build {
            value["version"] = Value::String(folder_meta.version.with_build(build)?.to_string());
        }
        app_json = serde_json::to_vec_pretty(&value).map_err(|e| Error(e.to_string()))?;
        app_json.push(b'\n');
    }
    let meta = AppMeta::parse(&app_json)?;

    let mut sources: BTreeMap<String, (PathBuf, u32)> = BTreeMap::new();
    let mut add = |path: String, source: PathBuf, mode: u32| -> Result<()> {
        if sources.insert(path.clone(), (source, mode)).is_some() {
            return err(format!("two files for {path}"));
        }
        Ok(())
    };
    add(APP_JSON.into(), input.folder.join(APP_JSON), PLAIN)?;
    if input.folder.join(ICON).is_file() {
        add(ICON.into(), input.folder.join(ICON), PLAIN)?;
    }
    for program in &input.programs {
        let name = program
            .file_name()
            .and_then(|name| name.to_str())
            .map_or_else(|| err(format!("{}: not a file name", program.display())), Ok)?;
        add(format!("bin/{name}"), program.clone(), EXECUTABLE)?;
    }
    let bin = input.folder.join("bin");
    if bin.is_dir() {
        let mut found = Vec::new();
        walk(&bin, "bin", &mut found)?;
        for (path, source) in found {
            add(path, source, EXECUTABLE)?;
        }
    }
    if !sources.contains_key(&meta.exec) {
        return err(format!("{APP_JSON}: exec {} is not in the package", meta.exec));
    }

    let mut contents = Vec::new();
    let mut files = Map::new();
    for (path, (source, mode)) in &sources {
        let bytes = if path == APP_JSON {
            app_json.clone()
        } else {
            std::fs::read(source).map_err(|e| Error(format!("{}: {e}", source.display())))?
        };
        files.insert(path.clone(), json!({ "sha256": hex(&Sha256::digest(&bytes)), "mode": mode }));
        contents.push((path.clone(), bytes, *mode));
    }
    let manifest = serde_json::to_vec_pretty(&json!({
        "format": 1,
        "id": meta.id.as_str(),
        "version": meta.version.to_string(),
        "files": files,
    }))
    .map_err(|e| Error(e.to_string()))?;

    let mut tar = tar::Builder::new(GzEncoder::new(out, Compression::default()));
    append(&mut tar, MANIFEST, &manifest, PLAIN)?;
    if let Some(key) = key {
        append(&mut tar, SIGNATURE, keys::sign(key, &manifest).as_bytes(), PLAIN)?;
    }
    for (path, bytes, mode) in &contents {
        append(&mut tar, path, bytes, *mode)?;
    }
    tar.into_inner()?.finish()?;
    Ok(meta)
}

/// Every file under `dir`, with its path in the package.
fn walk(dir: &Path, prefix: &str, found: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().map_or_else(|| err(format!("{}: not valid text", entry.path().display())), Ok)?;
        let path = format!("{prefix}/{name}");
        if entry.path().is_dir() {
            walk(&entry.path(), &path, found)?;
        } else {
            found.push((path, entry.path()));
        }
    }
    Ok(())
}

fn append<W: Write>(tar: &mut tar::Builder<W>, path: &str, bytes: &[u8], mode: u32) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(mode);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    header.set_entry_type(tar::EntryType::Regular);
    tar.append_data(&mut header, path, bytes)?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    const APP: &str = r#"{"id":"hello","version":"1.0","exec":"bin/hello"}"#;

    fn unpack(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        archive
            .entries()
            .unwrap()
            .map(|entry| {
                let mut entry = entry.unwrap();
                let path = entry.path().unwrap().to_string_lossy().into_owned();
                let mut data = Vec::new();
                entry.read_to_end(&mut data).unwrap();
                (path, data)
            })
            .collect()
    }

    fn folder(app_json: &str) -> (tempfile::TempDir, Input) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("app.json"), app_json).unwrap();
        std::fs::write(root.join("icon.png"), b"png").unwrap();
        std::fs::create_dir(root.join("bin")).unwrap();
        std::fs::write(root.join("bin/data.txt"), b"data").unwrap();
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/hello"), b"elf").unwrap();
        let input = Input { folder: root.to_path_buf(), programs: vec![root.join("build/hello")] };
        (dir, input)
    }

    #[test]
    fn a_packed_app_lists_every_member_with_its_hash_and_mode() {
        let (_dir, input) = folder(APP);
        let mut out = Vec::new();
        let meta = pack(&input, None, &mut out).unwrap();
        assert_eq!(meta.id.as_str(), "hello");

        let members = unpack(&out);
        let names: Vec<&str> = members.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["manifest.json", "app.json", "bin/data.txt", "bin/hello", "icon.png"]);

        let manifest: serde_json::Value = serde_json::from_slice(&members[0].1).unwrap();
        assert_eq!(
            (manifest["format"].as_u64(), manifest["id"].as_str(), manifest["version"].as_str()),
            (Some(1), Some("hello"), Some("1.0"))
        );
        let files = manifest["files"].as_object().unwrap();
        assert_eq!(files.len(), 4);
        for (name, data) in &members[1..] {
            let mode = if name.starts_with("bin/") { 493 } else { 420 };
            assert_eq!(files[name]["sha256"].as_str().unwrap(), hex(&Sha256::digest(data)), "{name}");
            assert_eq!(files[name]["mode"].as_u64(), Some(mode), "{name}");
        }
    }

    #[test]
    fn a_signed_package_verifies_against_its_key_only() {
        let (_dir, input) = folder(APP);
        let key = SigningKey::from_bytes(&[7; 32]);
        let other = SigningKey::from_bytes(&[8; 32]).verifying_key();
        let mut out = Vec::new();
        pack(&input, Some(&key), &mut out).unwrap();

        let members = unpack(&out);
        assert_eq!(members[1].0, "manifest.sig");
        let (manifest, signature) = (&members[0].1, std::str::from_utf8(&members[1].1).unwrap());
        assert_eq!(keys::signer(manifest, signature, &[other, key.verifying_key()]), Ok(1));
        assert!(keys::signer(manifest, signature, &[other]).is_err());
    }

    #[test]
    fn a_source_is_recorded_in_the_packaged_app_json_only() {
        let (_dir, input) = folder(APP);
        let source = Source { branch: "main".into(), commit: "abc".into() };
        let mut out = Vec::new();
        let meta = pack_from(&input, Some(&source), None, None, &mut out).unwrap();
        assert_eq!(meta.source.as_ref(), Some(&source));
        let members = unpack(&out);
        let (_, app_json) = members.iter().find(|(name, _)| name == "app.json").unwrap();
        assert_eq!(AppMeta::parse(app_json).unwrap().source, Some(source));
        let manifest: serde_json::Value = serde_json::from_slice(&members[0].1).unwrap();
        assert_eq!(manifest["files"]["app.json"]["sha256"].as_str().unwrap(), hex(&Sha256::digest(app_json)));
        assert_eq!(std::fs::read_to_string(input.folder.join("app.json")).unwrap(), APP);
    }

    #[test]
    fn packing_refuses_an_exec_it_does_not_hold() {
        let (_dir, input) = folder(r#"{"id":"hello","version":"1.0","exec":"bin/missing"}"#);
        let error = pack(&input, None, Vec::new()).unwrap_err();
        assert!(error.0.contains("bin/missing"), "{error}");
    }
}

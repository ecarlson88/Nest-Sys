//! The host side of app packages: packs, signs and installs `.nestapp`
//! files for a unit.
//!
//!     nest-app pack FOLDER --program PATH [--program PATH]...
//!         [--sign KEYFILE|-] [-o OUT] [--dirty] [--build N]
//!     nest-app keygen KEYFILE
//!     nest-app install UNIT FILE
//!     nest-app remove UNIT ID [--keep-data]
//!     nest-app list UNIT
//!     nest-app publish FILE --sign KEYFILE|- [--channel beta|stable] [--folder DIR]
//!     nest-app unpublish ID --sign KEYFILE|- [--channel beta|stable] [--folder DIR]
//!     nest-app catalog [--trust PUBKEYFILE] [--folder DIR]
//!     nest-app meta FOLDER
//!     nest-app prune [--keep N] [--trust PUBKEYFILE] [--folder DIR]
//!
//! `pack` writes `OUT` (default `./<id>-<version>.nestapp`) and prints its
//! path, then `signed by <public key>` or `unsigned`. It records the git
//! branch and commit FOLDER is in, and refuses a tree with changes to
//! tracked files unless given `--dirty` (the commit is then marked
//! `+dirty`). `keygen` writes the private key (its seed, readable by its
//! owner alone) to KEYFILE and the public key to KEYFILE.pub, and prints the
//! public key. `--build N` gives the packed `app.json` (not the folder's)
//! the version with N as its fourth number (written out to three numbers
//! first: `1.2` becomes `1.2.0.N`), and the default file name that
//! version; a version of four numbers is refused. `--sign -` (here and in
//! `publish` and `unpublish`) reads the key's text from stdin; it is never
//! shown or kept.
//!
//! `install`, `remove` and `list` run `nest-launcher` on the unit over
//! `ssh` as root: the program named by `NEST_SSH` (default `ssh`), given
//! the words of `SSH_OPTS` (split on white space, with no quoting) before
//! `root@UNIT`. Its output and exit status are passed on. `install` reads
//! the file here first, so a file that is not a package costs no login.
//!
//! `publish`, `unpublish` and `catalog` work on the GitHub release `apps`
//! with `gh` (the program named by `NEST_GH`, default `gh`), logged in.
//! `publish` refuses a package not signed by the key, or not newer than the
//! version published on its channel (`beta` unless `--channel stable`; a
//! stable version has at most three numbers), and uploads the package, then
//! `catalog.json`, then `catalog.sig`; the first publish makes the release.
//! `unpublish` takes out both channels unless given one. `catalog` prints
//! `id`, kind, channel, version, size and `branch commit`, tab-separated,
//! for a catalog signed by a built-in key or by the `--trust` key (a public
//! key file, as `keygen` writes it).
//! With `--folder` they work on a folder instead, for the simulator
//! (`launcher-sim --catalog`).
//!
//! `meta` prints `id`, version, channel, program (`exec` without `bin/`)
//! and `check` (or `nocheck` if `app.json` has `"ci": {"start_check":
//! false}`) tab-separated; with no such app.json, or an `exec` that is not
//! `bin/<one name>`, it says why on stderr and exits 1. `prune` needs no
//! key (but `--trust` as for `catalog`): it deletes the release's beta
//! packages (four-number versions) that no catalog entry names, except the
//! `N` (default 3) newest of each app, and prints each name deleted; stable
//! packages are never deleted.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use ed25519_dalek::SigningKey;
use launcher::package::pack::{pack_from, Input};
use launcher::package::published::{Entry, Published, CATALOG, CATALOG_SIG, RELEASE, REPOSITORY};
use launcher::package::read::{self, Signatures};
use launcher::package::Channel;
use launcher::package::{exec_inside_bin, keys, AppMeta, Id, Source, Version};

/// The launcher on the unit.
const REMOTE: &str = "/media/scratch/.nest-apps/nest-launcher";

/// The arguments of the ssh program: its options, the unit, the launcher's
/// path and `remote`.
pub fn ssh_command(unit: &str, ssh_opts: &str, remote: &[&str]) -> Vec<String> {
    let mut words: Vec<String> = ssh_opts.split_whitespace().map(str::to_owned).collect();
    words.push(format!("root@{unit}"));
    words.push(REMOTE.to_owned());
    words.extend(remote.iter().map(|word| (*word).to_owned()));
    words
}

/// The launcher's arguments for `remove`, once the id reads as one.
fn remove_command(id: &str, keep_data: bool) -> Result<Vec<String>, String> {
    Id::parse(id).map_err(|e| format!("{id}: {e}"))?;
    let mut words = vec!["remove".to_owned(), id.to_owned()];
    if keep_data {
        words.push("--keep-data".to_owned());
    }
    Ok(words)
}

fn usage() -> String {
    "usage:\n  nest-app pack FOLDER --program PATH [--program PATH]... [--sign KEYFILE|-] [-o OUT] [--dirty] [--build N]\n  \
     nest-app keygen KEYFILE\n  nest-app install UNIT FILE\n  nest-app remove UNIT ID [--keep-data]\n  \
     nest-app list UNIT\n  nest-app publish FILE --sign KEYFILE|- [--channel beta|stable] [--folder DIR]\n  \
     nest-app unpublish ID --sign KEYFILE|- [--channel beta|stable] [--folder DIR]\n  \
     nest-app catalog [--trust PUBKEYFILE] [--folder DIR]\n  nest-app meta FOLDER\n  nest-app prune [--keep N] [--trust PUBKEYFILE] [--folder DIR]"
        .to_owned()
}

/// The signing key in `file`, or, for `-`, in the text on stdin. The text
/// is never shown or kept.
fn read_key(file: &str) -> Result<SigningKey, String> {
    let (name, text) = if file == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map_err(|e| format!("stdin: {e}"))?;
        ("stdin", text)
    } else {
        (file, std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?)
    };
    keys::signing_key(&text).map_err(|e| format!("{name}: {e}"))
}

/// git's answer in `folder`, trimmed, or `None` if it fails.
fn git(folder: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git").arg("-C").arg(folder).args(args).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The branch and commit `folder` is at. Changes to tracked files are
/// refused unless `dirty` is allowed, and then marked on the commit.
/// Outside a git tree there is no source.
fn source_of(folder: &Path, dirty: bool) -> Result<Option<Source>, String> {
    let Some(commit) = git(folder, &["rev-parse", "HEAD"]) else {
        eprintln!("nest-app: {} is not in a git tree: no source recorded", folder.display());
        return Ok(None);
    };
    let branch = git(folder, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let changes = git(folder, &["status", "--porcelain", "--untracked-files=no"]).unwrap_or_default();
    source_with(branch, commit, &changes, dirty).map(Some)
}

fn source_with(branch: String, commit: String, changes: &str, dirty: bool) -> Result<Source, String> {
    if changes.is_empty() {
        return Ok(Source { branch, commit });
    }
    if !dirty {
        return Err(format!("uncommitted changes (commit them, or pack with --dirty):\n{changes}"));
    }
    Ok(Source { branch, commit: format!("{commit}+dirty") })
}

/// The default file name of a package: `<id>-<version>.nestapp`.
fn pack_out_name(id: &str, version: &Version) -> PathBuf {
    format!("{id}-{version}.nestapp").into()
}

fn pack_command(args: Vec<String>) -> Result<(), String> {
    let (mut folder, mut programs, mut sign, mut out, mut dirty) = (None, Vec::new(), None, None, false);
    let mut build = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--program" => programs.push(PathBuf::from(value()?)),
            "--sign" => sign = Some(value()?),
            "-o" => out = Some(PathBuf::from(value()?)),
            "--dirty" => dirty = true,
            "--build" => {
                let text = value()?;
                build = Some(text.parse::<u32>().map_err(|_| format!("--build {text}: not a number"))?);
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => return Err(usage()),
        }
    }
    let Some(folder) = folder else { return Err(usage()) };
    let key = sign.as_deref().map(read_key).transpose()?;
    let source = source_of(&folder, dirty)?;
    let mut bytes = Vec::new();
    let meta = pack_from(&Input { folder, programs }, source.as_ref(), build, key.as_ref(), &mut bytes)
        .map_err(|e| e.to_string())?;
    let out = out.unwrap_or_else(|| pack_out_name(meta.id.as_str(), &meta.version));
    std::fs::write(&out, bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}", out.display());
    match key {
        Some(key) => println!("signed by {}", keys::public_key_text(&key)),
        None => println!("unsigned"),
    }
    Ok(())
}

fn keygen_command(args: Vec<String>) -> Result<(), String> {
    let [file] = <[String; 1]>::try_from(args).map_err(|_| usage())?;
    let public_file = format!("{file}.pub");
    for path in [&file, &public_file] {
        if Path::new(path).exists() {
            return Err(format!("{path} already exists"));
        }
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("no random numbers: {e}"))?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let create = |path: &str, mode: u32| -> Result<File, String> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        #[cfg(not(unix))]
        let _ = mode;
        options.open(path).map_err(|e| format!("{path}: {e}"))
    };
    let private = keys::signing_key_text(&seed);
    let public = keys::public_key_text(&key);
    let result = writeln!(create(&file, 0o600)?, "{private}")
        .map_err(|e| format!("{file}: {e}"))
        .and_then(|()| writeln!(create(&public_file, 0o644)?, "{public}").map_err(|e| format!("{public_file}: {e}")));
    if let Err(e) = result {
        // Neither file is left half made.
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&public_file);
        return Err(e);
    }
    println!("{public}");
    Ok(())
}

/// Runs ssh with `remote` for `unit`, `stdin` as its input, and passes its
/// status on.
fn ssh(unit: &str, remote: &[&str], stdin: Option<File>) -> Result<ExitCode, String> {
    let program = std::env::var_os("NEST_SSH").unwrap_or_else(|| "ssh".into());
    let opts = std::env::var_os("SSH_OPTS").unwrap_or_default().to_string_lossy().into_owned();
    let mut command = Command::new(&program);
    command.args(ssh_command(unit, &opts, remote));
    if let Some(file) = stdin {
        command.stdin(Stdio::from(file));
    }
    let status = command.status().map_err(|e| format!("{}: {e}", Path::new(&program).display()))?;
    Ok(match status.code() {
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::from(1),
    })
}

/// Whether the file reads as a package: unpacked into a folder that is
/// removed again, every check but the signature's key, which is the unit's
/// to judge.
fn check_package(file: &Path) -> Result<(), String> {
    let source = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    read::unpack_with(source, &scratch.path().join("package"), &[], Signatures::Ignore)
        .map(|_| ())
        .map_err(|e| format!("{}: not an app package: {e}", file.display()))
}

/// Runs gh with `args` and returns its output, or what it said on failing.
fn gh(args: &[&str]) -> Result<String, String> {
    let program = std::env::var_os("NEST_GH").unwrap_or_else(|| "gh".into());
    let output =
        Command::new(&program).args(args).stdin(Stdio::null()).output().map_err(|e| {
            format!("{}: {e} (publishing needs the GitHub CLI, logged in)", Path::new(&program).display())
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!("gh {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()))
    }
}

/// Where the catalog and packages are published.
enum Release {
    /// The GitHub release `apps`, through gh.
    GitHub,
    /// A folder, for the simulator (`launcher-sim --catalog DIR`).
    Folder(PathBuf),
}

impl Release {
    /// Its file names; `None` if it is not there yet.
    fn files(&self) -> Result<Option<Vec<String>>, String> {
        match self {
            Release::GitHub => {
                match gh(&[
                    "release",
                    "view",
                    RELEASE,
                    "--repo",
                    REPOSITORY,
                    "--json",
                    "assets",
                    "--jq",
                    ".assets[].name",
                ]) {
                    Ok(names) => Ok(Some(names.lines().map(str::to_owned).collect())),
                    Err(e) if e.contains("not found") => Ok(None),
                    Err(e) => Err(e),
                }
            }
            Release::Folder(dir) => match std::fs::read_dir(dir) {
                Ok(entries) => {
                    Ok(Some(entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{}: {e}", dir.display())),
            },
        }
    }

    /// Copies the catalog and its signature into `scratch`.
    fn download_catalog(&self, scratch: &Path) -> Result<(), String> {
        match self {
            Release::GitHub => {
                let dir = scratch.to_string_lossy();
                let args = [
                    "release",
                    "download",
                    RELEASE,
                    "--repo",
                    REPOSITORY,
                    "--pattern",
                    CATALOG,
                    "--pattern",
                    CATALOG_SIG,
                    "--dir",
                    &dir,
                    "--clobber",
                ];
                gh(&args).map(|_| ())
            }
            Release::Folder(dir) => [CATALOG, CATALOG_SIG].iter().try_for_each(|name| {
                std::fs::copy(dir.join(name), scratch.join(name)).map(|_| ()).map_err(|e| format!("{name}: {e}"))
            }),
        }
    }

    fn create(&self) -> Result<(), String> {
        match self {
            Release::GitHub => {
                let notes =
                    "The apps and launchers units get from Get apps: catalog.json, its signature, and the packages.";
                let args = [
                    "release",
                    "create",
                    RELEASE,
                    "--repo",
                    REPOSITORY,
                    "--title",
                    "Apps",
                    "--latest=false",
                    "--notes",
                    notes,
                ];
                gh(&args).map(|_| ())
            }
            Release::Folder(dir) => std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display())),
        }
    }

    /// Removes the file `name`.
    fn delete(&self, name: &str) -> Result<(), String> {
        match self {
            Release::GitHub => {
                gh(&["release", "delete-asset", RELEASE, name, "--repo", REPOSITORY, "--yes"]).map(|_| ())
            }
            Release::Folder(dir) => std::fs::remove_file(dir.join(name)).map_err(|e| format!("{name}: {e}")),
        }
    }

    /// Adds `file`, or replaces the one of its name.
    fn upload(&self, file: &Path) -> Result<(), String> {
        match self {
            Release::GitHub => {
                gh(&["release", "upload", RELEASE, "--repo", REPOSITORY, "--clobber", &file.to_string_lossy()])
                    .map(|_| ())
            }
            Release::Folder(dir) => {
                let name = file.file_name().ok_or_else(|| format!("{}: no file name", file.display()))?;
                std::fs::copy(file, dir.join(name)).map(|_| ()).map_err(|e| format!("{}: {e}", file.display()))
            }
        }
    }
}

/// The catalog as published, read with its signature by one of `trusted`;
/// `None` if nothing is published yet. Also whether the release exists.
fn published_now(
    release: &Release,
    scratch: &Path,
    trusted: &[ed25519_dalek::VerifyingKey],
) -> Result<(Option<Published>, bool), String> {
    let Some(files) = release.files()? else { return Ok((None, false)) };
    if !files.iter().any(|name| name == CATALOG) {
        return Ok((None, true));
    }
    release.download_catalog(scratch)?;
    let bytes = std::fs::read(scratch.join(CATALOG)).map_err(|e| format!("{CATALOG}: {e}"))?;
    let signature = std::fs::read_to_string(scratch.join(CATALOG_SIG)).map_err(|e| format!("{CATALOG_SIG}: {e}"))?;
    let catalog = Published::verify(&bytes, &signature, trusted).map_err(|e| format!("as published: {e}"))?;
    Ok((Some(catalog), true))
}

/// Refuses a catalog with entries that do not read: republishing it would
/// drop them.
fn whole(catalog: Published) -> Result<Published, String> {
    if catalog.skipped.is_empty() {
        Ok(catalog)
    } else {
        Err(format!("the published catalog has entries that do not read:\n{}", catalog.skipped.join("\n")))
    }
}

/// Signs `catalog` and uploads `package` (if any), then the catalog, then
/// its signature: a unit never sees an entry before its package.
fn upload(
    release: &Release,
    scratch: &Path,
    catalog: &Published,
    key: &SigningKey,
    package: Option<&Path>,
) -> Result<(), String> {
    let (bytes, signature) = catalog.signed(key);
    let (catalog_file, signature_file) = (scratch.join(CATALOG), scratch.join(CATALOG_SIG));
    std::fs::write(&catalog_file, bytes).map_err(|e| format!("{}: {e}", catalog_file.display()))?;
    std::fs::write(&signature_file, signature).map_err(|e| format!("{}: {e}", signature_file.display()))?;
    for file in package.into_iter().chain([catalog_file.as_path(), signature_file.as_path()]) {
        release.upload(file)?;
    }
    Ok(())
}

/// What the publishing commands are given: their words other than
/// options, the key (needed unless `keyless`), where to publish and, if
/// `channels`, the channel asked for.
struct Publishing {
    positional: Vec<String>,
    key: Option<SigningKey>,
    release: Release,
    channel: Option<Channel>,
    /// The built-in trusted keys and those named by `--trust` (keyless only).
    trusted: Vec<ed25519_dalek::VerifyingKey>,
}

fn publish_args(args: Vec<String>, keyless: bool, channels: bool) -> Result<Publishing, String> {
    let (mut positional, mut sign, mut release, mut channel) = (Vec::new(), None, Release::GitHub, None);
    let mut trusted = keys::trusted();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--sign" if !keyless => sign = Some(value()?),
            "--channel" if channels => channel = Some(Channel::parse(&value()?).map_err(|e| e.to_string())?),
            "--trust" if keyless => {
                let file = value()?;
                let text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
                trusted.push(keys::verifying_key(&text).map_err(|e| format!("{file}: {e}"))?);
            }
            "--folder" => release = Release::Folder(PathBuf::from(value()?)),
            s if s.starts_with('-') && s != "-" => return Err(format!("unknown option {s}")),
            _ => positional.push(arg),
        }
    }
    let key = match sign {
        Some(file) => Some(read_key(&file)?),
        None if keyless => None,
        None => return Err(usage()),
    };
    Ok(Publishing { positional, key, release, channel, trusted })
}

fn publish_command(args: Vec<String>) -> Result<(), String> {
    let Publishing { positional, key, release, channel, .. } = publish_args(args, false, true)?;
    let ([file], Some(key)) = (<[String; 1]>::try_from(positional).map_err(|_| usage())?, key) else {
        return Err(usage());
    };
    let channel = channel.unwrap_or(Channel::Beta);
    let bytes = std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?;
    let entry =
        Entry::for_published_package(&bytes, &key.verifying_key(), channel).map_err(|e| format!("{file}: {e}"))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    let (catalog, exists) = published_now(&release, scratch.path(), &[key.verifying_key()])?;
    let mut catalog = whole(catalog.unwrap_or_default())?;
    let (id, version) = (entry.id.to_string(), entry.version.to_string());
    let package = scratch.path().join(entry.file_name());
    catalog.put(entry).map_err(|e| e.to_string())?;
    std::fs::write(&package, &bytes).map_err(|e| format!("{}: {e}", package.display()))?;
    if !exists {
        release.create()?;
    }
    upload(&release, scratch.path(), &catalog, &key, Some(&package))?;
    println!("published {id} {version} ({}), catalog serial {}", channel.as_str(), catalog.serial);
    Ok(())
}

fn unpublish_command(args: Vec<String>) -> Result<(), String> {
    let Publishing { positional, key, release, channel, .. } = publish_args(args, false, true)?;
    let ([id], Some(key)) = (<[String; 1]>::try_from(positional).map_err(|_| usage())?, key) else {
        return Err(usage());
    };
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    let (catalog, _) = published_now(&release, scratch.path(), &[key.verifying_key()])?;
    let mut catalog = whole(catalog.ok_or("nothing is published")?)?;
    let taken = catalog.take(&id, channel).map_err(|e| e.to_string())?;
    upload(&release, scratch.path(), &catalog, &key, None)?;
    println!(
        "unpublished {id} ({} entr{}), catalog serial {} (its packages stay among the release's files)",
        taken.len(),
        if taken.len() == 1 { "y" } else { "ies" },
        catalog.serial
    );
    Ok(())
}

/// The catalog, one line per entry.
fn catalog_lines(catalog: &Published) -> Vec<String> {
    let mut lines = vec![format!("serial {}", catalog.serial)];
    for entry in &catalog.apps {
        let source = entry.source.as_ref().map(|s| format!("{} {}", s.branch, s.commit)).unwrap_or_default();
        lines.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{source}",
            entry.id,
            entry.kind.as_str(),
            entry.channel.as_str(),
            entry.version,
            entry.size
        ));
    }
    lines.extend(catalog.skipped.iter().map(|why| format!("skipped: {why}")));
    lines
}

fn catalog_command(args: Vec<String>) -> Result<(), String> {
    let Publishing { positional, release, trusted, .. } = publish_args(args, true, false)?;
    if !positional.is_empty() {
        return Err(usage());
    }
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    let (catalog, _) = published_now(&release, scratch.path(), &trusted)?;
    let catalog = catalog.ok_or("nothing is published")?;
    for line in catalog_lines(&catalog) {
        println!("{line}");
    }
    Ok(())
}

/// The line `meta` prints for the app in `folder`: `id`, version, channel,
/// the program's name and `check` (or `nocheck` if `app.json` has
/// `"ci": {"start_check": false}`).
fn meta_line(folder: &Path) -> Result<String, String> {
    let file = folder.join("app.json");
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let meta = AppMeta::parse(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let program = meta.exec.strip_prefix("bin/").filter(|name| exec_inside_bin(&meta.exec) && !name.contains('/'));
    let program = program.ok_or_else(|| format!("{}: exec {:?} is not bin/<one name>", file.display(), meta.exec))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let check = if value["ci"]["start_check"] == serde_json::Value::Bool(false) { "nocheck" } else { "check" };
    let line = format!("{}\t{}\t{}\t{program}\t{check}", meta.id, meta.version, meta.channel.as_str());
    Ok(line.replace('\n', " "))
}

fn meta_command(args: Vec<String>) -> Result<(), String> {
    let [folder] = <[String; 1]>::try_from(args).map_err(|_| usage())?;
    println!("{}", meta_line(Path::new(&folder))?);
    Ok(())
}

/// The id and version a package file name (`<id>-<version>.nestapp`) says:
/// the version starts after the last `-` that is followed by a digit.
fn package_name(name: &str) -> Option<(String, Version)> {
    let stem = name.strip_suffix(".nestapp")?;
    let dash = stem
        .rmatch_indices('-')
        .map(|(at, _)| at)
        .find(|&at| stem[at + 1..].starts_with(|c: char| c.is_ascii_digit()))?;
    let (id, version) = (&stem[..dash], &stem[dash + 1..]);
    Id::parse(id).ok()?;
    Some((id.to_owned(), Version::parse(version).ok()?))
}

/// Deletes the release's beta packages (four-number versions) that no
/// catalog entry names, except the `keep` newest of each app; prints and
/// returns the names deleted. Stable packages are never deleted: a unit's
/// kept catalog may still name one the release's catalog has replaced.
fn prune_command(args: Vec<String>) -> Result<Vec<String>, String> {
    let mut keep = 3usize;
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg == "--keep" {
            let text = it.next().ok_or("--keep needs a value")?;
            keep = text.parse().map_err(|_| format!("--keep {text}: not a number"))?;
        } else {
            rest.push(arg);
        }
    }
    let Publishing { positional, release, trusted, .. } = publish_args(rest, true, false)?;
    if !positional.is_empty() {
        return Err(usage());
    }
    let scratch = tempfile::tempdir().map_err(|e| format!("no temporary folder: {e}"))?;
    let files = release.files()?.ok_or("nothing is published")?;
    let (catalog, _) = published_now(&release, scratch.path(), &trusted)?;
    let catalog = whole(catalog.ok_or("nothing is published")?)?;
    let named: Vec<&str> = catalog.apps.iter().map(Entry::file_name).collect();
    let mut unnamed: Vec<(String, Version, String)> = files
        .into_iter()
        .filter(|name| !named.contains(&name.as_str()))
        .filter_map(|name| package_name(&name).map(|(id, version)| (id, version, name)))
        .filter(|(_, version, _)| version.numbers_written() == 4)
        .collect();
    unnamed.sort_by(|a, b| (&a.0, &b.1).cmp(&(&b.0, &a.1)));
    let mut deleted = Vec::new();
    let mut kept = 0;
    for (index, (id, _, name)) in unnamed.iter().enumerate() {
        kept = if index > 0 && unnamed[index - 1].0 == *id { kept + 1 } else { 1 };
        if kept > keep {
            release.delete(name)?;
            println!("{name}");
            deleted.push(name.clone());
        }
    }
    Ok(deleted)
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let mut it = args.into_iter();
    let command = it.next().ok_or_else(usage)?;
    let rest: Vec<String> = it.collect();
    match command.as_str() {
        "pack" => pack_command(rest).map(|()| ExitCode::SUCCESS),
        "keygen" => keygen_command(rest).map(|()| ExitCode::SUCCESS),
        "publish" => publish_command(rest).map(|()| ExitCode::SUCCESS),
        "unpublish" => unpublish_command(rest).map(|()| ExitCode::SUCCESS),
        "catalog" => catalog_command(rest).map(|()| ExitCode::SUCCESS),
        "meta" => meta_command(rest).map(|()| ExitCode::SUCCESS),
        "prune" => prune_command(rest).map(|_| ExitCode::SUCCESS),
        "install" => {
            let [unit, file] = <[String; 2]>::try_from(rest).map_err(|_| usage())?;
            check_package(Path::new(&file))?;
            let source = File::open(&file).map_err(|e| format!("{file}: {e}"))?;
            ssh(&unit, &["install", "-"], Some(source))
        }
        "remove" => {
            let mut keep_data = false;
            let mut positional = Vec::new();
            for arg in rest {
                match arg.as_str() {
                    "--keep-data" => keep_data = true,
                    s if s.starts_with('-') => return Err(format!("unknown option {s}")),
                    _ => positional.push(arg),
                }
            }
            let [unit, id] = <[String; 2]>::try_from(positional).map_err(|_| usage())?;
            let words = remove_command(&id, keep_data)?;
            ssh(&unit, &words.iter().map(String::as_str).collect::<Vec<_>>(), None)
        }
        "list" => {
            let [unit] = <[String; 1]>::try_from(rest).map_err(|_| usage())?;
            ssh(&unit, &["list"], None)
        }
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("nest-app: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_command_puts_the_options_before_the_unit() {
        assert_eq!(
            ssh_command("192.0.2.10", "-i k -o A=b", &["list"]),
            ["-i", "k", "-o", "A=b", "root@192.0.2.10", "/media/scratch/.nest-apps/nest-launcher", "list"]
        );
    }

    #[test]
    fn a_dirty_tree_is_refused_unless_allowed_and_then_marked() {
        let clean = source_with("main".into(), "abc".into(), "", false).unwrap();
        assert_eq!(clean, Source { branch: "main".into(), commit: "abc".into() });
        assert!(source_with("main".into(), "abc".into(), " M app.json", false).is_err());
        assert_eq!(source_with("main".into(), "abc".into(), " M app.json", true).unwrap().commit, "abc+dirty");
    }

    #[test]
    fn the_catalog_prints_one_line_per_entry() {
        let mut catalog = Published::parse(
            br#"{"format":2,"serial":7,"apps":[{"id":"hello","channel":"beta","version":"1.2","size":10,
                "url":"https://example.com/hello-1.2.nestapp",
                "sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "source":{"branch":"main","commit":"abc"}}]}"#,
        )
        .unwrap();
        catalog.skipped.push("bad: no id".into());
        assert_eq!(catalog_lines(&catalog), ["serial 7", "hello\tapp\tbeta\t1.2\t10\tmain abc", "skipped: bad: no id"]);
    }

    #[test]
    fn publishing_to_a_folder_adds_replaces_and_takes_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let key = SigningKey::from_bytes(&[11; 32]);
        let keyfile = root.join("key");
        std::fs::write(&keyfile, keys::signing_key_text(&[11; 32])).unwrap();
        let package = |version: &str| {
            let folder = root.join(format!("app-{version}"));
            std::fs::create_dir_all(folder.join("bin")).unwrap();
            let app = format!(r#"{{"id":"hello","version":"{version}","exec":"bin/hello"}}"#);
            std::fs::write(folder.join("app.json"), app).unwrap();
            std::fs::write(folder.join("bin/hello"), version).unwrap();
            let file = root.join(format!("hello-{version}.nestapp"));
            let input = Input { folder, programs: vec![] };
            pack_from(&input, None, None, Some(&key), File::create(&file).unwrap()).unwrap();
            file.to_string_lossy().into_owned()
        };
        let site = root.join("site");
        let args = |words: &[&str]| -> Vec<String> {
            let mut all: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
            all.extend(["--sign".into(), keyfile.to_string_lossy().into_owned()]);
            all.extend(["--folder".into(), site.to_string_lossy().into_owned()]);
            all
        };
        let read = || {
            let bytes = std::fs::read(site.join(CATALOG)).unwrap();
            let signature = std::fs::read_to_string(site.join(CATALOG_SIG)).unwrap();
            Published::verify(&bytes, &signature, &[key.verifying_key()]).unwrap()
        };

        publish_command(args(&[&package("1.0")])).unwrap();
        assert_eq!((read().serial, read().apps[0].version.to_string()), (1, "1.0".into()));
        assert!(site.join("hello-1.0.nestapp").is_file());
        assert!(publish_command(args(&[&package("1.0")])).is_err(), "not newer");
        publish_command(args(&[&package("1.1")])).unwrap();
        assert_eq!((read().serial, read().apps.len()), (2, 1));
        unpublish_command(args(&["hello"])).unwrap();
        assert_eq!((read().serial, read().apps.len()), (3, 0));
        assert!(publish_command(vec![package("1.2")]).is_err(), "needs a key");
    }

    /// A folder holding an app `x` of `version` (and `extra` app.json
    /// fields), packed by `pack_command` with `more` arguments into `out`.
    fn packed(root: &Path, version: &str, extra: &str, more: &[&str]) -> Result<String, String> {
        let folder = root.join(format!("x-{version}-folder"));
        std::fs::create_dir_all(folder.join("bin")).unwrap();
        let app = format!(r#"{{"id":"x","version":"{version}","exec":"bin/x"{extra}}}"#);
        std::fs::write(folder.join("app.json"), app).unwrap();
        std::fs::write(folder.join("bin/x"), version).unwrap();
        let out = root.join(format!("out-{version}.nestapp"));
        let mut args = vec![folder.to_string_lossy().into_owned(), "-o".into(), out.to_string_lossy().into_owned()];
        args.extend(more.iter().map(|w| (*w).to_owned()));
        pack_command(args)?;
        Ok(out.to_string_lossy().into_owned())
    }

    fn version_in(package: &str) -> String {
        let scratch = tempfile::tempdir().unwrap();
        let source = File::open(package).unwrap();
        let unpacked = read::unpack_with(source, &scratch.path().join("p"), &[], Signatures::Ignore).unwrap();
        unpacked.meta.version.to_string()
    }

    #[test]
    fn pack_adds_a_build_number() {
        let dir = tempfile::tempdir().unwrap();
        let out = packed(dir.path(), "0.2.0", "", &["--build", "7"]).unwrap();
        assert_eq!(version_in(&out), "0.2.0.7");
        let folder_app = std::fs::read_to_string(dir.path().join("x-0.2.0-folder/app.json")).unwrap();
        assert!(folder_app.contains(r#""version":"0.2.0""#), "the folder's own app.json is left alone");
        assert!(packed(dir.path(), "0.2.0.1", "", &["--build", "7"]).is_err());
        assert!(packed(dir.path(), "0.2.0", "", &["--build", "x"]).is_err());
    }

    #[test]
    fn pack_names_its_file_after_the_build_version() {
        let version = Version::parse("0.2.0").unwrap().with_build(7).unwrap();
        assert_eq!(pack_out_name("x", &version), PathBuf::from("x-0.2.0.7.nestapp"));
    }

    /// Publishes `file` to `site` with the key in `keyfile`.
    fn put(site: &Path, keyfile: &Path, file: &str, more: &[&str]) -> Result<(), String> {
        let mut args = vec![file.to_owned(), "--sign".into(), keyfile.to_string_lossy().into_owned()];
        args.extend(["--folder".into(), site.to_string_lossy().into_owned()]);
        args.extend(more.iter().map(|w| (*w).to_owned()));
        publish_command(args)
    }

    fn signed_package(root: &Path, key: &SigningKey, version: &str, extra: &str) -> String {
        let keyfile = root.join("pack-key");
        std::fs::write(&keyfile, keys::signing_key_text(&key.to_bytes())).unwrap();
        packed(root, version, extra, &["--sign", &keyfile.to_string_lossy()]).unwrap()
    }

    fn catalog_in(site: &Path, key: &SigningKey) -> Published {
        let bytes = std::fs::read(site.join(CATALOG)).unwrap();
        let signature = std::fs::read_to_string(site.join(CATALOG_SIG)).unwrap();
        Published::verify(&bytes, &signature, &[key.verifying_key()]).unwrap()
    }

    #[test]
    fn beta_and_stable_are_published_side_by_side() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let key = SigningKey::from_bytes(&[12; 32]);
        let keyfile = root.join("key");
        std::fs::write(&keyfile, keys::signing_key_text(&[12; 32])).unwrap();
        let site = root.join("site");
        let site_arg = ["--folder".to_owned(), site.to_string_lossy().into_owned()];
        let beta = signed_package(root, &key, "0.2.0.7", "");
        let stable = signed_package(root, &key, "0.2.0", r#","channel":"stable""#);
        put(&site, &keyfile, &beta, &[]).unwrap();
        put(&site, &keyfile, &stable, &["--channel", "stable"]).unwrap();
        assert!(put(&site, &keyfile, &beta, &["--channel", "stable"]).is_err(), "4 numbers are not stable");
        let catalog = catalog_in(&site, &key);
        assert_eq!(catalog.apps.len(), 2);
        assert!(catalog.entry("x", Channel::Beta).is_some() && catalog.entry("x", Channel::Stable).is_some());
        let mut args = vec!["x".to_owned(), "--sign".into(), keyfile.to_string_lossy().into_owned()];
        args.extend(site_arg);
        args.extend(["--channel".into(), "beta".into()]);
        unpublish_command(args).unwrap();
        let catalog = catalog_in(&site, &key);
        assert_eq!(catalog.apps.len(), 1);
        assert!(catalog.entry("x", Channel::Stable).is_some());
    }

    #[test]
    fn prune_keeps_named_packages_every_stable_and_the_three_newest_betas() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let key = SigningKey::from_bytes(&[13; 32]);
        let keyfile = root.join("key");
        std::fs::write(&keyfile, keys::signing_key_text(&[13; 32])).unwrap();
        let site = root.join("site");
        // Replaced by 0.2.0 below, but a unit's kept catalog may name it.
        let old_stable = signed_package(root, &key, "0.1.0", r#","channel":"stable""#);
        put(&site, &keyfile, &old_stable, &["--channel", "stable"]).unwrap();
        for build in 1..=6 {
            let package = signed_package(root, &key, &format!("0.2.0.{build}"), "");
            put(&site, &keyfile, &package, &[]).unwrap();
        }
        let stable = signed_package(root, &key, "0.2.0", r#","channel":"stable""#);
        put(&site, &keyfile, &stable, &["--channel", "stable"]).unwrap();
        let pubfile = root.join("key.pub");
        std::fs::write(&pubfile, keys::public_key_text(&key)).unwrap();
        let mut names = prune_command(vec![
            "--trust".into(),
            pubfile.to_string_lossy().into_owned(),
            "--folder".into(),
            site.to_string_lossy().into_owned(),
        ])
        .unwrap();
        names.sort();
        assert_eq!(names, ["x-0.2.0.1.nestapp", "x-0.2.0.2.nestapp"]);
        let mut left: Vec<String> = std::fs::read_dir(&site)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".nestapp"))
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "x-0.1.0.nestapp",
                "x-0.2.0.3.nestapp",
                "x-0.2.0.4.nestapp",
                "x-0.2.0.5.nestapp",
                "x-0.2.0.6.nestapp",
                "x-0.2.0.nestapp"
            ]
        );
    }

    #[test]
    fn catalog_and_prune_read_a_catalog_signed_by_the_trusted_key_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let key = SigningKey::from_bytes(&[14; 32]);
        let keyfile = root.join("key");
        std::fs::write(&keyfile, keys::signing_key_text(&[14; 32])).unwrap();
        let pubfile = root.join("key.pub");
        std::fs::write(&pubfile, keys::public_key_text(&key)).unwrap();
        let site = root.join("site");
        let package = signed_package(root, &key, "1.0", "");
        put(&site, &keyfile, &package, &[]).unwrap();
        let folder = ["--folder".to_owned(), site.to_string_lossy().into_owned()];
        let trust = ["--trust".to_owned(), pubfile.to_string_lossy().into_owned()];
        assert!(catalog_command(folder.to_vec()).is_err());
        assert!(prune_command(folder.to_vec()).is_err());
        assert!(catalog_command([&trust[..], &folder[..]].concat()).is_ok());
        assert_eq!(prune_command([&trust[..], &folder[..]].concat()).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn package_names_split_at_the_version() {
        let parsed = |name: &str| package_name(name).map(|(id, v)| (id, v.to_string()));
        assert_eq!(parsed("my-app-2-0.2.0.7.nestapp"), Some(("my-app-2".into(), "0.2.0.7".into())));
        assert_eq!(parsed("x-1.nestapp"), Some(("x".into(), "1".into())));
        assert_eq!(parsed("catalog.json"), None);
        assert_eq!(parsed("x-latest.nestapp"), None);
    }

    #[test]
    fn meta_refuses_an_exec_outside_bin() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let write = |text: &str| std::fs::write(folder.join("app.json"), text).unwrap();
        write(r#"{"id":"x","version":"1","exec":"/media/scratch/.nest-apps/x"}"#);
        assert!(meta_line(folder).is_err());
        write(r#"{"id":"x","version":"1","exec":"bin/x"}"#);
        assert_eq!(meta_line(folder).unwrap(), "x\t1\tbeta\tx\tcheck");
        write(r#"{"id":"x","version":"1","exec":"bin/x","channel":"stable","ci":{"start_check":false}}"#);
        assert_eq!(meta_line(folder).unwrap(), "x\t1\tstable\tx\tnocheck");
        write(r#"{"id":"x","version":"1","exec":"bin/a/b"}"#);
        assert!(meta_line(folder).is_err());
        std::fs::remove_file(folder.join("app.json")).unwrap();
        assert!(meta_line(folder).is_err());
    }

    #[test]
    fn remove_refuses_an_id_that_is_not_one() {
        assert!(remove_command("../x", false).is_err());
        assert_eq!(remove_command("hello", true).unwrap(), ["remove", "hello", "--keep-data"]);
    }
}

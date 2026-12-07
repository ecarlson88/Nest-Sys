//! The installed apps on the unit: installing a package, removing an app,
//! listing them, and finishing or undoing what a power cut interrupted.
//!
//! An app is two folders: its programs in `programs/<id>/` (on the unit
//! `/media/scratch/.nest-apps`, mounted exec), holding the package's `bin/`,
//! `manifest.json` and `manifest.sig`; and its `app.json`, `icon.png` and
//! whatever it keeps in `apps/<id>/` (`/media/data/apps`). The two are on
//! different volumes, so `app.json` and `icon.png` are copied across.
//!
//! An install reads the package into `programs/.stage-incoming`, renames
//! that to `.stage-<id>` once the id is known, writes the next metadata as
//! `apps/<id>/*.new`, then swaps the program folders by rename (the old one
//! to `.old-<id>`) and the metadata after it. Each step is synced before the
//! next, so after a power cut [`recover`] finds either the old app with
//! leftovers to remove or the new one with a step to finish. A running app
//! keeps its old files: renaming does not touch open ones.
//!
//! An app put on by hand (`install-app.sh`) has its program as a file,
//! `programs/<name>`, named by an absolute `exec`. A `programs/<id>` that is
//! not a folder is not the store's: an install of `<id>` takes it over only
//! when `apps/<id>/app.json` names it, moving it aside as `.old-<id>` like a
//! program folder, and otherwise refuses; a remove or a recovery never
//! touches one that the app's `app.json` does not name.
//!
//! Every change is marked by `apps/.changed`'s time moving; the launcher
//! reads the apps again when it does.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::VerifyingKey;
use serde_json::Value;

use super::read::{self, sync_folder};
use super::{
    err, is_no_space, keys, no_space, Error, Id, Kind, Result, Version, APP_JSON, DEVICE, ICON, LAUNCHER_VERSION,
    MANIFEST, SIGNATURE,
};

/// Where the apps' folders and their programs' folders are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub apps: PathBuf,
    pub programs: PathBuf,
}

impl Layout {
    /// The unit's.
    pub fn unit() -> Layout {
        Layout { apps: PathBuf::from("/media/data/apps"), programs: PathBuf::from("/media/scratch/.nest-apps") }
    }

    /// The file whose time moves on every change to the apps.
    pub fn changed(&self) -> PathBuf {
        self.apps.join(".changed")
    }
}

/// What an install did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub version: String,
    /// The version it replaced, if any (as its `app.json` gave it).
    pub previous: Option<String>,
    /// The index in the trusted keys of the key that signed the package.
    pub signer: Option<usize>,
}

/// An installed app, as `list` shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    /// `None` for an app not installed from a package.
    pub version: Option<String>,
    /// Whether its package was signed by a trusted key; `None` for an app
    /// not installed from a package.
    pub signed: Option<bool>,
    /// Why it cannot be started, if it cannot.
    pub problem: Option<String>,
}

const INCOMING: &str = ".stage-incoming";
const STAGE: &str = ".stage-";
const OLD: &str = ".old-";
const KEPT: &str = ".kept-";
const LOCK: &str = ".lock";

/// Every path of one app, built from its parsed id.
struct Paths {
    stage: PathBuf,
    old: PathBuf,
    program: PathBuf,
    app: PathBuf,
    kept: PathBuf,
}

impl Paths {
    fn new(layout: &Layout, id: &Id) -> Paths {
        Paths {
            stage: layout.programs.join(format!("{STAGE}{id}")),
            old: layout.programs.join(format!("{OLD}{id}")),
            program: layout.programs.join(id.as_str()),
            app: layout.apps.join(id.as_str()),
            kept: layout.apps.join(format!("{KEPT}{id}")),
        }
    }

    fn app_json(&self) -> PathBuf {
        self.app.join(APP_JSON)
    }

    fn icon(&self) -> PathBuf {
        self.app.join(ICON)
    }

    fn app_json_new(&self) -> PathBuf {
        self.app.join(format!("{APP_JSON}.new"))
    }

    fn icon_new(&self) -> PathBuf {
        self.app.join(format!("{ICON}.new"))
    }
}

/// An io error on `path` while working on `id`, a full volume said as such.
fn failed<'a>(id: &Id, path: &'a Path) -> impl Fn(io::Error) -> Error + 'a {
    let id = id.clone();
    move |e| if is_no_space(&e) { no_space(id.as_str()) } else { Error(format!("{}: {e}", path.display())) }
}

/// Installs the package read from `source`: see the module's description
/// for the order of the steps. Holds the lock, and runs [`recover`] first.
/// On a failure the old app stays as it was.
pub fn install(
    layout: &Layout,
    source: impl Read,
    trusted: &[VerifyingKey],
    require_signature: bool,
) -> Result<Installed> {
    let _lock = lock(layout)?;
    fs::create_dir_all(&layout.apps).map_err(|e| Error(format!("{}: {e}", layout.apps.display())))?;
    log(recover(layout));

    let incoming = layout.programs.join(INCOMING);
    let unpacked = match read::unpack(source, &incoming, trusted, require_signature) {
        Ok(unpacked) => unpacked,
        Err(error) => {
            let _ = fs::remove_dir_all(&incoming);
            return Err(error);
        }
    };
    let meta = &unpacked.meta;
    if let Some(devices) = meta.devices.as_ref().filter(|devices| !devices.iter().any(|d| d == DEVICE)) {
        let _ = fs::remove_dir_all(&incoming);
        return err(format!("{} is for {}, not this unit ({DEVICE})", meta.id, devices.join(", ")));
    }
    if meta.kind == Kind::Launcher {
        let _ = fs::remove_dir_all(&incoming);
        return err("this is the launcher's own package, which install-unit.sh puts on");
    }
    if !meta.runs_on_this_launcher() {
        let _ = fs::remove_dir_all(&incoming);
        let min = meta.min_launcher.as_ref().map(ToString::to_string).unwrap_or_default();
        return err(format!("{} needs launcher {min} or newer; this is {LAUNCHER_VERSION}", meta.id));
    }

    match swap_in(layout, &meta.id, &incoming) {
        Ok(previous) => Ok(Installed {
            id: meta.id.to_string(),
            version: meta.version.to_string(),
            previous,
            signer: unpacked.signer,
        }),
        Err(error) => {
            let _ = fs::remove_dir_all(&incoming);
            log(recover(layout));
            Err(error)
        }
    }
}

/// Steps 1 (its rename) to 7 of an install whose package is read into
/// `incoming`. Returns the version replaced.
fn swap_in(layout: &Layout, id: &Id, incoming: &Path) -> Result<Option<String>> {
    let paths = Paths::new(layout, id);
    if is_there(&paths.program) && !is_folder(&paths.program) && !names_program(&paths) {
        return err(match program_of(layout, &paths.program) {
            Some(other) => format!(
                "{} is the program of the app {other}, installed by hand; nothing installed",
                paths.program.display()
            ),
            None => format!("{} is a file no app names; nothing installed", paths.program.display()),
        });
    }

    // 1: staged under the app's id.
    fs::rename(incoming, &paths.stage).map_err(failed(id, &paths.stage))?;
    sync_folder(&layout.programs).map_err(failed(id, &layout.programs))?;

    // 3: the app's folder, with the data a remove kept.
    if !paths.app.exists() {
        if paths.kept.exists() {
            fs::rename(&paths.kept, &paths.app).map_err(failed(id, &paths.app))?;
        } else {
            fs::create_dir(&paths.app).map_err(failed(id, &paths.app))?;
        }
        sync_folder(&layout.apps).map_err(failed(id, &layout.apps))?;
    }
    let previous = version_in(&paths.app_json()).map(|version| printable(&version));

    // 4: the next metadata beside the current.
    let staged_icon = paths.stage.join(ICON);
    let has_icon = staged_icon.exists();
    copy_synced(&paths.stage.join(APP_JSON), &paths.app_json_new()).map_err(failed(id, &paths.app_json_new()))?;
    // An empty `icon.png.new` says the package has no icon.
    if has_icon {
        copy_synced(&staged_icon, &paths.icon_new()).map_err(failed(id, &paths.icon_new()))?;
    } else {
        write_synced(&paths.icon_new(), b"").map_err(failed(id, &paths.icon_new()))?;
    }
    sync_folder(&paths.app).map_err(failed(id, &paths.app))?;
    remove_file(&paths.stage.join(APP_JSON)).map_err(failed(id, &paths.stage))?;
    remove_file(&staged_icon).map_err(failed(id, &paths.stage))?;

    // 5: the programs swapped (a program file taken over moved aside too).
    if is_there(&paths.program) {
        fs::rename(&paths.program, &paths.old).map_err(failed(id, &paths.old))?;
    }
    fs::rename(&paths.stage, &paths.program).map_err(failed(id, &paths.program))?;
    sync_folder(&layout.programs).map_err(failed(id, &layout.programs))?;

    // 6: the metadata swapped.
    finish_metadata(&paths).map_err(failed(id, &paths.app))?;

    // 7: the old programs gone.
    remove_old(&paths.old).map_err(failed(id, &paths.old))?;
    mark_changed(layout).map_err(failed(id, &layout.changed()))?;
    Ok(previous)
}

/// Step 6: the icon first (`icon.png.new` to `icon.png`, or for an empty
/// one, the package having no icon, `icon.png` removed and then the empty
/// one), then `app.json.new` to `app.json` last, so that until the step is
/// done `app.json.new` is there for [`recover`] to finish it.
fn finish_metadata(paths: &Paths) -> io::Result<()> {
    if let Ok(icon) = fs::metadata(paths.icon_new()) {
        if icon.len() == 0 {
            remove_file(&paths.icon())?;
            sync_folder(&paths.app)?;
            remove_file(&paths.icon_new())?;
        } else {
            fs::rename(paths.icon_new(), paths.icon())?;
        }
        sync_folder(&paths.app)?;
    }
    if paths.app_json_new().exists() {
        fs::rename(paths.app_json_new(), paths.app_json())?;
    }
    sync_folder(&paths.app)
}

/// Removes the app `id`: first its `app.json`, so it leaves the list, then
/// its programs, then its folder, or with `keep_data` renames the folder
/// to `apps/.kept-<id>`, where a later install of the same id takes it
/// back. Without `keep_data`, an id with only kept data left has that
/// removed. Holds the lock, and runs [`recover`] first.
///
/// A program file (an app installed by hand) goes only when the app's
/// `app.json` names it, and is moved aside before `app.json` goes: cut
/// short, recovery puts it back while `app.json` is there.
pub fn remove(layout: &Layout, id: &str, keep_data: bool) -> Result<()> {
    let id = Id::parse(id)?;
    let _lock = lock(layout)?;
    log(recover(layout));
    let paths = Paths::new(layout, &id);
    if !is_folder(&paths.app) {
        if !keep_data && is_folder(&paths.kept) {
            fs::remove_dir_all(&paths.kept).map_err(failed(&id, &paths.kept))?;
            sync_folder(&layout.apps).map_err(failed(&id, &layout.apps))?;
            mark_changed(layout).map_err(failed(&id, &layout.changed()))?;
            return Ok(());
        }
        return err(format!("{id} is not installed"));
    }

    let program_folder = is_folder(&paths.program);
    let program_file = !program_folder && is_there(&paths.program) && names_program(&paths);
    if program_file {
        fs::rename(&paths.program, &paths.old).map_err(failed(&id, &paths.old))?;
        sync_folder(&layout.programs).map_err(failed(&id, &layout.programs))?;
    }
    remove_file(&paths.app_json()).map_err(failed(&id, &paths.app_json()))?;
    sync_folder(&paths.app).map_err(failed(&id, &paths.app))?;
    // Moved aside first, so a remove cut short leaves `.old-<id>`, which
    // recovery removes.
    if program_folder {
        fs::rename(&paths.program, &paths.old).map_err(failed(&id, &paths.old))?;
        sync_folder(&layout.programs).map_err(failed(&id, &layout.programs))?;
    }
    if program_folder || program_file {
        remove_old(&paths.old).map_err(failed(&id, &paths.old))?;
    }
    if keep_data {
        if paths.kept.exists() {
            fs::remove_dir_all(&paths.kept).map_err(failed(&id, &paths.kept))?;
        }
        fs::rename(&paths.app, &paths.kept).map_err(failed(&id, &paths.kept))?;
    } else {
        fs::remove_dir_all(&paths.app).map_err(failed(&id, &paths.app))?;
    }
    sync_folder(&layout.apps).map_err(failed(&id, &layout.apps))?;
    mark_changed(layout).map_err(failed(&id, &layout.changed()))?;
    Ok(())
}

/// Every app with an `app.json`, by id: packaged ones with their version
/// and whether a trusted key signed them, and those installed by hand.
pub fn list(layout: &Layout, trusted: &[VerifyingKey]) -> Vec<Listed> {
    let mut listed = Vec::new();
    let Ok(entries) = fs::read_dir(&layout.apps) else { return listed };
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|name| Id::parse(name).ok()) else { continue };
        let paths = Paths::new(layout, &id);
        if !paths.app.is_dir() || !paths.app_json().exists() {
            continue;
        }
        let manifest = fs::read(paths.program.join(MANIFEST)).ok();
        let version = manifest.as_deref().and_then(|manifest| version_of(manifest).map(|v| v.to_string()));
        let signed = manifest.as_deref().map(|manifest| {
            fs::read_to_string(paths.program.join(SIGNATURE))
                .is_ok_and(|signature| keys::signer(manifest, &signature, trusted).is_ok())
        });
        let app = fs::read(paths.app_json())
            .map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()));
        let (name, problem) = match app {
            Err(e) => (id.to_string(), Some(format!("{APP_JSON}: {e}"))),
            Ok(app) => {
                let name = app
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(id.as_str())
                    .to_string();
                let problem = match app.get("exec").and_then(Value::as_str) {
                    None => Some(format!("{APP_JSON}: no exec")),
                    Some(exec) => {
                        let program = paths.program.join(exec);
                        (!program.is_file()).then(|| format!("{} is not installed", program.display()))
                    }
                };
                (name, problem)
            }
        };
        let (name, problem) = (printable(&name), problem.as_deref().map(printable));
        listed.push(Listed { id: id.to_string(), name, version, signed, problem });
    }
    listed.sort_by(|a, b| a.id.cmp(&b.id));
    listed
}

/// Finishes or undoes whatever an install or remove left when it was cut
/// short, and says what it did, one line each, for the log. The caller
/// holds the lock ([`install`] and [`remove`] run it themselves).
///
/// - `.stage-incoming`, or `.stage-<id>` while `<id>` is there or nothing
///   was moved aside: an install that had not swapped; removed with its
///   `apps/<id>/*.new`.
/// - `.stage-<id>` with `.old-<id>` and no `<id>`: cut between the two
///   renames of the swap; the new programs are moved in.
/// - `apps/<id>/*.new` for the installed programs' version: the metadata
///   swap is finished; for another version, they are removed.
/// - `.old-<id>`: the programs an install replaced or a remove moved aside;
///   removed. A file there (an app installed by hand) is put back as
///   `<id>` when there is none and the app's `app.json` names it (a remove
///   cut short), and otherwise removed (a takeover's).
/// - `apps/<id>` with no `app.json` or `app.json.new` (a remove cut short,
///   or a first install undone): its program folder is removed (a program
///   file never is), and the folder too if empty; otherwise it becomes
///   `.kept-<id>`, or stays where it is if there is kept data already.
///
/// `apps/.changed` is marked if anything was done.
pub fn recover(layout: &Layout) -> Vec<String> {
    let mut done = Vec::new();
    let incoming = layout.programs.join(INCOMING);
    if incoming.exists() {
        done.push(match fs::remove_dir_all(&incoming) {
            Ok(()) => format!("removed a package cut off while it was read ({INCOMING})"),
            Err(e) => format!("could not remove {}: {e}", incoming.display()),
        });
    }
    let mut ids = BTreeMap::new();
    for folder in [&layout.programs, &layout.apps] {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let name = name.strip_prefix(STAGE).or_else(|| name.strip_prefix(OLD)).unwrap_or(name);
            if let Ok(id) = Id::parse(name) {
                ids.insert(id.to_string(), id);
            }
        }
    }
    for id in ids.values() {
        recover_app(layout, id, &mut done);
    }
    if !done.is_empty() {
        if let Err(e) = mark_changed(layout) {
            done.push(format!("could not mark {}: {e}", layout.changed().display()));
        }
    }
    done
}

fn recover_app(layout: &Layout, id: &Id, done: &mut Vec<String>) {
    let paths = Paths::new(layout, id);
    let mut report = |what: &str, result: io::Result<()>| {
        done.push(match result {
            Ok(()) => format!("{id}: {what}"),
            Err(e) => format!("{id}: could not finish ({what}): {e}"),
        })
    };

    if paths.stage.exists() {
        if is_there(&paths.program) || !is_there(&paths.old) {
            // The next metadata first: without the staging it could be
            // taken for the installed version's.
            let result = remove_next(&paths).and_then(|()| fs::remove_dir_all(&paths.stage));
            report("removed an install that had not swapped", result);
        } else {
            let result = fs::rename(&paths.stage, &paths.program).and_then(|()| sync_folder(&layout.programs));
            report("moved in the programs of an install cut short", result);
        }
    }

    let app_json_new = paths.app_json_new().exists();
    if app_json_new || paths.icon_new().exists() {
        let next = if app_json_new { paths.app_json_new() } else { paths.app_json() };
        let next = version_in(&next).and_then(|text| Version::parse(&text).ok());
        let installed = fs::read(paths.program.join(MANIFEST)).ok().and_then(|manifest| version_of(&manifest));
        if next.is_some() && next == installed {
            report("finished the metadata of an install cut short", finish_metadata(&paths));
        } else {
            report("removed the metadata of an install that had not swapped", remove_next(&paths));
        }
    }

    if is_folder(&paths.old) {
        report("removed old programs", fs::remove_dir_all(&paths.old));
    } else if is_there(&paths.old) {
        // A program file moved aside: by a remove cut short while the app's
        // `app.json` still names it, put back; else (a takeover's) removed.
        if !is_there(&paths.program) && names_program(&paths) {
            let result = fs::rename(&paths.old, &paths.program).and_then(|()| sync_folder(&layout.programs));
            report("put back the program of a remove cut short", result);
        } else {
            report("removed an old program", remove_old(&paths.old));
        }
    }

    // An app folder without `app.json` (or the next one): a remove cut
    // short, or a first install undone above. Its programs go; its folder
    // goes if empty, else its data is kept as a remove with `keep_data`
    // would, unless kept data is there already, when it is left in place.
    if paths.app.is_dir() && !paths.app_json().exists() && !paths.app_json_new().exists() {
        if is_folder(&paths.program) {
            let result = fs::rename(&paths.program, &paths.old)
                .and_then(|()| sync_folder(&layout.programs))
                .and_then(|()| fs::remove_dir_all(&paths.old));
            report("removed the programs of a remove cut short", result);
        }
        let empty = fs::read_dir(&paths.app).map(|mut entries| entries.next().is_none());
        match empty {
            Ok(true) => {
                let result = fs::remove_dir(&paths.app).and_then(|()| sync_folder(&layout.apps));
                report("removed the empty folder of an app not installed", result);
            }
            Ok(false) if !paths.kept.exists() => {
                let result = fs::rename(&paths.app, &paths.kept).and_then(|()| sync_folder(&layout.apps));
                report(&format!("kept the data of an app not installed in {KEPT}{id}"), result);
            }
            Ok(false) => {}
            Err(e) => report("could not read the folder of an app not installed", Err(e)),
        }
    }
}

/// Whether `path` is there, a link counting as itself.
fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Whether `path` is a folder, not a link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// What `app.json` (or `app.json.new`) at `path` gives as `exec`.
fn exec_in(path: &Path) -> Option<String> {
    let app: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    app.get("exec").and_then(Value::as_str).map(str::to_string)
}

/// Whether the app's `app.json` names `programs/<id>` itself as its
/// program, as one installed by hand does.
fn names_program(paths: &Paths) -> bool {
    exec_in(&paths.app_json()).is_some_and(|exec| Path::new(&exec) == paths.program)
}

/// The app whose `app.json` names `program` as its program.
fn program_of(layout: &Layout, program: &Path) -> Option<Id> {
    fs::read_dir(&layout.apps).ok()?.flatten().find_map(|entry| {
        let id = Id::parse(entry.file_name().to_str()?).ok()?;
        let exec = exec_in(&layout.apps.join(id.as_str()).join(APP_JSON))?;
        (Path::new(&exec) == program).then_some(id)
    })
}

/// Removes `.old-<id>`: a program folder, or a program file taken over.
fn remove_old(old: &Path) -> io::Result<()> {
    if is_folder(old) {
        fs::remove_dir_all(old)
    } else {
        remove_file(old)
    }
}

/// `text` with every control character (tab, newline, escape, ...) shown
/// as `?`, to print safely.
fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// Removes `apps/<id>/*.new`, synced.
fn remove_next(paths: &Paths) -> io::Result<()> {
    remove_file(&paths.app_json_new())?;
    remove_file(&paths.icon_new())?;
    if paths.app.is_dir() {
        sync_folder(&paths.app)?;
    }
    Ok(())
}

fn log(lines: Vec<String>) {
    for line in lines {
        eprintln!("recovered: {line}");
    }
}

/// The version `app.json` (or `app.json.new`) at `path` gives, as written.
fn version_in(path: &Path) -> Option<String> {
    let app: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    app.get("version").and_then(Value::as_str).map(str::to_string)
}

/// The version a manifest gives.
fn version_of(manifest: &[u8]) -> Option<Version> {
    let manifest: Value = serde_json::from_slice(manifest).ok()?;
    Version::parse(manifest.get("version")?.as_str()?).ok()
}

/// Removes a file, if it is there.
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Copies `from` to a new `to` (replacing one there), synced.
fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
    write_synced(to, &fs::read(from)?)
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Writes `apps/.changed` with the time, and sets its time to now.
fn mark_changed(layout: &Layout) -> io::Result<()> {
    let now = SystemTime::now();
    let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let path = layout.changed();
    write_synced(&path, format!("{seconds}\n").as_bytes())?;
    File::options().write(true).open(&path)?.set_modified(now)
}

/// The lock that keeps installs and removes one at a time; released when
/// dropped.
pub struct Lock {
    #[cfg_attr(not(unix), allow(dead_code))]
    file: File,
}

/// Takes the lock: an exclusive `flock` on `programs/.lock`, refused at
/// once if another install or remove holds it. Creates `programs` if it is
/// not there.
pub fn lock(layout: &Layout) -> Result<Lock> {
    fs::create_dir_all(&layout.programs).map_err(|e| Error(format!("{}: {e}", layout.programs.display())))?;
    let path = layout.programs.join(LOCK);
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| Error(format!("{}: {e}", path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        // SAFETY: flock on a descriptor this function owns.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::WouldBlock {
                return err("another install is running");
            }
            return Err(Error(format!("{}: {e}", path.display())));
        }
    }
    Ok(Lock { file })
}

#[cfg(unix)]
impl Drop for Lock {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        // SAFETY: flock on the descriptor the lock owns.
        unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use ed25519_dalek::SigningKey;
    use serde_json::json;

    use super::super::pack::{pack, Input};
    use super::super::read::{self, FAIL_AFTER};
    use super::super::{APP_JSON, DEVICE, ICON, MANIFEST, SIGNATURE};
    use super::*;

    /// A fresh layout: `apps/` and `programs/` in a temporary folder.
    fn temp_layout() -> (tempfile::TempDir, Layout) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout { apps: dir.path().join("apps"), programs: dir.path().join("programs") };
        std::fs::create_dir(&layout.apps).unwrap();
        std::fs::create_dir(&layout.programs).unwrap();
        (dir, layout)
    }

    /// A package of `app` (its `app.json`), with `bin/hello` holding
    /// `program`, and `icon` if given.
    fn package_of(app: serde_json::Value, program: &[u8], icon: Option<&[u8]>, key: Option<&SigningKey>) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join(APP_JSON), app.to_string()).unwrap();
        if let Some(icon) = icon {
            std::fs::write(root.join(ICON), icon).unwrap();
        }
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/hello"), program).unwrap();
        let input = Input { folder: root.to_path_buf(), programs: vec![root.join("build/hello")] };
        let mut out = Vec::new();
        pack(&input, key, &mut out).unwrap();
        out
    }

    fn hello_json(version: &str) -> serde_json::Value {
        json!({ "id": "hello", "name": "Hello", "version": version, "exec": "bin/hello" })
    }

    /// `hello` at `version`, its program `program-<version>`.
    fn hello(version: &str, icon: Option<&[u8]>) -> Vec<u8> {
        package_of(hello_json(version), format!("program-{version}").as_bytes(), icon, None)
    }

    fn install_ok(layout: &Layout, package: &[u8]) -> Installed {
        install(layout, package, &[], false).unwrap()
    }

    /// Every file under the layout, with its bytes.
    fn tree(layout: &Layout) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    out.insert(path.strip_prefix(root).unwrap().to_path_buf(), b"/".to_vec());
                    walk(root, &path, out);
                } else {
                    out.insert(path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
                }
            }
        }
        let root = layout.apps.parent().unwrap();
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    /// No staging, previous or next file is left anywhere.
    fn assert_clean(layout: &Layout) {
        for path in tree(layout).keys() {
            let name = path.file_name().unwrap().to_string_lossy();
            assert!(
                !name.starts_with(".stage-") && !name.starts_with(".old-") && !name.ends_with(".new"),
                "{} left over",
                path.display()
            );
        }
    }

    /// The installed `hello`: its program's bytes and its app.json's version.
    fn installed_hello(layout: &Layout) -> (String, String) {
        let program = std::fs::read_to_string(layout.programs.join("hello/bin/hello")).unwrap();
        let app: serde_json::Value =
            serde_json::from_slice(&std::fs::read(layout.apps.join("hello/app.json")).unwrap()).unwrap();
        (program, app["version"].as_str().unwrap().to_string())
    }

    /// Sets `.changed` far in the past, so a change is seen as its time
    /// moving.
    fn age_changed(layout: &Layout) -> SystemTime {
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        std::fs::write(layout.changed(), "old").unwrap();
        std::fs::File::options().write(true).open(layout.changed()).unwrap().set_modified(old).unwrap();
        old
    }

    fn changed_since(layout: &Layout, old: SystemTime) -> bool {
        std::fs::metadata(layout.changed()).unwrap().modified().unwrap() > old
    }

    #[test]
    fn installing_puts_the_program_and_app_json_in_place_and_marks_a_change() {
        let (_dir, layout) = temp_layout();
        let package = hello("1.0", Some(b"icon-1"));
        let installed = install_ok(&layout, &package);
        assert_eq!(installed, Installed { id: "hello".into(), version: "1.0".into(), previous: None, signer: None });
        assert_eq!(installed_hello(&layout), ("program-1.0".into(), "1.0".into()));
        assert_eq!(std::fs::read(layout.apps.join("hello/icon.png")).unwrap(), b"icon-1");
        assert!(layout.programs.join("hello").join(MANIFEST).is_file());
        assert!(!layout.programs.join("hello").join(APP_JSON).exists());
        assert!(layout.changed().is_file());
        assert_clean(&layout);

        let old = age_changed(&layout);
        install_ok(&layout, &hello("1.1", None));
        assert!(changed_since(&layout, old));
        assert_ne!(std::fs::read(layout.changed()).unwrap(), b"old");
    }

    #[test]
    fn an_update_keeps_the_apps_own_files_and_replaces_the_icon_or_removes_it() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", Some(b"icon-1")));
        std::fs::write(layout.apps.join("hello/settings.json"), "mine").unwrap();
        let installed = install_ok(&layout, &hello("2.0", Some(b"icon-2")));
        assert_eq!(installed.previous.as_deref(), Some("1.0"));
        assert_eq!(installed_hello(&layout), ("program-2.0".into(), "2.0".into()));
        assert_eq!(std::fs::read(layout.apps.join("hello/icon.png")).unwrap(), b"icon-2");
        assert_eq!(std::fs::read(layout.apps.join("hello/settings.json")).unwrap(), b"mine");

        let installed = install_ok(&layout, &hello("3.0", None));
        assert_eq!(installed.previous.as_deref(), Some("2.0"));
        assert!(!layout.apps.join("hello/icon.png").exists());
        assert_eq!(std::fs::read(layout.apps.join("hello/settings.json")).unwrap(), b"mine");
        assert_clean(&layout);
    }

    #[cfg(unix)]
    #[test]
    fn an_update_while_the_app_runs_leaves_it_running_on_its_old_files() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &package_of(hello_json("1.0"), b"#!/bin/sh\nsleep 5\n", None, None));
        let program = layout.programs.join("hello/bin/hello");
        let mut child = std::process::Command::new(&program).spawn().unwrap();
        let v2 = b"#!/bin/sh\necho two\n";
        install_ok(&layout, &package_of(hello_json("2.0"), v2, None, None));
        assert!(child.try_wait().unwrap().is_none(), "the running app was stopped");
        assert_eq!(std::fs::read(&program).unwrap(), v2);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_package_for_another_device_is_refused_and_nothing_changes() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        let before = tree(&layout);
        let mut app = hello_json("2.0");
        app["devices"] = json!(["onyx"]);
        let error = install(&layout, &package_of(app, b"x", None, None)[..], &[], false).unwrap_err();
        assert!(error.0.contains("onyx"), "{error}");
        assert_eq!(tree(&layout), before);

        // Naming this device installs.
        let mut app = hello_json("2.0");
        app["devices"] = json!(["onyx", DEVICE]);
        install(&layout, &package_of(app, b"x", None, None)[..], &[], false).unwrap();
    }

    #[test]
    fn a_package_needing_a_newer_launcher_or_the_launchers_own_is_refused() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        let before = tree(&layout);
        let mut app = hello_json("2.0");
        app["min_launcher"] = json!("999");
        let error = install(&layout, &package_of(app, b"x", None, None)[..], &[], false).unwrap_err();
        assert!(error.0.contains("needs launcher 999"), "{error}");
        let launcher = json!({ "id": "launcher", "kind": "launcher", "version": "9", "exec": "bin/hello" });
        let error = install(&layout, &package_of(launcher, b"x", None, None)[..], &[], false).unwrap_err();
        assert!(error.0.contains("launcher's own"), "{error}");
        assert_eq!(tree(&layout), before);
    }

    #[test]
    fn a_failed_install_leaves_the_old_app_and_no_staging() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        let before = tree(&layout);
        let listed = list(&layout, &[]);

        // v2 with its program's bytes changed after packing: the hash fails.
        let mut tar = Vec::new();
        flate2::read::GzDecoder::new(&hello("2.0", None)[..]).read_to_end(&mut tar).unwrap();
        let at = tar.windows(11).position(|w| w == b"program-2.0").unwrap();
        tar[at..at + 11].copy_from_slice(b"PROGRAM-2.0");
        let mut bad = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut bad, &tar).unwrap();
        let bad = bad.finish().unwrap();

        let error = install(&layout, &bad[..], &[], false).unwrap_err();
        assert!(error.0.contains("bin/hello"), "{error}");
        assert_eq!(tree(&layout), before);
        assert_eq!(list(&layout, &[]), listed);
        assert_clean(&layout);
    }

    #[test]
    fn a_full_volume_refuses_and_leaves_the_old_app() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        let before = tree(&layout);
        FAIL_AFTER.with(|limit| limit.set(1));
        let result = install(&layout, &hello("2.0", None)[..], &[], false);
        FAIL_AFTER.with(|limit| limit.set(0));
        let error = result.unwrap_err();
        assert_eq!(error.0, "no space left on the unit for hello");
        assert_eq!(installed_hello(&layout), ("program-1.0".into(), "1.0".into()));
        assert_eq!(tree(&layout), before);
        assert_clean(&layout);
    }

    #[test]
    fn removing_takes_the_app_and_its_data_or_keeps_the_data_for_a_reinstall() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", Some(b"icon")));
        std::fs::write(layout.apps.join("hello/data"), "mine").unwrap();
        let old = age_changed(&layout);
        remove(&layout, "hello", false).unwrap();
        assert!(!layout.apps.join("hello").exists());
        assert!(!layout.programs.join("hello").exists());
        assert!(!layout.apps.join(".kept-hello").exists());
        assert!(changed_since(&layout, old));
        assert!(list(&layout, &[]).is_empty());

        install_ok(&layout, &hello("1.0", None));
        std::fs::write(layout.apps.join("hello/data"), "kept").unwrap();
        remove(&layout, "hello", true).unwrap();
        assert!(!layout.apps.join("hello").exists());
        assert!(!layout.programs.join("hello").exists());
        assert_eq!(std::fs::read(layout.apps.join(".kept-hello/data")).unwrap(), b"kept");
        assert!(!layout.apps.join(".kept-hello").join(APP_JSON).exists());
        assert!(list(&layout, &[]).is_empty());

        // Keeping again replaces the older kept data.
        install_ok(&layout, &hello("1.0", None));
        assert_eq!(std::fs::read(layout.apps.join("hello/data")).unwrap(), b"kept");
        assert!(!layout.apps.join(".kept-hello").exists());
        std::fs::write(layout.apps.join("hello/data"), "newer").unwrap();
        remove(&layout, "hello", true).unwrap();
        assert_eq!(std::fs::read(layout.apps.join(".kept-hello/data")).unwrap(), b"newer");

        install_ok(&layout, &hello("2.0", None));
        assert_eq!(std::fs::read(layout.apps.join("hello/data")).unwrap(), b"newer");
        assert_eq!(installed_hello(&layout), ("program-2.0".into(), "2.0".into()));
        assert_clean(&layout);
    }

    #[test]
    fn removing_an_app_not_installed_says_so() {
        let (_dir, layout) = temp_layout();
        assert_eq!(remove(&layout, "hello", false).unwrap_err().0, "hello is not installed");
        assert!(remove(&layout, "../apps", false).is_err());
        assert!(remove(&layout, ".kept-hello", false).is_err());
    }

    #[test]
    fn listing_shows_versions_signers_and_hand_installed_apps() {
        let (_dir, layout) = temp_layout();
        let key = SigningKey::from_bytes(&[3; 32]);
        let trusted = [key.verifying_key()];
        let signed = package_of(hello_json("1.2"), b"x", None, Some(&key));
        assert_eq!(install(&layout, &signed[..], &trusted, true).unwrap().signer, Some(0));
        let other = json!({ "id": "other", "version": "0.1", "exec": "bin/hello" });
        install_ok(&layout, &package_of(other, b"y", None, None));
        for (id, app) in [
            ("old", json!({ "name": "Old", "exec": "/bin/sh" })),
            ("gone", json!({ "name": "Gone", "exec": "/nowhere/app" })),
        ] {
            std::fs::create_dir(layout.apps.join(id)).unwrap();
            std::fs::write(layout.apps.join(id).join(APP_JSON), app.to_string()).unwrap();
        }
        std::fs::create_dir(layout.apps.join("broken")).unwrap();
        std::fs::write(layout.apps.join("broken").join(APP_JSON), "{").unwrap();
        // Not apps: a folder without app.json, kept data, a stray file.
        std::fs::create_dir(layout.apps.join("empty")).unwrap();
        std::fs::create_dir(layout.apps.join(".kept-x")).unwrap();

        let listed = list(&layout, &trusted);
        let ids: Vec<&str> = listed.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(ids, ["broken", "gone", "hello", "old", "other"]);
        let by = |id: &str| listed.iter().find(|app| app.id == id).unwrap().clone();
        let hello = by("hello");
        assert_eq!(
            (hello.name.as_str(), hello.version.as_deref(), hello.signed, hello.problem),
            ("Hello", Some("1.2"), Some(true), None)
        );
        let other = by("other");
        assert_eq!(
            (other.name.as_str(), other.version.as_deref(), other.signed, other.problem),
            ("other", Some("0.1"), Some(false), None)
        );
        let old = by("old");
        assert_eq!((old.name.as_str(), old.version, old.signed, old.problem), ("Old", None, None, None));
        assert!(by("gone").problem.unwrap().contains("/nowhere/app"));
        assert!(by("broken").problem.unwrap().contains(APP_JSON));

        // Signed by a key no longer trusted reads as unsigned.
        assert_eq!(list(&layout, &[]).iter().find(|app| app.id == "hello").unwrap().signed, Some(false));
        // A program gone from its folder is a problem.
        std::fs::remove_file(layout.programs.join("other/bin/hello")).unwrap();
        assert!(list(&layout, &trusted).iter().find(|app| app.id == "other").unwrap().problem.is_some());
        assert!(layout.programs.join("hello").join(SIGNATURE).is_file());
    }

    /// The state an install of `hello` 2.0 over 1.0 reaches after step 4:
    /// 2.0 staged, its app.json and icon beside 1.0's as `*.new`.
    fn staged_over_v1() -> (tempfile::TempDir, Layout) {
        let (dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", Some(b"icon-1")));
        let stage = layout.programs.join(".stage-hello");
        read::unpack(&hello("2.0", Some(b"icon-2"))[..], &stage, &[], false).unwrap();
        std::fs::rename(stage.join(APP_JSON), layout.apps.join("hello/app.json.new")).unwrap();
        std::fs::rename(stage.join(ICON), layout.apps.join("hello/icon.png.new")).unwrap();
        (dir, layout)
    }

    fn recovered(layout: &Layout) -> (String, String) {
        let old = age_changed(layout);
        let done = recover(layout);
        assert!(!done.is_empty());
        assert!(changed_since(layout, old));
        assert_clean(layout);
        assert!(recover(layout).is_empty(), "a second recovery did more");
        installed_hello(layout)
    }

    /// `staged_over_v1` cut after step 5: 2.0's programs in, 1.0's aside.
    fn swapped() -> (tempfile::TempDir, Layout) {
        let (dir, layout) = staged_over_v1();
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        std::fs::rename(layout.programs.join(".stage-hello"), layout.programs.join("hello")).unwrap();
        (dir, layout)
    }

    /// Recovers a state where no app is left installed.
    fn recovered_away(layout: &Layout) {
        let old = age_changed(layout);
        assert!(!recover(layout).is_empty());
        assert!(changed_since(layout, old));
        assert_clean(layout);
        assert!(recover(layout).is_empty(), "a second recovery did more");
        assert!(list(layout, &[]).is_empty());
    }

    fn icon(layout: &Layout) -> Vec<u8> {
        std::fs::read(layout.apps.join("hello/icon.png")).unwrap()
    }

    #[test]
    fn recovery_finishes_or_undoes_every_interrupted_step() {
        let v1 = || ("program-1.0".to_string(), "1.0".to_string());
        let v2 = || ("program-2.0".to_string(), "2.0".to_string());

        // Nothing to do.
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        assert!(recover(&layout).is_empty());

        // A package cut off while it was read.
        std::fs::create_dir_all(layout.programs.join(".stage-incoming/bin")).unwrap();
        assert_eq!(recovered(&layout), v1());

        // Cut before step 5: staged, the old app still in place.
        let (_dir, layout) = staged_over_v1();
        assert_eq!(recovered(&layout), v1());
        assert_eq!(icon(&layout), b"icon-1");

        // Cut inside step 5: the old app moved aside, the new not yet in.
        let (_dir, layout) = staged_over_v1();
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        assert_eq!(recovered(&layout), v2());
        assert_eq!(icon(&layout), b"icon-2");

        // Cut after step 5: the new program in, its app.json not.
        let (_dir, layout) = swapped();
        assert_eq!(recovered(&layout), v2());
        assert_eq!(icon(&layout), b"icon-2");

        // Cut inside step 6: the icon in, app.json not.
        let (_dir, layout) = swapped();
        std::fs::rename(layout.apps.join("hello/icon.png.new"), layout.apps.join("hello/icon.png")).unwrap();
        assert_eq!(recovered(&layout), v2());
        assert_eq!(icon(&layout), b"icon-2");

        // Cut inside step 6 of a package without an icon (an empty
        // icon.png.new says so): before the old icon went, after it went,
        // and after the empty one went too.
        for cut in 0..3 {
            let (_dir, layout) = swapped();
            std::fs::write(layout.apps.join("hello/icon.png.new"), b"").unwrap();
            if cut >= 1 {
                std::fs::remove_file(layout.apps.join("hello/icon.png")).unwrap();
            }
            if cut >= 2 {
                std::fs::remove_file(layout.apps.join("hello/icon.png.new")).unwrap();
            }
            assert_eq!(recovered(&layout), v2(), "cut {cut}");
            assert!(!layout.apps.join("hello/icon.png").exists(), "cut {cut}");
        }

        // Cut in step 7: only the old program left to remove.
        let (_dir, layout) = swapped();
        std::fs::rename(layout.apps.join("hello/icon.png.new"), layout.apps.join("hello/icon.png")).unwrap();
        std::fs::rename(layout.apps.join("hello/app.json.new"), layout.apps.join("hello/app.json")).unwrap();
        assert_eq!(recovered(&layout), v2());

        // Next metadata for a version that is not the installed program's.
        let (_dir, layout) = staged_over_v1();
        std::fs::remove_dir_all(layout.programs.join(".stage-hello")).unwrap();
        assert_eq!(recovered(&layout), v1());
        assert_eq!(icon(&layout), b"icon-1");

        // An undo cut short: the next metadata gone, the staging not.
        let (_dir, layout) = staged_over_v1();
        std::fs::remove_file(layout.apps.join("hello/app.json.new")).unwrap();
        std::fs::remove_file(layout.apps.join("hello/icon.png.new")).unwrap();
        assert_eq!(recovered(&layout), v1());
        assert_eq!(icon(&layout), b"icon-1");

        // A first install cut before step 5: nothing of it stays.
        let (_dir, layout) = staged_over_v1();
        std::fs::remove_dir_all(layout.programs.join("hello")).unwrap();
        std::fs::remove_file(layout.apps.join("hello/app.json")).unwrap();
        std::fs::remove_file(layout.apps.join("hello/icon.png")).unwrap();
        recovered_away(&layout);
        assert!(!layout.apps.join("hello").exists());
        assert!(!layout.apps.join(".kept-hello").exists());

        // A first install cut after step 3: its folder, empty.
        let (_dir, layout) = temp_layout();
        std::fs::create_dir(layout.apps.join("hello")).unwrap();
        recovered_away(&layout);
        assert!(!layout.apps.join("hello").exists());

        // A first install cut after step 3 had taken back kept data: kept again.
        let (_dir, layout) = temp_layout();
        std::fs::create_dir(layout.apps.join("hello")).unwrap();
        std::fs::write(layout.apps.join("hello/data"), "kept").unwrap();
        std::fs::create_dir(layout.programs.join(".stage-hello")).unwrap();
        recovered_away(&layout);
        assert!(!layout.apps.join("hello").exists());
        assert_eq!(std::fs::read(layout.apps.join(".kept-hello/data")).unwrap(), b"kept");

        // A remove cut after app.json went: the programs go, the data is kept.
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", Some(b"icon")));
        std::fs::write(layout.apps.join("hello/data"), "mine").unwrap();
        std::fs::remove_file(layout.apps.join("hello/app.json")).unwrap();
        recovered_away(&layout);
        assert!(!layout.programs.join("hello").exists());
        assert!(!layout.apps.join("hello").exists());
        assert_eq!(std::fs::read(layout.apps.join(".kept-hello/data")).unwrap(), b"mine");
        assert!(list(&layout, &[]).is_empty());

        // The same with kept data there already: both are left as they are.
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        std::fs::write(layout.apps.join("hello/data"), "newer").unwrap();
        std::fs::create_dir(layout.apps.join(".kept-hello")).unwrap();
        std::fs::write(layout.apps.join(".kept-hello/data"), "older").unwrap();
        std::fs::remove_file(layout.apps.join("hello/app.json")).unwrap();
        recovered_away(&layout);
        assert!(!layout.programs.join("hello").exists());
        assert_eq!(std::fs::read(layout.apps.join("hello/data")).unwrap(), b"newer");
        assert_eq!(std::fs::read(layout.apps.join(".kept-hello/data")).unwrap(), b"older");

        // A remove cut after its programs were moved aside.
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        std::fs::remove_file(layout.apps.join("hello/app.json")).unwrap();
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        recovered_away(&layout);
        assert!(!layout.programs.join(".old-hello").exists());
        assert!(!layout.apps.join("hello").exists());
    }

    /// An app put on by `install-app.sh`: its program a file at
    /// `programs/<program>`, and `apps/<id>/app.json` naming it by its
    /// absolute path.
    fn hand_install(layout: &Layout, id: &str, program: &str) {
        std::fs::write(layout.programs.join(program), format!("hand-{program}")).unwrap();
        std::fs::create_dir(layout.apps.join(id)).unwrap();
        let exec = layout.programs.join(program);
        let app = json!({ "name": id, "exec": exec.to_str().unwrap() });
        std::fs::write(layout.apps.join(id).join(APP_JSON), app.to_string()).unwrap();
    }

    /// The layout's tree once the lock file is there.
    fn tree_with_lock(layout: &Layout) -> BTreeMap<PathBuf, Vec<u8>> {
        drop(lock(layout).unwrap());
        tree(layout)
    }

    #[test]
    fn a_package_takes_over_the_hand_installed_app_of_its_id() {
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        std::fs::write(layout.apps.join("hello/settings.json"), "mine").unwrap();
        let installed = install_ok(&layout, &hello("1.0", None));
        assert_eq!(installed.previous, None);
        assert_eq!(installed_hello(&layout), ("program-1.0".into(), "1.0".into()));
        assert_eq!(std::fs::read(layout.apps.join("hello/settings.json")).unwrap(), b"mine");
        assert_clean(&layout);
        let listed = list(&layout, &[]);
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].version.as_deref(), listed[0].problem.as_deref()), (Some("1.0"), None));

        // And the next update is an ordinary one.
        let installed = install_ok(&layout, &hello("2.0", None));
        assert_eq!(installed.previous.as_deref(), Some("1.0"));
        assert_eq!(installed_hello(&layout), ("program-2.0".into(), "2.0".into()));
        assert_clean(&layout);
    }

    #[test]
    fn a_package_whose_id_is_another_apps_program_is_refused() {
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "qsys", "hello");
        let before = tree_with_lock(&layout);
        let error = install(&layout, &hello("1.0", None)[..], &[], false).unwrap_err();
        assert!(error.0.contains("qsys"), "{error}");
        assert_eq!(tree(&layout), before);

        // A program file no app names is refused as well.
        std::fs::remove_dir_all(layout.apps.join("qsys")).unwrap();
        let before = tree(&layout);
        assert!(install(&layout, &hello("1.0", None)[..], &[], false).is_err());
        assert_eq!(tree(&layout), before);
    }

    #[test]
    fn removing_an_id_that_is_only_another_apps_program_is_refused() {
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "qsys", "surface");
        let before = tree_with_lock(&layout);
        assert_eq!(remove(&layout, "surface", false).unwrap_err().0, "surface is not installed");
        assert_eq!(tree(&layout), before);
    }

    #[test]
    fn removing_a_hand_installed_app_takes_its_program_file() {
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        remove(&layout, "hello", false).unwrap();
        assert!(!layout.apps.join("hello").exists());
        assert!(!layout.programs.join("hello").exists());
        assert_clean(&layout);

        // One whose program has another name leaves that alone.
        hand_install(&layout, "qsys", "surface");
        hand_install(&layout, "hello", "qsys");
        remove(&layout, "qsys", false).unwrap();
        assert!(!layout.apps.join("qsys").exists());
        assert_eq!(std::fs::read(layout.programs.join("qsys")).unwrap(), b"hand-qsys");
        assert_eq!(std::fs::read(layout.programs.join("surface")).unwrap(), b"hand-surface");
    }

    #[test]
    fn recovery_leaves_a_hand_installed_program_alone() {
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        assert!(recover(&layout).is_empty());

        // Its folder without app.json: the folder is seen to, the program
        // file is not moved.
        std::fs::remove_file(layout.apps.join("hello").join(APP_JSON)).unwrap();
        std::fs::write(layout.apps.join("hello/data"), "mine").unwrap();
        recovered_away(&layout);
        assert_eq!(std::fs::read(layout.programs.join("hello")).unwrap(), b"hand-hello");
        assert!(!layout.programs.join(".old-hello").exists());
    }

    #[test]
    fn recovery_finishes_or_undoes_a_cut_takeover_or_remove_of_a_hand_installed_app() {
        // A takeover cut inside step 5: the program file aside, the new
        // programs staged.
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        let stage = layout.programs.join(".stage-hello");
        read::unpack(&hello("1.0", None)[..], &stage, &[], false).unwrap();
        std::fs::rename(stage.join(APP_JSON), layout.apps.join("hello/app.json.new")).unwrap();
        std::fs::write(layout.apps.join("hello/icon.png.new"), b"").unwrap();
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        assert_eq!(recovered(&layout), ("program-1.0".into(), "1.0".into()));

        // A takeover cut before step 5: the hand-installed app stays.
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        let stage = layout.programs.join(".stage-hello");
        read::unpack(&hello("1.0", None)[..], &stage, &[], false).unwrap();
        std::fs::rename(stage.join(APP_JSON), layout.apps.join("hello/app.json.new")).unwrap();
        let old = age_changed(&layout);
        assert!(!recover(&layout).is_empty());
        assert!(changed_since(&layout, old));
        assert_clean(&layout);
        assert!(recover(&layout).is_empty());
        assert_eq!(std::fs::read(layout.programs.join("hello")).unwrap(), b"hand-hello");
        assert!(list(&layout, &[])[0].problem.is_none());

        // A remove cut after the program file was moved aside: put back.
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        let old = age_changed(&layout);
        assert!(!recover(&layout).is_empty());
        assert!(changed_since(&layout, old));
        assert_clean(&layout);
        assert!(recover(&layout).is_empty());
        assert_eq!(std::fs::read(layout.programs.join("hello")).unwrap(), b"hand-hello");

        // A remove cut after app.json went too: finished.
        let (_dir, layout) = temp_layout();
        hand_install(&layout, "hello", "hello");
        std::fs::rename(layout.programs.join("hello"), layout.programs.join(".old-hello")).unwrap();
        std::fs::remove_file(layout.apps.join("hello").join(APP_JSON)).unwrap();
        recovered_away(&layout);
        assert!(!layout.programs.join("hello").exists());
        assert!(!layout.apps.join("hello").exists());
    }

    #[test]
    fn removing_only_kept_data_discards_it_unless_asked_to_keep_it() {
        let (_dir, layout) = temp_layout();
        install_ok(&layout, &hello("1.0", None));
        std::fs::write(layout.apps.join("hello/data"), "kept").unwrap();
        remove(&layout, "hello", true).unwrap();
        assert_eq!(remove(&layout, "hello", true).unwrap_err().0, "hello is not installed");
        assert!(layout.apps.join(".kept-hello").exists());
        let old = age_changed(&layout);
        remove(&layout, "hello", false).unwrap();
        assert!(!layout.apps.join(".kept-hello").exists());
        assert!(changed_since(&layout, old));
        assert_eq!(remove(&layout, "hello", false).unwrap_err().0, "hello is not installed");
    }

    #[test]
    fn listed_names_and_problems_have_no_control_characters() {
        let (_dir, layout) = temp_layout();
        std::fs::create_dir(layout.apps.join("evil")).unwrap();
        let app = json!({ "name": "a\tb\nc\u{1b}[2J", "exec": "/no\nwhere\u{1b}" });
        std::fs::write(layout.apps.join("evil").join(APP_JSON), app.to_string()).unwrap();
        let listed = list(&layout, &[]);
        for text in [&listed[0].name, listed[0].problem.as_ref().unwrap()] {
            assert!(!text.chars().any(char::is_control), "{text:?}");
        }
        assert_eq!(listed[0].name, "a?b?c?[2J");
    }

    #[test]
    fn a_second_install_at_the_same_time_is_refused() {
        let (_dir, layout) = temp_layout();
        let held = lock(&layout).unwrap();
        let error = install(&layout, &hello("1.0", None)[..], &[], false).unwrap_err();
        assert_eq!(error.0, "another install is running");
        assert_eq!(remove(&layout, "hello", false).unwrap_err().0, "another install is running");
        drop(held);
        install_ok(&layout, &hello("1.0", None));
    }
}

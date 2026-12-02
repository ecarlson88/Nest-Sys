# App Packages Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One `.nestapp` file per app, installed, removed and listed on a unit from a computer with one SSH session each, and shown by the launcher without a restart.

**Architecture:** A `package` module in `crates/launcher` holds the format (pack, read, verify) and the on-unit store (install by staging and rename, remove, list, recovery after a power cut). `nest-launcher` gains `install`, `remove` and `list` subcommands that call it; a new host program `nest-app` in the same crate packs and signs, and drives those subcommands over the system's `ssh`. The launcher re-reads its apps when a marker file changes.

**Tech Stack:** Rust 2021; `tar` 0.4 (no default features), `flate2` 1, `sha2` 0.11, `ed25519-dalek` 3.0, `base64` 0.22, `getrandom` 0.3 (`std`), `serde_json` 1, `libc` (unix). The same versions `unfr0zen-core` uses, so `Cargo.lock` gains no new crate versions.

**Spec:** [`tools/launcher/PACKAGES.md`](PACKAGES.md)

## Global Constraints

- Shared code: everything here is in `crates/launcher` and `tools/launcher`, on `feature/launcher`.
- Paths on the unit: apps' folders `/media/data/apps/<id>/` (noexec, 20 MB for all apps), programs `/media/scratch/.nest-apps/<id>/` (exec, about 150 MB free). The launcher itself stays at `/media/scratch/.nest-apps/nest-launcher`.
- Id: `a-z`, `0-9`, `-`; 1 to 32 characters; not starting with `-`. `nest-launcher` is not an id.
- Version: 1 to 4 dot-separated decimal numbers, each fitting a `u32`; compared number by number, a missing number counting as 0 (`1.2` = `1.2.0`).
- Key and signature text: base64, as `unfr0zen-core::bundle` (`signing_key`, `verifying_key`): a private key file holds the 32-byte seed, a public one the 32-byte key, a signature the 64 bytes.
- The launcher runs on the gen 3 only: its device is `"diamond3"`.
- Trusted keys: a list in `crates/launcher/src/package/keys.rs`, empty until Erik adds his (Task 6, Step 9); with it empty, `--require-signature` refuses every package.
- Never a partial install: after any failure or power cut, the old app or the new one.
- Style as AGENTS.md: rustfmt, `cargo clippy --workspace --locked --all-targets -- -D warnings`, comments on current behaviour; commit subjects `launcher: ...` (code) and `docs: ...` (docs only), lowercase.

## Review Focus

1. A package that is hostile or broken (paths with `..`, absolute paths, links, a file the manifest does not list or lists with another hash, two entries with one name, a gzip bomb): refused, nothing changed. Tests in Task 2.
2. A power cut at each point of an install or a remove: the next `nest-launcher` start leaves the old app or the new one, and no staging. Tests in Task 3 (`recover`).
3. A full scratch volume while staging: refused with a clear message, old app untouched, staging removed. Test in Task 3.
4. An install while that app is running: it keeps running on its old files; the next start uses the new. Test in Task 3.
5. Removing the app the launcher would start at boot: the launcher starts on its list, not on a missing app. Covered by `State::boot_app` today; test in Task 4.

## File Structure

```text
crates/launcher/Cargo.toml           + deps; [[bin]] nest-app
crates/launcher/src/lib.rs           + pub mod package
crates/launcher/src/package/mod.rs   Id, Version, AppMeta, errors, DEVICE, limits
crates/launcher/src/package/keys.rs  trusted keys; key and signature text
crates/launcher/src/package/pack.rs  writes a .nestapp
crates/launcher/src/package/read.rs  reads one into a folder, checking everything
crates/launcher/src/package/store.rs Layout; install, remove, list, recover; lock; .changed
crates/launcher/src/catalog.rs       relative exec; Catalog::load takes the programs folder
crates/launcher/src/home.rs          Home::reload
crates/launcher/src/bin/nest-launcher.rs  subcommands; recover at start; reload on .changed
crates/launcher/src/bin/launcher-sim.rs   Catalog::load's new argument
crates/launcher/src/bin/nest-app.rs  the host tool
crates/launcher/tests/nest_app.rs    nest-app against nest-launcher through a stand-in ssh
tools/launcher/APPS.md               "Putting it on a unit" by nest-app
```

---

### Task 1: The format: ids, versions, app.json, keys, packing

**Files:**

- Modify: `crates/launcher/Cargo.toml`, `crates/launcher/src/lib.rs`
- Create: `crates/launcher/src/package/mod.rs`, `crates/launcher/src/package/keys.rs`, `crates/launcher/src/package/pack.rs`

**Interfaces:**

- Produces (in `launcher::package`):
  - `pub const DEVICE: &str = "diamond3";`
  - `pub const MANIFEST: &str = "manifest.json"; pub const SIGNATURE: &str = "manifest.sig"; pub const APP_JSON: &str = "app.json"; pub const ICON: &str = "icon.png";`
  - `pub const MAX_TOTAL: u64 = 100 << 20; pub const MAX_FILES: usize = 1000; pub const MAX_SMALL: u64 = 64 << 10;` (whole unpacked size; entries; `app.json`, `manifest.json`, `manifest.sig`)
  - `pub struct Error(pub String)` with `Display`, `std::error::Error`, `From<std::io::Error>`; `pub type Result<T> = std::result::Result<T, Error>;`
  - `pub struct Id(String)`: `Id::parse(&str) -> Result<Id>`, `as_str(&self) -> &str`, `Display`.
  - `pub struct Version { numbers: [u32; 4], text: String }`: `Version::parse(&str) -> Result<Version>`; `Display` writes `text` as given; `PartialEq`, `Eq`, `PartialOrd` and `Ord` by `numbers` alone (so `1.2` == `1.2.0`).
  - `pub struct AppMeta { pub id: Id, pub name: String, pub version: Version, pub exec: String, pub args: Vec<String>, pub devices: Option<Vec<String>> }`; `AppMeta::parse(bytes: &[u8]) -> Result<AppMeta>`: `exec` must be relative, with no `..`, `.` or empty component, and must start with `bin/`; `name` defaults to the id.
  - `keys.rs`: `pub const TRUSTED: &[&str] = &[];` `pub fn signing_key(text: &str) -> Result<SigningKey>`, `pub fn verifying_key(text: &str) -> Result<VerifyingKey>`, `pub fn public_key_text(&SigningKey) -> String`, `pub fn sign(&SigningKey, manifest: &[u8]) -> String`, `pub fn signer(manifest: &[u8], signature_text: &str, trusted: &[VerifyingKey]) -> Result<usize>` (index of the key that signed it; `Error("bad signature")` otherwise), `pub fn trusted() -> Vec<VerifyingKey>`.
  - `pack.rs`: `pub struct Input { pub folder: PathBuf, pub programs: Vec<PathBuf> }` and `pub fn pack(input: &Input, key: Option<&SigningKey>, out: impl Write) -> Result<AppMeta>`. Members: `app.json` and `icon.png` (if present) from `folder`; each program at `bin/<file name>`; every file under `folder/bin/` at its relative path. Mode 0755 for `bin/` files, 0644 for the rest. Writes `manifest.json` first, then `manifest.sig` if signed, then the members in sorted order. `manifest.json`: `{"format":1,"id":ID,"version":TEXT,"files":{PATH:{"sha256":HEX,"mode":493|420}}}`. Refuses: no `app.json`, invalid `AppMeta`, `exec` not among the members, two members with one path. (A `devices` list without `"diamond3"` is fine: packing is for any device; installing checks.)

- [ ] **Step 1: Add the dependencies and module.** `crates/launcher/Cargo.toml` `[dependencies]`: `base64 = "0.22"`, `ed25519-dalek = "3.0"`, `flate2 = "1"`, `getrandom = { version = "0.3", features = ["std"] }`, `sha2 = "0.11"`, `tar = { version = "0.4", default-features = false }`; `[dev-dependencies] tempfile = "3"`. `lib.rs`: `pub mod package;`.

- [ ] **Step 2: Write the failing tests** in `package/mod.rs` and `package/pack.rs`:

```rust
#[test] fn ids_are_lower_case_letters_digits_and_dashes() {
    for ok in ["hello", "q-sys", "a1", &"x".repeat(32)] { assert!(Id::parse(ok).is_ok(), "{ok}"); }
    for bad in ["", "-a", "Hello", "a_b", "a.b", ".boot", "a/b", "nest-launcher", &"x".repeat(33)] {
        assert!(Id::parse(bad).is_err(), "{bad}");
    }
}
#[test] fn versions_compare_number_by_number() {
    let v = |s| Version::parse(s).unwrap();
    assert!(v("1.10") > v("1.9"));
    assert_eq!(v("1.2"), v("1.2.0"));
    assert!(v("2") > v("1.99.99.99"));
    for bad in ["", "1.", ".1", "1..2", "1.2.3.4.5", "v1", "1.-2", "4294967296"] { assert!(Version::parse(bad).is_err(), "{bad}"); }
}
#[test] fn app_json_needs_id_version_and_exec_inside_bin() {
    let ok = AppMeta::parse(br#"{"id":"hello","version":"1.2.0","exec":"bin/hello"}"#).unwrap();
    assert_eq!((ok.name.as_str(), ok.args.len(), ok.devices), ("hello", 0, None));
    for bad in [r#"{"version":"1","exec":"bin/x"}"#, r#"{"id":"x","exec":"bin/x"}"#, r#"{"id":"x","version":"1"}"#,
                r#"{"id":"x","version":"1","exec":"/bin/x"}"#, r#"{"id":"x","version":"1","exec":"bin/../x"}"#,
                r#"{"id":"x","version":"1","exec":"x"}"#, r#"{"id":"x","version":"1","exec":"bin/x","devices":"diamond3"}"#] {
        assert!(AppMeta::parse(bad.as_bytes()).is_err(), "{bad}");
    }
}
// pack.rs
#[test] fn a_packed_app_lists_every_member_with_its_hash_and_mode() { /* pack a temp folder (app.json, icon.png, bin/data.txt) and one program; untar: members are manifest.json, app.json, bin/data.txt, bin/hello, icon.png; manifest.files has the four with sha256 of their bytes and mode 493 for bin/*, 420 for the others; no manifest.sig */ }
#[test] fn a_signed_package_verifies_against_its_key_only() { /* SigningKey::from_bytes(&[7;32]); manifest.sig present; keys::signer(manifest, sig, &[other, key.verifying_key()]) == Ok(1); with &[other] is Err */ }
#[test] fn packing_refuses_an_exec_it_does_not_hold() { /* app.json exec bin/missing → Err containing "bin/missing" */ }
```

- [ ] **Step 3: Run them to see them fail.** `cargo test -p launcher package::` — FAIL (not defined).

- [ ] **Step 4: Implement** `package/mod.rs`, `package/keys.rs`, `package/pack.rs` to the interfaces above. `pack` builds tar headers with `tar::Header::new_gnu`, mtime 0, uid/gid 0, through `flate2::write::GzEncoder` (default level).

- [ ] **Step 5: Run them to see them pass.** `cargo test -p launcher package::` — PASS.

- [ ] **Step 6: Commit.**

```bash
git add Cargo.lock crates/launcher/Cargo.toml crates/launcher/src/lib.rs crates/launcher/src/package
git commit -m "launcher: add the app package format and packing"
```

### Task 2: Reading a package into a folder, checking everything

**Files:**

- Create: `crates/launcher/src/package/read.rs`

**Interfaces:**

- Consumes: Task 1's `AppMeta`, `Version`, `keys::signer`, the constants.
- Produces: `pub struct Unpacked { pub meta: AppMeta, pub manifest: Vec<u8>, pub signer: Option<usize> }` and `pub fn unpack(source: impl Read, into: &Path, trusted: &[VerifyingKey], require_signature: bool) -> Result<Unpacked>`. `into` must not exist; it is created, files written (with their manifest mode), each `sync_all`ed, the folder synced. On any error `into` is removed and nothing else touched. `app.json`, `manifest.json` and `icon.png` are written into `into` too (the store moves `app.json` and `icon.png` out). An unsigned package with `require_signature` → `Error("unsigned: only signed packages install here")`; a signature that no trusted key matches → `Error("signed by a key this launcher does not trust")` whether or not required.

Checks, in one pass over the entries (order of entries free): only regular files (directories in the tar are skipped; links, devices, FIFOs refused); path relative, components normal, at most 8 deep, UTF-8; no path twice; count ≤ `MAX_FILES`; summed size ≤ `MAX_TOTAL`, counted as bytes are read (a header's size is not trusted); `manifest.json`, `manifest.sig`, `app.json` ≤ `MAX_SMALL`. After the last entry: manifest parses, `format` is 1, its `files` equals the set written (excluding `manifest.json`, `manifest.sig`) with matching SHA-256 and mode 493 or 420; `app.json`'s id and version equal the manifest's; `exec` is a written file with mode 493.

- [ ] **Step 1: Write the failing tests** in `read.rs`, each building its package with Task 1's `pack` or, for hostile ones, by hand with `tar::Builder` (use `Header::set_path` bypass via `header.as_old_mut().name` for `..` and absolute names):

```rust
#[test] fn a_good_package_unpacks_with_its_modes() // bin/hello mode 0755, app.json 0644; meta.id "hello"; signer None
#[test] fn a_signed_package_names_its_signer()      // trusted [k0, k1], signed by k1 → signer Some(1)
#[test] fn an_unsigned_package_is_refused_where_signatures_are_required()
#[test] fn a_signature_by_an_untrusted_key_is_refused_even_when_not_required()
#[test] fn hostile_paths_are_refused()               // "../x", "/etc/x", "bin/../../x", "a/b/c/d/e/f/g/h/i" → Err, `into` absent
#[test] fn links_and_devices_are_refused()           // symlink bin/hello → /bin/sh; hard link; char device
#[test] fn a_file_the_manifest_does_not_list_is_refused()
#[test] fn a_file_whose_hash_differs_is_refused()
#[test] fn a_listed_file_that_is_missing_is_refused()
#[test] fn the_same_path_twice_is_refused()
#[test] fn a_package_larger_than_the_limit_is_refused() // a member of MAX_TOTAL + 1 zero bytes, gzipped (small on disk); Err mentions "too large"; `into` absent
#[test] fn app_json_and_manifest_must_agree()        // manifest version 1.0, app.json 1.1 → Err
#[test] fn rubbish_is_refused()                     // b"not a package", empty input, truncated gzip
```

- [ ] **Step 2: Run them to see them fail.** `cargo test -p launcher package::read` — FAIL.

- [ ] **Step 3: Implement `unpack`.** Wrap each entry's reader in a counting `Read` that errors once the running total passes `MAX_TOTAL`; hash with `sha2::Sha256` while copying to the file. Remove `into` on any error by calling the body in an inner function and `remove_dir_all` on `Err`.

- [ ] **Step 4: Run them to see them pass.** `cargo test -p launcher package::read` — PASS.

- [ ] **Step 5: Commit.** `git add crates/launcher/src/package/read.rs crates/launcher/src/package/mod.rs` then `git commit -m "launcher: read app packages, refusing any that do not check out"`.

### Task 3: The store on the unit: install, remove, list, recover

**Files:**

- Create: `crates/launcher/src/package/store.rs`

**Interfaces:**

- Consumes: Task 2's `unpack`, `Unpacked`; Task 1's types.
- Produces:
  - `pub struct Layout { pub apps: PathBuf, pub programs: PathBuf }`; `Layout::unit() -> Layout` (`/media/data/apps`, `/media/scratch/.nest-apps`); `Layout::changed(&self) -> PathBuf` (`apps/.changed`).
  - `pub struct Installed { pub id: String, pub version: String, pub previous: Option<String>, pub signer: Option<usize> }`
  - `pub fn install(layout: &Layout, source: impl Read, trusted: &[VerifyingKey], require_signature: bool) -> Result<Installed>`
  - `pub fn remove(layout: &Layout, id: &str, keep_data: bool) -> Result<()>` (`Error("<id> is not installed")` when neither folder is there)
  - `pub struct Listed { pub id: String, pub name: String, pub version: Option<String>, pub signed: Option<bool>, pub problem: Option<String> }` and `pub fn list(layout: &Layout, trusted: &[VerifyingKey]) -> Vec<Listed>` (`version` and `signed` are `None` for an app not installed from a package)
  - `pub fn recover(layout: &Layout) -> Vec<String>` (what it did, one line each, for the log)
  - `pub fn lock(layout: &Layout) -> Result<Lock>` (unix: `flock(LOCK_EX | LOCK_NB)` on `programs/.lock`; another holder → `Error("another install is running")`)

Names on disk: staging `programs/.stage-<id>/`, previous `programs/.old-<id>/`, the installed package's `manifest.json` (and `manifest.sig` if any) kept in `programs/<id>/`; next metadata `apps/<id>/app.json.new`, `apps/<id>/icon.png.new`; data kept on remove `apps/.kept-<id>/`.

Install, in order (holding the lock; `recover` first):

1. `unpack` into `.stage-<id>` (id read from the stream, so: unpack to `.stage-incoming`, then rename to `.stage-<id>` once the id is known; recover treats `.stage-incoming` as leftover).
2. Refuse when `meta.devices` is `Some` and lacks `DEVICE`, or when another app's program folder would be this one (it cannot be: folders are by id) — only the device check.
3. If `apps/<id>` is absent and `apps/.kept-<id>` exists, rename it to `apps/<id>`; else create `apps/<id>`.
4. Move `app.json` and `icon.png` from staging to `apps/<id>/*.new`; sync them and the folder.
5. `rename(<id>, .old-<id>)` if `<id>` exists; `rename(.stage-<id>, <id>)`; sync `programs`.
6. `rename(app.json.new, app.json)`; `icon.png.new` → `icon.png`, or remove `icon.png` if the package has none; sync `apps/<id>`.
7. `remove_dir_all(.old-<id>)`; write `apps/.changed` (its content: a counter or the time; what matters is its mtime changes: write then `set_modified` to now).

`recover`, for every id found among the names above:

- `.stage-incoming`, or `.stage-<id>` while `<id>` exists → remove it and any `apps/<id>/*.new`.
- `.stage-<id>` with no `<id>` and `.old-<id>` present → step 5 was interrupted after its first rename: `rename(.stage-<id>, <id>)`.
- `apps/<id>/app.json.new` whose version equals `programs/<id>/manifest.json`'s → finish step 6; otherwise remove the `*.new` files.
- `.old-<id>` with `<id>` present → remove `.old-<id>`.
- `.old-<id>` alone (a remove cut short) → remove it.
  Then write `.changed` if it did anything.

Remove: lock; `recover`; remove `apps/<id>/app.json` (the app leaves the list), sync; `remove_dir_all(programs/<id>)`; then `remove_dir_all(apps/<id>)`, or with `keep_data` rename it to `apps/.kept-<id>` (replacing an older `.kept-<id>`); write `.changed`. Every path is built from a parsed `Id`, never from text as given.

- [ ] **Step 1: Write the failing tests** in `store.rs` on a `tempfile` layout:

```rust
#[test] fn installing_puts_the_program_and_app_json_in_place_and_marks_a_change()
#[test] fn an_update_keeps_the_apps_own_files_and_replaces_the_icon_or_removes_it()
#[test] fn an_update_while_the_app_runs_leaves_it_running_on_its_old_files()
    // unix: bin/hello is a `#!/bin/sh` script that sleeps 5 s; spawn programs/hello/bin/hello; install v2;
    // child.try_wait() is Ok(None) (still running), programs/hello/bin/hello holds v2's bytes; kill the child
#[test] fn a_package_for_another_device_is_refused_and_nothing_changes()
#[test] fn a_failed_install_leaves_the_old_app_and_no_staging()    // second install with a bad hash; listing unchanged; no .stage-*
#[test] fn a_full_volume_refuses_and_leaves_the_old_app()
    // read.rs has a `#[cfg(test)] pub(crate) static FAIL_AFTER: AtomicU64` (0 = off): its file writer fails with
    // ErrorKind::StorageFull once that many bytes are written. Set it, install v2 over v1: Err contains "no space";
    // v1 intact; no .stage-*. Reset it after (tests touching it take a shared Mutex).
#[test] fn removing_takes_the_app_and_its_data_or_keeps_the_data_for_a_reinstall()
#[test] fn removing_an_app_not_installed_says_so()
#[test] fn listing_shows_versions_signers_and_hand_installed_apps()  // a hand-made apps/old/app.json with absolute exec → version None
#[test] fn recovery_finishes_or_undoes_every_interrupted_step()
    // one case per rule above: build the on-disk state by hand, run recover, assert the app folder holds exactly the old or the new version and no .stage-*, .old-*, *.new remain
#[test] fn a_second_install_at_the_same_time_is_refused()          // hold lock(), install → Err "another install is running"
```

- [ ] **Step 2: Run them to see them fail.** `cargo test -p launcher package::store` — FAIL.

- [ ] **Step 3: Implement `store.rs`** to the interfaces and order above. Map `ErrorKind::StorageFull` (and `ENOSPC` raw) to `Error("no space left on the unit for <id>")`.

- [ ] **Step 4: Run them to see them pass.** `cargo test -p launcher package::` — PASS.

- [ ] **Step 5: Commit.** `git add crates/launcher/src/package` then `git commit -m "launcher: install, remove and list packaged apps, surviving power cuts"`.

### Task 4: The launcher shows packaged apps and notices changes

**Files:**

- Modify: `crates/launcher/src/catalog.rs` (`load`, `read_app`), `crates/launcher/src/home.rs`, `crates/launcher/src/bin/nest-launcher.rs` (`Args`, `run`), `crates/launcher/src/bin/launcher-sim.rs:119`

**Interfaces:**

- Consumes: Task 3's `Layout`, `recover`.
- Produces:
  - `Catalog::load(apps: &Path, programs: &Path, check_exec: bool) -> Catalog`: a relative `exec` (as `AppMeta` allows it) resolves to `programs/<id>/<exec>`; an absolute one is used as now. A relative `exec` with `..` or not under `bin/` is skipped with why. Folders whose names start with `.` stay ignored (so `.kept-*` and `.changed` are).
  - `Home::reload(&mut self, catalog: Catalog)`: keeps the focus on the same app id if it is still there, else the same index clamped to the list (Settings and Info entries keep theirs); leaves Settings, Info and a notice as they are.
  - `nest-launcher` options `--programs DIR` (default `/media/scratch/.nest-apps`).

- [ ] **Step 1: Write the failing tests.**

```rust
// catalog.rs
#[test] fn a_relative_exec_runs_from_the_apps_program_folder() {
    // apps/hello/app.json {"id":"hello","version":"1","exec":"bin/hello"}; programs/hello/bin/hello exists
    // load(apps, programs, true).apps[0].exec == programs.join("hello/bin/hello"), problem None
}
#[test] fn a_relative_exec_outside_bin_is_skipped_with_why()   // "bin/../x" → skipped, reason contains "exec"
// home.rs
#[test] fn reloading_keeps_the_focus_on_the_same_app() // apps [a, b, c], focus on c; reload [a, c] → focus on c (index 1)
#[test] fn reloading_without_the_focused_app_stays_in_place() // [a, b, c] focus b; reload [a, c] → index 1 (c); reload [] → Settings
#[test] fn a_removed_last_app_is_not_started_at_boot() // State { last: Some("gone") }.boot_app(["a"]) == None (pins today's behaviour)
```

- [ ] **Step 2: Run them to see them fail.** `cargo test -p launcher` — FAIL (signature, `reload`).

- [ ] **Step 3: Implement.** Update `load` and its four test calls and both bins' calls. In `nest-launcher`'s `run`: before `Catalog::load`, `for line in package::store::recover(&layout) { println!("nest-launcher: {line}") }`; keep `changed_at: Option<SystemTime>` from `fs::metadata(layout.changed()).modified()`; while the list shows (not while an app runs), check it once a second (beside the existing `refreshed` timer); when it differs, `Catalog::load`, log the skipped as at start, `launcher.home.reload(catalog)`, `launcher.redraw()`. Also re-check right after an app returns.

- [ ] **Step 4: Run the tests and clippy.** `cargo test -p launcher && cargo clippy -p launcher --all-targets -- -D warnings` — PASS, no warnings. `cargo run -p launcher --bin launcher-sim` still lists `sim-apps` (absolute exec).

- [ ] **Step 5: Commit.** `git add crates/launcher/src` then `git commit -m "launcher: list packaged apps and read the list again when it changes"`.

### Task 5: `nest-launcher install`, `remove` and `list`

**Files:**

- Modify: `crates/launcher/src/bin/nest-launcher.rs`

**Interfaces:**

- Consumes: Task 3's `install`, `remove`, `list`, `Layout`; Task 1's `keys::trusted`.
- Produces, on any unix (dispatched before the Linux-only screen code, so tests run on macOS too):

```text
nest-launcher install FILE|- [--require-signature] [--apps DIR] [--programs DIR]
    stdout: "installed <id> <version>" (+ " (was <old>)") (+ ", unsigned" | ", signed by key <n>"); exit 0
nest-launcher remove ID [--keep-data] [--apps DIR] [--programs DIR]
    stdout: "removed <id>"; exit 0
nest-launcher list [--apps DIR] [--programs DIR]
    stdout: one line per app, tab-separated: id, name, version or "-", "signed" | "unsigned" | "-", problem or ""
errors: "nest-launcher: <message>" on stderr, exit 1; bad usage exit 2
```

- [ ] **Step 1: Write the failing test** `crates/launcher/tests/subcommands.rs` (`#![cfg(unix)]`), running `env!("CARGO_BIN_EXE_nest-launcher")` with `--apps`/`--programs` in a temp dir: pack with `launcher::package::pack::pack`, pipe to `install -`; assert stdout `"installed hello 1.0.0, unsigned\n"`; `list` line `"hello\tHello\t1.0.0\tunsigned\t"`; `install - --require-signature` with the same bytes exits 1, stderr contains `"unsigned"`; `remove hello` → `"removed hello\n"`, `list` empty; `remove hello` again exits 1.

- [ ] **Step 2: Run it to see it fail.** `cargo test -p launcher --test subcommands` — FAIL.

- [ ] **Step 3: Implement** the dispatch in `main` (first argument `install`, `remove` or `list`; otherwise today's behaviour) and the three commands. `install -` reads stdin; a file path opens it.

- [ ] **Step 4: Run it to see it pass.** `cargo test -p launcher --test subcommands` — PASS.

- [ ] **Step 5: Commit.** `git add crates/launcher/src/bin/nest-launcher.rs crates/launcher/tests/subcommands.rs` then `git commit -m "launcher: install, remove and list apps from the unit's shell"`.

### Task 6: `nest-app`, the host tool

**Files:**

- Modify: `crates/launcher/Cargo.toml` (`[[bin]] name = "nest-app"`)
- Create: `crates/launcher/src/bin/nest-app.rs`, `crates/launcher/tests/nest_app.rs`
- Modify: `crates/launcher/src/package/keys.rs` (Step 9)

**Interfaces:**

- Consumes: Task 1's `pack`, `keys::*`; Task 5's command lines and output.
- Produces:

```text
nest-app pack FOLDER --program PATH [--program PATH]... [--sign KEYFILE] [-o OUT]
    writes OUT (default ./<id>-<version>.nestapp); prints its path, and "signed by <public key>" or "unsigned"
nest-app keygen KEYFILE
    writes KEYFILE (seed, mode 0600 on unix; refuses to overwrite) and KEYFILE.pub; prints the public key
nest-app install UNIT FILE        ssh … root@UNIT /media/scratch/.nest-apps/nest-launcher install -  < FILE
nest-app remove UNIT ID [--keep-data]
nest-app list UNIT
```

`ssh` is the program named by `NEST_SSH` (default `ssh`), with `SSH_OPTS` split on whitespace before `root@UNIT`; its exit status and output pass through. `nest-app install` refuses before connecting when FILE does not read as a package (run `read::unpack` into a temp folder with `require_signature = false`), so a wrong file costs no login. Ids given to `remove` are checked with `Id::parse` before connecting.

- [ ] **Step 1: Write the failing tests.** Unit tests in `nest-app.rs`: `ssh_command("192.0.2.10", "-i k -o A=b", &["list"])` → `["-i","k","-o","A=b","root@192.0.2.10","/media/scratch/.nest-apps/nest-launcher","list"]`; `remove` with id `"../x"` → Err before any command. Integration test `tests/nest_app.rs` (`#![cfg(unix)]`): a stand-in ssh script written to a temp dir that drops options and `root@…` and runs the rest with `/media/scratch/.nest-apps/nest-launcher` replaced by `$NEST_TEST_LAUNCHER --apps $A --programs $P` appended; set `NEST_SSH` to it. Then: `keygen`, `pack --sign`, `install`, `list` shows `signed`; `pack` without `--sign` of v2, `install` → stdout contains `"(was 1.0.0)"`; `remove --keep-data`; `install` again restores the app's own file kept in `.kept-hello`.

- [ ] **Step 2: Run them to see them fail.** `cargo test -p launcher --bin nest-app --test nest_app` — FAIL.

- [ ] **Step 3: Implement `nest-app`.** Plain argument parsing as `nest-launcher` does; `pub fn ssh_command(unit: &str, ssh_opts: &str, remote: &[&str]) -> Vec<String>`; keygen seed from `getrandom::fill`.

- [ ] **Step 4: Run them to see them pass.** `cargo test -p launcher` — PASS; `cargo clippy --workspace --locked --all-targets -- -D warnings` — clean.

- [ ] **Step 5: Check it builds for the unit and for Windows' host.** `sh crates/launcher/build-unit.sh` — writes `build/nest-launcher-armv7`; `cargo check -p launcher --bin nest-app --target x86_64-pc-windows-gnu` if the target is installed (else note it as not checked).

- [ ] **Step 6: Commit.** `git add crates/launcher/Cargo.toml Cargo.lock crates/launcher/src/bin/nest-app.rs crates/launcher/tests/nest_app.rs` then `git commit -m "launcher: add nest-app to pack, sign and install apps from a computer"`.

- [ ] **Step 7: Docs.** In `tools/launcher/APPS.md`: "What an app is" gains the package layout and `app.json`'s `id`, `version`, relative `exec`, `devices`; "Putting it on a unit" becomes `nest-app pack` / `install` / `list` / `remove` (no launcher restart; the running app is not stopped; `--keep-data`); the `rm -r` advice goes; `install-app.sh` is mentioned as the old way, still working. `tools/launcher/PACKAGES.md`'s first paragraph: "Built" with the date. Commit: `git add tools/launcher/APPS.md tools/launcher/PACKAGES.md` then `git commit -m "docs: describe app packages and nest-app"`.

- [ ] **Step 8: On the spare unit (Erik's PC; a cloud session cannot reach it).** Install the new launcher (`install-unit.sh`, reboot), then: pack and install `hello` → listed within about a second, no restart; install it again while it runs → it keeps running, the next start is the new one; `nest-app list`; `remove --keep-data` then install → its settings back; pull the power during an install (twice, at different moments) → after boot, the old or new version, `list` clean. Record results in `tools/launcher/HARDWARE.md` as tried or not.

- [x] **Step 9: Erik's key.** Erik runs `nest-app keygen` somewhere off the repository and keeps the private file safe; its public key goes in `TRUSTED` in `crates/launcher/src/package/keys.rs` (one line, with a comment naming it Erik's). Commit: `launcher: trust erik's app signing key`.

# Publishing from main: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every merge to `main` that changes an app publishes a beta of it to Get apps; `"channel": "stable"` in `app.json` publishes a stable version; a Beta apps setting on the unit chooses which a unit sees.

**Architecture:** The catalog (format 2) holds at most one entry per app per channel. `nest-app` learns channels, build numbers, reading the key from stdin, and pruning; a shell script, `crates/launcher/publish-apps.sh`, decides which apps changed and drives build, check, pack and publish for each; a new workflow runs it after `ci` passes on `main`. On the unit, `Shelf` picks per app the stable entry, or with Beta apps on the newer of the two.

**Tech Stack:** Rust 2021 (`crates/launcher`), POSIX sh tested with dash, GitHub Actions, `gh`, cargo-zigbuild.

**Spec:** `tools/launcher/AUTOPUBLISH.md` (read it first; `tools/launcher/CATALOG.md` for what it builds on).

## Global Constraints

- Catalog `format` is `2`; a format-1 launcher refuses it whole (it already refuses any other format).
- Channels are `"beta"` (default when `app.json` has none) and `"stable"`.
- A beta version is `<app.json version>.<github.run_number>`; `app.json` versions have 1 to 3 numbers; a stable entry never has 4.
- Beta apps is off by default.
- The key is the repository secret `NEST_SIGNING_KEY`, read only by the publish workflow on `main`; the job alone has `contents: write`; `ci.yml` keeps `contents: read`.
- Publish runs never overlap: `concurrency: { group: publish, cancel-in-progress: false }`.
- Upload order is package, then `catalog.json`, then `catalog.sig` (as now).
- Pruning keeps every package an entry names and the 3 newest unnamed betas of each app.
- The launcher is never published by CI.
- AGENTS.md: commit subjects `subsys: lowercase imperative summary`; stage explicit paths; every commit builds and passes `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings` and the `dash crates/launcher/tests/boot/*.sh` tests; end each commit message with the session's `Co-Authored-By` and `Claude-Session` lines. All tasks go in one pull request (a change to `crates/launcher` comes with what it needs everywhere).

## Review Focus

1. A catalog with a beta and a stable entry for the same app, read by a unit with Beta apps off: only the stable one may show, in Get apps and in the update marks. (Task 3, `beta_off_never_offers_a_beta`.)
2. An installed beta (`0.2.0.417`) on a unit that turns Beta apps off, when stable `0.2.0` is published: no update mark, no "update to 0.2.0". (Task 3, `turning_beta_off_never_offers_a_downgrade`.)
3. A publish run that fails between uploading the package and the catalog: the next run must still find the app changed, because the catalog's beta entry still names the older commit. (Task 6, `a_failed_run_is_caught_up_by_the_next`.)
4. An app whose `app.json` cannot be published (Q-SYS) or a folder with no package (Macropad): the run goes on with the others and reports the skip. (Task 6, `an_app_that_does_not_fit_is_skipped`.)
5. `pack --build` on an `app.json` already holding 4 numbers, and `publish --channel stable` of a 4-number package: both refused with a reason, nothing uploaded. (Task 1 and Task 2 tests.)

---

### Task 1: channels and build numbers in `app.json`

**Files:**

- Modify: `crates/launcher/src/package/mod.rs` (`Version`, beside `Kind`, `AppMeta`)
- Test: the module's `mod tests`

**Interfaces:**

- Produces:
  - `pub enum Channel { Beta, Stable }` (`Clone, Copy, Debug, PartialEq, Eq`), `Channel::as_str(self) -> &'static str` (`"beta"`, `"stable"`), `Channel::parse(text: &str) -> Result<Channel>`.
  - `AppMeta.channel: Channel`, `Beta` when `app.json` has no `channel`; any other text is an error naming `channel`.
  - `Version::with_build(&self, build: u32) -> Result<Version>`: appends a fourth number; refused if `self` already has 4. Text is `"{self}.{build}"`.
  - `Version::numbers_written(&self) -> usize`: how many numbers the text has (for the stable check in Task 2).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_build_number_is_a_fourth_number() {
    let v = Version::parse("0.2.0").unwrap().with_build(417).unwrap();
    assert_eq!(v.to_string(), "0.2.0.417");
    assert!(v > Version::parse("0.2.0").unwrap());
    assert!(v < Version::parse("0.2.1").unwrap());
    assert!(Version::parse("0.2.0.1").unwrap().with_build(2).is_err());
}

#[test]
fn the_channel_is_beta_unless_app_json_says_stable() {
    let meta = |extra: &str| AppMeta::parse(format!(r#"{{"id":"a","version":"1","exec":"bin/a"{extra}}}"#).as_bytes());
    assert_eq!(meta("").unwrap().channel, Channel::Beta);
    assert_eq!(meta(r#","channel":"stable""#).unwrap().channel, Channel::Stable);
    assert!(meta(r#","channel":"nightly""#).is_err());
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p launcher --lib package::tests`
Expected: FAIL, `with_build`, `Channel` and `channel` not found.

- [ ] **Step 3: Implement `Channel`, `AppMeta.channel`, `Version::with_build` and `Version::numbers_written`**

`numbers_written` counts the dot-separated parts of `text`. Fix every `AppMeta { .. }` literal the compiler finds.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p launcher --lib package::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/launcher/src/package/mod.rs
git commit -m "launcher: read an app's channel and add build numbers to versions"
```

### Task 2: catalog format 2, one entry per channel

**Files:**

- Modify: `crates/launcher/src/package/published.rs`
- Modify: callers the compiler finds (`crates/launcher/src/bin/nest-app.rs`, `getapps.rs` and `shelf.rs` tests, `home.rs` tests)
- Modify: `tools/launcher/CATALOG.md` ("The catalog": format 2, `channel`)

**Interfaces:**

- Consumes: `Channel`, `Version::numbers_written` (Task 1).
- Produces:
  - `Entry.channel: Channel`; written as `"channel"`; an entry without one is refused (`no channel`).
  - `Entry::for_package(meta: &AppMeta, channel: Channel, url: String, sha256: String, size: u64) -> Entry`
  - `Entry::for_published_package(bytes: &[u8], key: &VerifyingKey, channel: Channel) -> Result<Entry>`: refuses `Stable` when the version has 4 numbers ("a stable version has at most 3 numbers").
  - `const FORMAT: u64 = 2`.
  - `Published::entry(&self, id: &str, channel: Channel) -> Option<&Entry>`
  - `Published::put(&mut self, entry: Entry) -> Result<()>`: replaces the entry of the same id **and channel**; refuses a version not newer than that one.
  - `Published::take(&mut self, id: &str, channel: Option<Channel>) -> Result<Vec<Entry>>`: `None` takes both; error if none was there; raises `serial` once.
  - `Published::parse` skips an entry repeating an (id, channel) pair ("listed twice").

- [ ] **Step 1: Write the failing tests** (in `published.rs`'s `mod tests`; the `entry` helper gains a `channel` argument)

```rust
#[test]
fn an_app_has_one_entry_per_channel() {
    let mut p = Published::default();
    p.put(entry("hello", "1.0.0.5", Channel::Beta)).unwrap();
    p.put(entry("hello", "1.0.0", Channel::Stable)).unwrap();
    assert_eq!(p.apps.len(), 2);
    assert!(p.put(entry("hello", "1.0.0.4", Channel::Beta)).is_err());
    p.put(entry("hello", "1.0.0.6", Channel::Beta)).unwrap();
    assert_eq!(p.entry("hello", Channel::Beta).unwrap().version.to_string(), "1.0.0.6");
    assert_eq!(p.serial, 3);
}

#[test]
fn a_format_1_catalog_is_refused() {
    assert!(Published::parse(br#"{"format":1,"serial":1,"apps":[]}"#).is_err());
}

#[test]
fn taking_out_without_a_channel_takes_both() {
    let mut p = Published::default();
    p.put(entry("hello", "1.0.0.5", Channel::Beta)).unwrap();
    p.put(entry("hello", "1.0.0", Channel::Stable)).unwrap();
    assert_eq!(p.take("hello", None).unwrap().len(), 2);
    assert!(p.apps.is_empty());
    assert!(p.take("hello", None).is_err());
}

#[test]
fn a_stable_package_with_a_build_number_is_refused() {
    // Pack a signed package whose app.json version is "1.0.0.5" (as the
    // existing for_published_package tests pack theirs).
    assert!(Entry::for_published_package(&bytes, &key.verifying_key(), Channel::Stable).is_err());
    assert!(Entry::for_published_package(&bytes, &key.verifying_key(), Channel::Beta).is_ok());
}
```

Update the existing round-trip test so a written catalog reads back with each entry's channel.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p launcher --lib published`
Expected: FAIL to compile (no `channel` argument).

- [ ] **Step 3: Implement the interfaces above; fix every caller**

`nest-app`'s callers pass `Channel::Beta` for now (Task 4 adds `--channel`). Update the doc comment at the top of `published.rs` and CATALOG.md's example with `"format": 2` and `"channel"`.

- [ ] **Step 4: Run the whole workspace's tests and clippy**

Run: `cargo test --workspace --locked && cargo clippy --workspace --locked --all-targets -- -D warnings`
Expected: PASS, no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/launcher/src tools/launcher/CATALOG.md
git commit -m "launcher: give catalog entries a channel, as catalog format 2"
```

### Task 3: the Beta apps setting, and what Get apps offers

**Files:**

- Modify: `crates/launcher/src/state.rs` (`State.beta`, load, save)
- Modify: `crates/launcher/src/home.rs` (`Row::Beta`, `ROWS`, the setting's steps, keeping `shelf.beta` in step)
- Modify: `crates/launcher/src/shelf.rs` (`Shelf.beta`, entry choice, `Row.beta`)
- Modify: `crates/launcher/src/render.rs` (`row_text`, `row_state`)

**Interfaces:**

- Consumes: `Entry.channel`, `Channel` (Tasks 1 and 2).
- Produces:
  - `State.beta: bool`, default `false`, saved as `"beta": true` only when true (as `tz` is), read as a bool.
  - `home::Row::Beta`, placed after `TimeZone`; `ROWS` becomes `[Brightness, ScreenOff, TimeZone, Beta, Back]`. Turning the ring while editing sets it (any step right is On, left is Off); saved as the other settings are.
  - `Shelf.beta: bool`; `Home` sets `shelf.beta = state.beta` when it is made and whenever the setting changes.
  - `Shelf::app_entry(&self, id: &str) -> Option<&Entry>` returns the stable entry, or with `beta` the one with the higher version of stable and beta. `has_update`, `updates` and `rows` use it; the not-installed rows list one row per id through it.
  - `shelf::Row.beta: bool`: the row's `entry` is a beta.
  - `render::row_text(_, Row::Beta)` is `"Beta apps  On"` or `"Beta apps  Off"`; `row_state` puts `" beta"` after the available version: `"Not installed, 0.2.0.417 beta to get"`, `"0.2.0, update to 0.2.0.417 beta"`.

- [ ] **Step 1: Write the failing tests**

In `shelf.rs` (build the catalog with `hello` stable `0.2.0` and beta `0.2.0.417`, and `fresh` beta-only `0.1.0.9`, as the existing tests build theirs):

```rust
#[test]
fn beta_off_never_offers_a_beta() {
    let s = shelf_with(catalog_both(), false);
    let rows = s.rows(&installed(&[]));
    assert_eq!(rows.iter().map(|r| (r.id.as_str(), r.available.as_deref())).collect::<Vec<_>>(), [("hello", Some("0.2.0"))]);
    assert!(!rows[0].beta);
}

#[test]
fn beta_on_offers_the_newer_of_the_two() {
    let s = shelf_with(catalog_both(), true);
    let rows = s.rows(&installed(&[]));
    let hello = rows.iter().find(|r| r.id == "hello").unwrap();
    assert_eq!((hello.available.as_deref(), hello.beta), (Some("0.2.0.417"), true));
    assert!(rows.iter().any(|r| r.id == "fresh"));
}

#[test]
fn turning_beta_off_never_offers_a_downgrade() {
    let s = shelf_with(catalog_both(), false);
    let catalog = installed(&[("hello", "0.2.0.417")]);
    assert!(!s.has_update(&catalog.apps[0]));
    // Offer::Current, as today, is a row with Remove only.
    assert_eq!(s.rows(&catalog)[0].can, Can::Remove);
}

#[test]
fn an_installed_beta_only_app_with_beta_off_can_be_removed() {
    let s = shelf_with(catalog_both(), false);
    let rows = s.rows(&installed(&[("fresh", "0.1.0.9")]));
    assert_eq!(rows.iter().find(|r| r.id == "fresh").unwrap().can, Can::Remove);
}
```

In `state.rs`: `beta_is_off_by_default_and_saved_when_on` (load a missing file: `false`; set `true`, save, load: `true`). In `render.rs`: `row_text(&h, Row::Beta)` is `"Beta apps  Off"`, then `"Beta apps  On"` after `h.state.beta = true`; `row_state` of a beta install row is `"Not installed, 0.2.0.417 beta to get"`. In `home.rs`: editing the Beta row and turning right sets `h.state.beta` and `h.shelf.beta` to `true`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p launcher --lib`
Expected: FAIL to compile (`beta` fields, `Row::Beta`).

- [ ] **Step 3: Implement the interfaces above**

- [ ] **Step 4: Run the tests, clippy, and look at it in the simulator**

Run: `cargo test --workspace --locked && cargo clippy --workspace --locked --all-targets -- -D warnings`
Expected: PASS.
Then publish a beta and a stable of `examples/hello` to a folder (`nest-app publish --folder`, as APPS.md's simulator notes do) and run `cargo run -p launcher --bin launcher-sim -- --catalog DIR --trust KEY.pub`; turn Beta apps on and off and see Get apps change. Take a screenshot of each for the pull request.

- [ ] **Step 5: Commit**

```bash
git add crates/launcher/src/state.rs crates/launcher/src/home.rs crates/launcher/src/shelf.rs crates/launcher/src/render.rs
git commit -m "launcher: add a beta apps setting choosing what get apps offers"
```

### Task 4: `nest-app` for CI

**Files:**

- Modify: `crates/launcher/src/bin/nest-app.rs`
- Modify: `tools/launcher/APPS.md` ("Publishing")

**Interfaces:**

- Consumes: Tasks 1 and 2.
- Produces (usage text and the file's doc comment updated to match):
  - `nest-app pack FOLDER ... [--build N]`: the packed `app.json`'s version is `version.with_build(N)`; refused when it already has 4 numbers.
  - `--sign -` (in `pack`, `publish`, `unpublish`): the key file's text is read from stdin.
  - `nest-app publish FILE --sign KEYFILE [--channel beta|stable] [--folder DIR]`: default `beta`.
  - `nest-app unpublish ID --sign KEYFILE [--channel beta|stable] [--folder DIR]`: both channels when left out.
  - `nest-app catalog`: each line `id\tkind\tchannel\tversion\tsize\tbranch commit`.
  - `nest-app meta FOLDER`: prints `id\tversion\tchannel\tprogram\tcheck` from `FOLDER/app.json` (`program` is `exec` without `bin/`; `check` is `nocheck` when `app.json` has `"ci": {"start_check": false}`, else `check`), exit 0; exit 1 with one line on stderr when the file is missing, does not read, or `exec` is not `bin/<one name>`.
  - `nest-app prune [--keep N] [--folder DIR]`: no key needed. Deletes the release's `*.nestapp` files that no catalog entry names, except the `N` (default 3) newest by version of each id; prints each deleted name. `Release::delete(&self, name: &str) -> Result<(), String>` (`gh release delete-asset apps NAME --repo ... --yes`, or removing the file from the folder).

- [ ] **Step 1: Write the failing tests** (beside `publishing_to_a_folder_adds_replaces_and_takes_out`, reusing its helpers)

```rust
#[test]
fn pack_adds_a_build_number() { /* pack examples-style folder with version "0.2.0", --build 7: out file "x-0.2.0.7.nestapp", its app.json version "0.2.0.7"; with version "0.2.0.1", --build 7 is an error */ }

#[test]
fn beta_and_stable_are_published_side_by_side() { /* publish x-0.2.0.7 (beta) then x-0.2.0 --channel stable to a folder: catalog has both; unpublish x --channel beta leaves the stable */ }

#[test]
fn prune_keeps_named_packages_and_the_three_newest_betas() { /* folder release with betas 0.2.0.1..=0.2.0.6 published one after another and stable 0.2.0: after prune the folder holds 0.2.0, 0.2.0.6 (named) and 0.2.0.3..=0.2.0.5 */ }

#[test]
fn meta_refuses_an_exec_outside_bin() { /* app.json with "exec":"/media/scratch/.nest-apps/x": error; "exec":"bin/x": "x\t1\tbeta\tx\tcheck" */ }
```

`--sign -` is tested in Task 6 through the script.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p launcher --bin nest-app`
Expected: FAIL.

- [ ] **Step 3: Implement the interfaces above**

- [ ] **Step 4: Run the tests and clippy**

Run: `cargo test --workspace --locked && cargo clippy --workspace --locked --all-targets -- -D warnings`
Expected: PASS.

- [ ] **Step 5: Update APPS.md's "Publishing"**: CI publishes on merge (link AUTOPUBLISH.md); how to promote (`"channel": "stable"` and a newer version); the by-hand commands with `--channel` kept for when CI is down.

- [ ] **Step 6: Commit**

```bash
git add crates/launcher/src/bin/nest-app.rs tools/launcher/APPS.md
git commit -m "launcher: publish by channel, with build numbers and pruning"
```

### Task 5: build any app for the unit, and the start-and-stop check

**Files:**

- Modify: `crates/launcher/build-unit.sh`
- Create: `crates/launcher/start-check.sh`
- Create: `crates/launcher/tests/boot/start.sh`
- Modify: `.github/workflows/ci.yml` (run `start.sh` with the other boot tests)

**Interfaces:**

- Produces:
  - `sh crates/launcher/build-unit.sh [PACKAGE PROGRAM]`: default `launcher nest-launcher`; writes and prints `build/PROGRAM-armv7`. Nothing else changes (`build/nest-launcher-armv7` as before).
  - `sh crates/launcher/start-check.sh PROGRAM`: starts `PROGRAM` with no `NEST_APP_DIR` (the apps' simulator path), fails if it has exited after `NEST_START_WAIT` seconds (default 3), sends SIGTERM, fails if it has not exited `NEST_STOP_WAIT` seconds (default 3) later (and then kills it). One line on stderr says which. Exit 0 on pass.

- [ ] **Step 1: Write the failing test** `crates/launcher/tests/boot/start.sh`, in the style of `app.sh` (sourcing `lib.sh`), with three stand-in programs written to a temporary folder and the waits set to 1 s:
  - `sleep 30` with a TERM trap that exits: passes.
  - `exit 1`: fails, stderr says it exited at start.
  - a loop that ignores TERM: fails, stderr says it did not stop.

- [ ] **Step 2: Run it to see it fail**

Run: `dash crates/launcher/tests/boot/start.sh`
Expected: FAIL (no `start-check.sh`).

- [ ] **Step 3: Write `start-check.sh`; give `build-unit.sh` its two optional arguments**

- [ ] **Step 4: Run the boot tests, and the check on the real apps**

Run: `for t in host app edits start; do dash crates/launcher/tests/boot/$t.sh; done`
Expected: PASS.
Run, for each of `pomodoro timer spotify`: `cargo build --locked -p ID --bin ID && sh crates/launcher/start-check.sh target/debug/ID`
Expected: PASS for each. Any that fails: note why; if it is the app's simulator needing something CI lacks, the app gets `"ci": {"start_check": false}` in Task 6 and a line in its README, and say so to Erik.

- [ ] **Step 5: Commit**

```bash
git add crates/launcher/build-unit.sh crates/launcher/start-check.sh crates/launcher/tests/boot/start.sh .github/workflows/ci.yml
git commit -m "launcher: build any app for the unit and check it starts and stops"
```

### Task 6: `publish-apps.sh`

**Files:**

- Create: `crates/launcher/publish-apps.sh`
- Create: `crates/launcher/tests/boot/publish.sh`
- Modify: `.github/workflows/ci.yml` (run `publish.sh` with the boot tests)

**Interfaces:**

- Consumes: `nest-app meta|pack --build --sign -|publish --channel|catalog|prune` (Task 4), `build-unit.sh PACKAGE PROGRAM`, `start-check.sh` (Task 5).
- Produces: `sh crates/launcher/publish-apps.sh [ID...]`, run from the repository root:
  - Environment: `NEST_SIGNING_KEY` (the key file's text; required), `NEST_BUILD` (the fourth number; required), `NEST_APP` (the `nest-app` program; default `nest-app` on `PATH`), `NEST_PUBLISH_FOLDER` (publish to a folder, for the test; passed as `--folder`), `NEST_SKIP_BUILD` (test only: take `build/PROGRAM-armv7` and `target/debug/PROGRAM` as already there).
  - With IDs, those apps; without, every `apps/*/` folder.
  - For each: `nest-app meta apps/ID/package`, or skip with its reason. The crate is `apps/ID/` (`name` in its `Cargo.toml`); none there: skip. Changed when the catalog's beta entry for ID is missing, or `git diff --quiet COMMIT HEAD -- apps/ID crates/nest-ui crates/launcher/src/package Cargo.lock` fails for the commit its `source` names (also when that commit is unknown to git); with IDs given, always changed. Unchanged: skip.
  - Changed: build for the unit; `cargo build --locked -p CRATE --bin PROGRAM` and `start-check.sh` unless `meta`'s fifth column is `nocheck`; pack with `--build $NEST_BUILD --sign -`; publish as beta. If the channel is `stable` and the catalog has no stable entry for ID or an older one, pack again without `--build` and publish with `--channel stable`.
  - After all apps: `nest-app prune`.
  - Prints a summary: one line per app, `ID: published 0.2.0.417 beta[, 0.2.0 stable]`, `ID: unchanged`, or `ID: skipped (REASON)`; also appended to `$GITHUB_STEP_SUMMARY` when set. Exit 1 if any changed app failed to build, check, pack or publish (the others still run); skips are not failures.
  - The key goes to `nest-app` only through stdin (`printf '%s\n' "$NEST_SIGNING_KEY" | ...`); it is never written to a file or echoed.

- [ ] **Step 1: Write the failing test** `crates/launcher/tests/boot/publish.sh`: a temporary git repository with `apps/one/` (a crate folder with `Cargo.toml` and `package/app.json`, beta), `apps/two/` (stable), `apps/odd/` (`exec` outside `bin/`), `apps/empty/` (no package); stand-in programs under `build/` and `target/debug/` (shell scripts that sleep and exit on TERM); `NEST_SKIP_BUILD=1`, `NEST_PUBLISH_FOLDER` a temporary folder, a key made with `nest-app keygen`, `NEST_APP` the workspace's built `target/debug/nest-app`. Cases, each a function:
  - `first_run_publishes_every_app_that_fits`: `one` beta `x.x.x.1`; `two` beta and stable; summary says `odd` and `empty` skipped.
  - `an_app_that_does_not_fit_is_skipped`: the run's exit is 0 with `odd` and `empty` skipped.
  - `an_unchanged_app_is_not_published_again`: second run, `NEST_BUILD=2`, no commit: both unchanged, catalog serial unchanged.
  - `a_change_publishes_a_new_beta`: commit a change under `apps/one/`, `NEST_BUILD=3`: `one` published `x.x.x.3`; `two` unchanged.
  - `a_failed_run_is_caught_up_by_the_next`: commit a change under `apps/one/`, run with `NEST_APP` a wrapper that fails `publish` (so its package may be in the folder but the catalog is not updated): exit 1; run again with the real `nest-app`: `one` published.
  - `the_key_is_never_written_or_printed`: the run's output and the temporary folders do not contain the key's text.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo build -p launcher --bin nest-app && dash crates/launcher/tests/boot/publish.sh`
Expected: FAIL (no `publish-apps.sh`).

- [ ] **Step 3: Write `publish-apps.sh`**

- [ ] **Step 4: Run all boot tests**

Run: `for t in host app edits start publish; do dash crates/launcher/tests/boot/$t.sh; done`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/launcher/publish-apps.sh crates/launcher/tests/boot/publish.sh .github/workflows/ci.yml
git commit -m "launcher: publish every changed app as a beta, and stable ones"
```

### Task 7: the publish workflow, and the docs

**Files:**

- Create: `.github/workflows/publish.yml`
- Modify: `AGENTS.md` (Security: the Spotify icon may also be in its published packages; Build commands: `publish-apps.sh`), `README.md` (Get apps row in the status table), `tools/launcher/CATALOG.md` (status paragraph: what this adds)

**Interfaces:**

- Consumes: `publish-apps.sh` (Task 6).
- Produces: the workflow `publish`:
  - `on: workflow_run: { workflows: [ci], types: [completed], branches: [main] }` and `workflow_dispatch` with an optional input `apps` (space-separated ids).
  - One job, `if: github.event_name == 'workflow_dispatch' || (github.event.workflow_run.conclusion == 'success' && github.event.workflow_run.event == 'push')`; `permissions: contents: write`; the `concurrency` from Global Constraints.
  - Steps: checkout with `fetch-depth: 0` at `github.event.workflow_run.head_sha` (or `main` when dispatched), then `git checkout -B main` so `pack` records the branch `main`; toolchain, rust-cache, zig 0.16.0 and cargo-zigbuild 0.23.4 as `ci.yml`'s `unit` job; `cargo build --locked -p launcher --bin nest-app`; `sh crates/launcher/publish-apps.sh ${{ inputs.apps }}` with `NEST_SIGNING_KEY: ${{ secrets.NEST_SIGNING_KEY }}`, `NEST_BUILD: ${{ github.run_number }}`, `NEST_APP: target/debug/nest-app`, `GH_TOKEN: ${{ github.token }}`.
  - The workflow file's name and `name: publish` never change (the run number restarts with a new workflow; AUTOPUBLISH.md, Constraints).

- [ ] **Step 1: Write `publish.yml`**

- [ ] **Step 2: Lint it**

Run: `pre-commit run --files .github/workflows/publish.yml` (and `actionlint` if pre-commit does not run it).
Expected: PASS.

- [ ] **Step 3: Update AGENTS.md, README.md and CATALOG.md as listed above**

- [ ] **Step 4: Run everything CI runs**

Run: `pre-commit run --all-files && cargo test --workspace --locked && cargo clippy --workspace --locked --all-targets -- -D warnings && for t in host app edits start publish; do dash crates/launcher/tests/boot/$t.sh; done`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add .github/workflows/publish.yml AGENTS.md README.md tools/launcher/CATALOG.md
git commit -m "ci: publish changed apps to get apps after ci passes on main"
```

- [ ] **Step 6: Hand over what only Erik can do** (in the pull request's body and to Erik): add the secret `NEST_SIGNING_KEY` (the key file's text) under the repository's Settings, Secrets and variables, Actions; after merging, watch the first `publish` run; put the format-2 launcher on the spare over SSH (`build-unit.sh`, `install-unit.sh`) and do AUTOPUBLISH.md's unit checks. Report host tests and unit checks separately.

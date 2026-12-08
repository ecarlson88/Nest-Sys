# Get apps: design

Agreed with Erik on 2026-12-03. The "later" part of
[PACKAGES.md](PACKAGES.md): the unit installs, updates and removes apps,
and updates the launcher itself, from a signed catalog on GitHub. What is
marked _call_ was Claude's proposal, which Erik took as written on 2026-12-06.
Built so far: the `app.json` fields, the catalog format
(`crates/launcher/src/package/published.rs`), `nest-app publish`,
`unpublish` and `catalog`; the unit fetching, keeping and installing
(`getapps.rs`, `nest-launcher catalog` and `get`); the Get apps page and
the update marks (`shelf.rs`), tried in the simulator
(`launcher-sim --catalog`, fed by `nest-app publish --folder`); and
publishing from `main` ([AUTOPUBLISH.md](AUTOPUBLISH.md)): stable and beta
channels with the Beta apps setting, and the `publish` workflow, which
publishes every changed app after `ci` passes. Not yet: the launcher
updating itself, and trying any of it on a unit.

## Why

Several apps are under way. Putting each version on each unit over SSH
does not scale; the person at the unit should see
that an update exists and take it with the ring and the click.

## Goals

- A **Get apps** entry in the launcher's list: every app in the catalog for
  this device, each with **Install**, **Update** or **Remove**.
- An app with a newer version in the catalog has a **mark on its icon**, in
  the home list and in Get apps.
- **The launcher is in Get apps too**, and updates itself from there; a
  launcher that fails to start is replaced by the one before it without
  anyone's help.
- One host command publishes an app or the launcher: built, signed,
  uploaded, catalog updated.
- No limit on the number of apps; free space is what limits.

## Non-goals

- Automatic updates: someone at the unit chooses each one.
- Changing the boot files (init script, monit rule, `nestlabs` hook) from
  the screen: those stay on `install-unit.sh`.
- Several publishers, an upload page on the unit, hosting other than
  GitHub.
- The Spotify app's web page (a separate question).

## Anti-goals

- A unit left with a blank screen by an update.
- Installing anything the catalog's signature does not cover, or a
  package whose hash differs from the catalog's.
- An old signed catalog served again to put back a version that was
  replaced (_call_: see "The catalog").
- A ring that stops answering while something downloads.

## Approaches considered

Where the catalog lives (Erik picked **A**):

- **A. One GitHub release, `apps`, holds everything:** `catalog.json`,
  `catalog.sig` and every `.nestapp`. Free, no server, one command to
  publish. No history of what was published beyond the files there now.
- B. `catalog.json` committed to the repository, packages as releases: a
  reviewable history, but two steps per publish.
- C. Erik's own server: movable, but a server to run; the build and
  signing are the same as A, only the upload differs.

Releases are not GitHub Pages: a repository has any number of them, and its
one Pages site stays free.

How the launcher is updated (Erik picked **A**):

- **A. From Get apps, with a rollback:** the launcher replaces its own
  program and restarts into it; the init script puts the previous one back
  if the new one does not come up.
- B. Get apps only says a newer launcher exists; it goes on over SSH.
- C. B now, A later.

## Design

### Publishing (computer)

`nest-app` gains:

```text
nest-app publish FILE.nestapp --sign KEYFILE     add or replace in the catalog
nest-app unpublish ID --sign KEYFILE             take it out of the catalog
nest-app catalog                                 print the catalog as published
```

`publish` downloads the current `catalog.json` and `catalog.sig`, checks the
signature with the key's public half, refuses a package not signed by that
key, adds or replaces the entry (refusing a version not newer than the
published one), raises `serial`, signs, and uploads the package, then the
catalog, then its signature, with `gh release upload --clobber` to the
release `apps` of `ecarlson88/Nest-Sys` (_call_: `gh` must be installed and
logged in; the tag is made on the first publish and never moves). Old
packages stay among the release's files until removed by hand, or for a
beta, by `nest-app prune`.

`pack` records where it was built: `"source": {"branch": ..., "commit":
...}` in `app.json`, from git, and refuses to pack from a working tree with
uncommitted changes unless given `--dirty` (_call_). The launcher is packed
the same way, from `build/nest-launcher-armv7`, with `"kind": "launcher"`.
`nest-app publish` without `--channel` publishes to the beta channel, a
launcher included: units with Beta apps off see a launcher, or any app
published by hand, only when it is published with `--channel stable`.

### The catalog

At `https://github.com/ecarlson88/Nest-Sys/releases/download/apps/catalog.json`,
built into the launcher; a file `/media/data/apps/.catalog-url` holding
another URL replaces it, for testing (_call_). GitHub answers with a
redirect to another host: the client follows redirects, HTTPS only, a few
at most.

```json
{
  "format": 2,
  "serial": 42,
  "apps": [
    {
      "id": "qsys",
      "kind": "app",
      "channel": "stable",
      "name": "Q-SYS",
      "version": "1.3.0",
      "summary": "...",
      "url": "https://github.com/ecarlson88/Nest-Sys/releases/download/apps/qsys-1.3.0.nestapp",
      "sha256": "...",
      "size": 812345,
      "devices": ["diamond3"],
      "min_launcher": "0.2.0",
      "source": { "branch": "main", "commit": "..." }
    }
  ]
}
```

- One entry per app and `channel`: `"stable"` (a version of at most 3
  numbers) or `"beta"` (up to 4, the last the build). An entry without a
  `channel` is refused, as is a second one of the same id and channel. A
  format 1 launcher refuses a format 2 catalog whole.
- `catalog.sig`: Ed25519 over `catalog.json`'s bytes, base64, checked with
  `verify_strict` against the launcher's trusted keys, as manifests are.
- `serial` rises with every publish. The unit keeps the highest it has
  accepted and refuses a catalog below it, so an old signed catalog cannot
  be served again to bring back an old version (_call_).
- Refused whole: an unknown `format`, more than 256 KB (_call_), a bad
  signature. Entries refused one by one: a bad id or version, another
  device, a `url` not HTTPS.
- Names and summaries have control characters replaced and are cut to
  what fits, before they are shown.
- `min_launcher`: an app needing a newer launcher than this one is shown
  with "needs launcher X" and no Install; updating the launcher first makes
  it installable.
- `id` `launcher` is reserved for `kind: "launcher"`; a package of any
  other kind with that id is refused, as is a launcher package with
  another id.

### On the unit: checking

- A background thread fetches the catalog a minute after the launcher
  starts, every 6 hours after, and when Get apps is opened if the last
  fetch is more than 5 minutes old (_call_). Without Wi-Fi, or on any
  error, it tries again at the next of those times; nothing is shown
  outside Get apps.
- **The clock:** certificates cannot be checked with the clock in 2000.
  nestlocal sets it at boot. A clock earlier than the launcher's build time
  means "not set yet": the fetch waits for the next time, and Get apps
  says "Waiting for the clock" (_call_).
- The last accepted catalog is kept, with its signature, in
  `/media/scratch/.nest-apps/.catalog/`, and read at start, so the update
  marks are there after a reboot before the first fetch.
- HTTPS: an HTTP client with rustls and the webpki roots built in, as
  nestlocal does on the unit (`ureq` is the builder's to confirm), with
  a deadline on each request. Its size in the `thermostat` profile is
  measured and reported.

### On the unit: the screen

- **Get apps** is an entry after the apps, before Settings and Info (_call_).
- The home list's app icons have a small dot in the accent colour at the
  top right when the catalog has a newer version for this device that this
  launcher can run (_call_: a dot rather than a check mark, which reads as
  "done").
- Get apps lists the launcher, then the installed apps (marked like the
  list), then those not installed. Each row: icon (a plain one for those not
  installed), name, the installed version and the new one.
- A click opens the entry: name, summary, versions, and one action:
  Install, Update, or Remove; Remove asks for a second click (_call_). The
  launcher has no Remove. Apps installed by hand or not in the catalog are
  listed with Remove only.
- While a download or an install runs, the page shows its progress; the ring
  still moves and a hold still leaves, while the work finishes in the
  background (_call_: no cancel; each request has its deadline).
- Errors are a notice with one line: no Wi-Fi, server unreachable, clock
  not set, signature or hash wrong, not enough space, needs a newer
  launcher, launcher too old for updates (below).
- The screen stays on while work runs.

### On the unit: installing

- Download to `/media/scratch/.nest-apps/.download/`, refusing more than the
  entry's `size` and stopping at a deadline, check the SHA-256 against the
  catalog, then `store::install` with `require_signature = true`. Its lock
  keeps a screen install and an SSH one apart; its swap and recovery are
  unchanged. Update keeps the app's settings; Remove from the screen takes
  them, as `nest-app remove` without `--keep-data` does (_call_).
- No app runs while the launcher's list shows, so updates from the screen
  never meet a running app.
- After a change, the list reads the apps again as today
  (`apps/.changed`).

### Updating the launcher

1. The package is checked as any other, then its program is run once with
   `--version` from the staging folder: it must start and print the version
   the catalog says.
2. The running program is renamed to `nest-launcher.prev`, the new one into
   `nest-launcher` (synced between), and a trial file
   `/media/scratch/.nest-apps/.trial` written with the old and new versions.
3. The launcher shows "Updating…" and `exec`s the new program (same pid, so
   the pid file and monit stay right).
4. The new launcher removes `.trial` once its list has been on the screen
   for 30 s (_call_).
5. The init script's `start`, finding `.trial`, counts the start in it; at the
   third start with `.trial` still there it puts `nest-launcher.prev` back,
   removes `.trial`, logs it, and writes `.rolled-back` with the version
   that failed. monit's limit (5 restarts in 20 cycles) is not reached first.
   A reboot during the trial counts as a start. A new launcher that hangs
   without exiting is not caught until the next reboot or restart.
6. The launcher, finding `.rolled-back`, shows "Launcher X did not start;
   back on Y" once, and does not mark that version as an update again
   (it stays installable by choice) (_call_).

The init script and `install-unit.sh` change for step 5, so every unit needs
`install-unit.sh` once more before it can update from the screen. The init
script carries a version line (`# nest-launcher-init 2`); the launcher reads
it and, below 2, shows the launcher's update as "install over SSH once"
(_call_). `.prev` and the staging programs are under `$bin`: the init
script's `running` must not take them for apps or the launcher wrongly.

### Changes by place

- `crates/launcher/src/package/`: `source`, `kind`, `min_launcher` in
  `app.json`; reserved id; a launcher install path in `store.rs`.
- A new module for the remote catalog (the name `catalog` is taken by the
  installed apps' list), the fetch thread, and the download.
- `home.rs` / `render.rs`: Get apps, its pages, the marks.
- `nest-launcher.rs`: `--version` (the crate's version, raised for every
  published launcher), the exec after an update, `.trial` and
  `.rolled-back`.
- `rootfs/nest-launcher.init`, `install-unit.sh`: the trial and rollback.
- `nest-app.rs`: `publish`, `unpublish`, `catalog`; `pack` records the
  source.
- The simulator: Get apps against a local catalog (`.catalog-url`
  pointing at a local server or folder).
- Docs: APPS.md (publishing), PACKAGES.md (the catalog is built), README.

## Constraints

- Static ARMv7 musl, `thermostat` profile; the HTTPS client is the biggest
  addition and is measured.
- `/media/data` is noexec, 20 MB; `/media/scratch` exec, about 150 MB free.
- A launcher program change that also needs boot file changes goes out
  over SSH, not through the catalog.
- Nothing of this has run on a unit yet, the SSH package path included: try
  that on the spare first.

## Checks

Host: catalog parsing and refusals, `serial`, signature, `min_launcher`,
the reserved id, download limits and hash, against a local HTTPS server
with a test root; home and render tests for Get apps and the marks; the init
script's trial and rollback with stand-in programs (one that exits at once,
one that never removes `.trial`); `publish` against a fake upload.

Unit, on the spare: fetch through GitHub's redirect; install, update and
remove an app; the mark after a reboot; a launcher update; a launcher that
exits at once (rolled back, notice shown); a pulled plug during each
install; no Wi-Fi; the clock not yet set.

## Left to the builder

The HTTP crate, layout and wording of the pages, the module's name,
progress drawing, and how the fetch thread talks to the screen loop.

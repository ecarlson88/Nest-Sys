# App packages: design

Agreed with Erik on 2026-12-02. How apps get onto a unit that runs the
launcher: one file per app now, installed from a computer; later, the unit
fetching apps from a catalog itself. Built on 2026-12-02: the package
format, `nest-launcher install`, `remove` and `list`, and `nest-app` on the
computer (see APPS.md). Not yet tried on a unit. The catalog came later
([CATALOG.md](CATALOG.md)).

## Why

Today an app is three loose files copied by `install-app.sh`: about ten SSH
logins (about 10 s each), a launcher restart to list a new app (which ends
the app in use), removal by a hand-typed `rm -r`, and no version. The aim
is a clean way to load apps, built so that a "Get apps" entry on the unit
can come later on the same format.

## Goals

- **Now:** one file per app (`.nestapp`); one host command each to pack,
  install, remove and list; one SSH session per command; a new or removed
  app shows in the list without restarting the launcher.
- **Later, designed for now:** the unit installs apps from a signed
  catalog at a URL (a "Get apps" entry in the launcher), with nothing in
  the package format changing.
- Erik builds and publishes every app for now; others contribute by pull
  request to the catalog, which Erik reviews, builds and signs.

## Non-goals (for now)

- The "Get apps" screen, the catalog's hosting and the unit's HTTPS.
- A web page on the unit for uploading packages (could come later on the
  same format).
- Several trusted publishers, or adding a key on the unit.
- Anything of upstream unfr0zen's setup flow: apps are not overlays in
  its bundle.

## Anti-goals

- An install that a power cut, a bad copy or a full volume can leave
  half-done: the old app or the new one, never a mix.
- An unsigned package installed from the network.
- Touching another app's files, the launcher's, or the stock system.

## Approaches considered

How a unit decides to trust a package:

- **A. One trusted key, contributions through Erik (chosen).** Packages
  are signed with Erik's Ed25519 key, as unfr0zen's setup bundles were; the
  launcher holds a list of trusted keys with only that one. Others
  contribute by pull request. A second publisher later is one more key.
  Chosen: one publisher today, every app runs as root, so review first is
  wanted anyway.
- **B. Each publisher signs their own.** Open from the start, but needs a
  way to add a publisher on the unit and to say what that trusts; too much
  for one publisher.
- **C. Hashes, no signatures.** Simplest, but the unit's TLS is as old as
  its firmware: whoever can alter a download runs code as root.

How apps arrive (from the first conversation): **1** a package file and a
host tool (now), **3** the unit pulling from a catalog (later), **2** an
upload page on the unit (maybe later). Riding unfr0zen's setup flow, as
Doom does, was dropped: a whole setup run per change, and tied to
upstream.

## Design

### The package

`<id>-<version>.nestapp`: a gzipped tar of

```text
app.json        the app, as the launcher reads it, plus id and version
icon.png        optional, as now
bin/...         the program, and anything else it ships (read-only files)
manifest.json   every other member: its SHA-256 and mode
manifest.sig    optional: Ed25519 signature of manifest.json's bytes, base64
```

`app.json` gains:

```json
{ "id": "hello", "name": "Hello", "version": "1.2.0", "exec": "bin/hello", "args": [], "devices": ["diamond3"] }
```

- `id`: as the folder name today (`a-z`, `0-9`, `-`; not starting with
  `.` or `-`).
- `version`: dotted numbers, compared number by number.
- `exec`: relative to the installed package (`bin/hello`). An absolute
  `exec` is still read, for apps installed by hand or by `install-app.sh`.
- `devices`: optional; installing on another device is refused.

`manifest.json` holds `id`, `version` and `files` (path → SHA-256, mode).
Members not in the manifest, paths with `..` or absolute, links and
devices are refused. Same signing scheme as `unfr0zen-core::bundle`
(Ed25519 over the manifest's bytes), written again in the launcher rather
than depending on `unfr0zen-core`.

### On the unit

`nest-launcher` gains subcommands, so the unit-side logic is one tested
Rust program that the later catalog install reuses:

```text
nest-launcher install FILE|-     [--require-signature]
nest-launcher remove ID          [--keep-data]
nest-launcher list               (id, name, version, signed|unsigned|-, problem)
```

- Program files go to `/media/scratch/.nest-apps/<id>/`, `app.json` and
  `icon.png` to `/media/data/apps/<id>/` as now; whatever else the app
  keeps in its folder stays across an update.
- Install unpacks to a staging folder on the same volume, checks every
  hash (and the signature when one is there or required), syncs, then
  swaps folders by rename. A launcher start finishes or undoes a swap a
  power cut interrupted, and removes leftover staging.
- A running app is not stopped: it goes on with its old files, and the new
  version is used the next time it starts.
- Each change touches `/media/data/apps/.changed`; the launcher looks at
  its time about once a second while its list is showing and reads the
  apps again when it moved, keeping the focus on the same app if it is
  still there.
- Over SSH a package may be unsigned (whoever has SSH is root already);
  `list` says which apps are unsigned. `--require-signature` is what the
  catalog install will use.
- The trusted keys are built into the launcher (`TRUSTED` in
  `crates/launcher/src/package/keys.rs`): Erik's, since 2026-12-02.
- `list` shows `signed` (by a trusted key), `unsigned`, or `-` for an app
  put on by hand, and replaces control characters in names and problems.

### On the computer

A host tool, `nest-app` (Rust, so it runs on Windows as on Linux and macOS;
it calls the system's `ssh`):

```text
nest-app pack FOLDER --program PATH [--sign KEYFILE] [-o OUT]
nest-app keygen KEYFILE              (private key; public key beside it)
nest-app install UNIT FILE           one ssh: nest-launcher install - < FILE
nest-app remove UNIT ID [--keep-data]
nest-app list UNIT
```

`SSH_OPTS` as the scripts take it today. The private key is never in the
repository. `install-app.sh` stays until the apps' branches use `nest-app`,
then goes.

### The catalog (later; shape only)

A `catalog.json` at a URL (a release asset or a page of this repository),
signed like a manifest (`catalog.sig`):

```json
{
  "format": 1,
  "apps": [
    {
      "id": "hello",
      "name": "Hello",
      "version": "1.2.0",
      "summary": "...",
      "url": "https://.../hello-1.2.0.nestapp",
      "sha256": "...",
      "size": 123456,
      "devices": ["diamond3"]
    }
  ]
}
```

The unit lists what is newer or not installed, downloads to scratch,
and runs the same install with `--require-signature`. Before installing
from the network: bound the compressed input (the catalog's `size`, and a
deadline for reading it), sanitise the catalog's names and summaries before
showing them, and check the catalog's signature with `verify_strict`, as
packages' are. Open for then: where
it is hosted, HTTPS on the unit (its certificates are old; likely the
launcher's own roots), and how choosing looks on the ring.

## Constraints

- Static ARMv7 musl, as the launcher is now; the added code (tar, gzip,
  SHA-256, Ed25519) should keep it small (`thermostat` profile).
- `/media/data` is noexec and 20 MB for all apps; `/media/scratch` is exec,
  about 150 MB free. A package that would not fit is refused before
  anything is replaced.
- The init script tells apps from the launcher by their program being
  under `/media/scratch/.nest-apps`, which subfolders keep true.
- Shared code: all of this is on `main`.

## Calls made in writing this (Erik to check)

- Programs move to a folder per app (`.nest-apps/<id>/`) and `exec`
  becomes relative to it; absolute `exec` still works.
- `remove` takes the app's settings too unless `--keep-data`.
- Installing an older version over SSH is allowed (going back); the
  catalog will offer only newer.
- `devices` is in the format now, though only the gen 3 runs the launcher.
- The host tool is Rust rather than a shell script, for Windows.

## Left to the builder

Crate layout (a module in `launcher` and a bin, or a crate of its own for
`nest-app`), the exact staging and swap names, tests (unit tests for
packing and checking, malformed and hostile packages included; the boot
tests in `crates/launcher/tests/boot` for the swap and the init script),
and updating `APPS.md` to the new way.

# Publishing from main: design

Agreed with Erik on 2026-12-08. Builds on [CATALOG.md](CATALOG.md), which
it changes in the places named below. What is marked _call_ was Claude's
proposal, which Erik took as written.

## Why

Publishing an app to Get apps is a manual step today: build for the unit,
`nest-app pack --sign`, `nest-app publish --sign`, from Erik's computer.
Erik wants no manual step: an app that lands on `main` is ready for Get
apps. But an app joins `main` once it builds, not once it is finished, so
"on main" and "ready for everyone" are not the same thing. Two channels
answer both.

## Goals

- **Every merge to `main` that changes an app publishes a beta of it**,
  built, packed, signed and uploaded by CI, with no step by Erik.
- **Stable is Erik's decision**, made in the repository:
  `"channel": "stable"` in the app's `package/app.json`. Merging that (with
  a version newer than the stable one published) publishes the stable
  version.
- **A Beta apps switch in the launcher's Settings**, off by default. Off:
  Get apps lists stable versions only. On: it also lists betas, and offers
  whichever version is newer.
- Beta means the app builds for the unit and packs. Erik's bar for beta is
  also "it opens and a hold brings you back to the launcher": CI checks
  what it can of that without a unit (see "The start-and-stop check").

## Non-goals

- Publishing the launcher from CI. The launcher updating itself is not
  built yet (CATALOG.md); it stays out of the catalog until it is.
- Testing on a unit from CI. CI has no thermostat.
- Several publishers, or publishing from pull requests.
- Automatic installs: someone at the unit still chooses each one.

## Anti-goals

- A unit with Beta apps off ever offered a beta.
- A launcher that predates channels reading a catalog with betas in it and
  showing them as stable.
- The signing key reachable from a pull request's run.
- Two merges publishing at once and one catalog overwriting the other.
- A failed publish leaving the catalog pointing at a package that is not
  there.

## Approaches considered

Erik picked **A**.

- **A. Beta on every merge; stable by a field in `app.json`.** CI builds
  each changed app and publishes it as beta with its version plus a fourth
  number, the CI run number. `"channel": "stable"` publishes the version as
  written as stable too. One catalog with a channel on each entry. Old beta
  packages pile up, so CI prunes them.
- B. As A, but nothing is published unless `app.json`'s version rose. Fewer
  builds, but small fixes wait for a manual version bump, the manual step
  Erik wants gone.
- C. A git tag per release (`timer-v0.2.0`), CI building from tags. A clean
  release history and easy rollback, but promoting is a tag rather than a
  merge, outside the pull request flow, and more rework.

Promoting by moving the app's folder (`apps/beta/<id>`) was weighed against
the field: moving changes the workspace members, paths and history for
what a one-line change in `app.json` says as well.

## Design

### `app.json`

- `channel`: `"beta"` (the default when missing) or `"stable"`.
- `version` keeps 1 to 3 numbers in the repository; the fourth is CI's,
  given with `pack --build N` (_call_), which refuses a version that
  already has 4. `pack` without `--build` takes the version as written;
  `publish --channel stable` refuses one of 4 numbers.
- An app is published only when its `package/app.json` has an `id` and a
  `version`, and its `exec` is `bin/<program>` (_call_). The program is the
  binary of that name in the crate at `apps/<id>/`, built for the unit with
  the `thermostat` profile. An app that does not fit (today: Q-SYS, whose
  `exec` is outside its package, issue #33, and Macropad, which has no
  package) is skipped and listed in the run's summary; nothing fails.
- An app whose crate is not at `apps/<id>/` or that needs more than one
  program adds `"build": {"package": ..., "programs": [...]}` (_call_; only
  when the first app needs it).

### The catalog

- **`format` becomes 2.** An entry gains `"channel": "beta" | "stable"`. A
  launcher that knows only format 1 refuses the whole catalog (it already
  refuses an unknown format), so it shows nothing rather than betas as
  stable. Units get a format-2 launcher over SSH, as now.
- An app has at most one entry per channel; `put` refuses a version not
  newer than that channel's.
- A beta is `<version>.<run>`, the version written out to three numbers
  first: `0.2.0` merged in run 417 is `0.2.0.417`, and so is `0.2`.
  The run number only rises, so every beta is newer than the one before
  for the same version. Stable `0.2.0` is below beta `0.2.0.417`, which is
  right: the beta is that code or later.
- Package file names carry the version, so stable and beta never clash:
  `timer-0.2.0.nestapp`, `timer-0.2.0.417.nestapp`.
- Raising `serial`, the signature, `min_launcher`, `devices` and the
  refusals are unchanged.

### On the unit

- **Settings** gains a row, **Beta apps: Off / On**, saved with the other
  settings in the launcher's state file. Off by default.
- **Get apps**, for each app: with Beta apps off, the stable entry, if
  any; with it on, the newer of the stable and beta entries. An offered beta
  is labelled "beta" beside its version (_call_).
- **Update marks** on the home list follow the same choice.
- Turning Beta apps off leaves installed betas as they are. Such an app is
  offered its stable version only once that is newer than what is
  installed; it is never marked for a downgrade (_call_). Remove is always
  there.
- An app with only a beta and Beta apps off does not appear in Get apps
  unless it is installed, as today's "installed, not in the catalog": with
  Remove only.

### CI: the `publish` workflow

A new workflow, `.github/workflows/publish.yml` (_call_: separate from
`ci.yml`, so a pull request's run never sees the key or write access).

- **When:** on push to `main`, after the `ci` workflow passes on that commit
  (`workflow_run`), so nothing unbuildable is published. Also by hand
  (`workflow_dispatch`) with an app id, to republish one.
- **Which apps:** those with a change under `apps/<id>/` since the last
  commit published (_call_: the commit is recorded in each entry's
  `source`; comparing to that, not to the previous push, means a run that
  failed is caught up by the next). A change to `crates/nest-ui`,
  `crates/launcher/src/package` or `Cargo.lock` rebuilds every app
  (_call_).
- **Two jobs, on two machines,** so no code of an app runs where the key
  is (`crates/launcher/publish-apps.sh`, `--build-only` and
  `--publish-only`). The apps' builds and checks could read anything in
  their process tree's environment, `unset` or not
  (`/proc/<pid>/environ`), so the key is never in it.
  - `build` has no secret and `contents: read` (its token reads the
    published catalog). It picks the changed apps, builds each for the unit
    (the `unit` job's toolchain: zig and cargo-zigbuild), runs the
    start-and-stop check, and uploads the unit programs, their ids and the
    commit as an artifact. With nothing built, `publish` does not run.
  - `publish` checks out the same commit, builds `nest-app` (this
    repository's own code, no cache) before any step has the key, and
    downloads the artifact. Its last step alone has the key and the write
    token, and runs `nest-app` alone: `meta`, `catalog`, `pack` with
    `--sign -` and `--build ${{ github.run_number }}`, `publish` as beta;
    if `app.json` says stable and its version is newer than the stable
    entry, `pack` again without the fourth number and `publish` as stable;
    then `prune`. No build, no check, no program of an app runs there.
  - A re-run keeps the run number: an app whose beta of this run is
    already published goes straight to its stable.
  - An app whose build or check fails fails `build`, and the run with it;
    the others are still published.
- **The key:** `NEST_SIGNING_KEY`, the key file's text, a secret of the
  GitHub environment `publish`, whose deployment branches are `main` only;
  only the `publish` job is in that environment. `publish-apps.sh` hands it
  to `nest-app` on stdin (`--sign -`); it is never written to a file. The
  `publish` job alone has `contents: write`; `build` and the `ci` workflow
  keep `contents: read`.
- **One at a time:**
  `concurrency: { group: publish, cancel-in-progress: false }`, so runs
  queue instead of racing on `serial`.
- **Order:** packages uploaded first, catalog after, signature last, as
  `publish` does now. A run that fails partway leaves at worst an
  unreferenced package in the release.
- **Pruning:** after publishing, beta packages (four-number versions) in
  the release that no entry names and that are older than the 3 most recent
  of their app are deleted (_call_). Stable packages are never deleted
  automatically, named or not: a unit's kept catalog may still name the
  previous stable.
- **The summary:** each run's summary lists each app as published (with
  version and channel), unchanged, or skipped with the reason.

### `nest-app`

- `publish` gains `--channel beta|stable` and a way to read the key from an
  environment variable or stdin, so CI never writes it where a later step
  could read it (_call_: `--sign -` reads the key from stdin).
- `pack --build N` adds the fourth number.
- `unpublish ID --channel ...` takes out one channel's entry (both when no
  channel is given).
- `catalog` shows the channel.
- Publishing by hand keeps working, for a fix while CI is down.

### The start-and-stop check

CI cannot run an app on a unit. It can run the app's host build against
the browser simulator (how each app starts in it is the builder's to
find; `nest-ui` has no single switch for it today), check that it is still running
after 3 seconds, send SIGTERM, and check that it exits within 3 seconds, as
APPS.md requires. That catches an app that crashes at start or ignores
SIGTERM; it does not catch what only the unit shows (_call_; to be
confirmed that every app starts in the simulator without its network or
settings; an app that cannot opts out with `"ci": {"start_check": false}`
and says why in its README).

## Changes by place

- `crates/launcher/src/package/`: `channel` in `app.json` and the catalog
  entry; format 2; `put` per channel; `--build` in pack.
- `crates/launcher/src/state.rs`: the Beta apps setting.
- `crates/launcher/src/home.rs`, `render.rs`, `shelf.rs`, `getapps.rs`: the
  Settings row; which entry Get apps and the marks use; the "beta" label.
- `crates/launcher/src/bin/nest-app.rs`: `--channel`, `--build`, the key
  from stdin.
- `.github/workflows/publish.yml`: new.
- Each app's `package/app.json`: checked to fit the rules above; none is
  marked stable by this change (Erik promotes each).
- Docs: CATALOG.md (format 2, channels), APPS.md (publishing is CI's now;
  how to promote), README's status table, AGENTS.md (the Spotify icon in
  published packages).

## Constraints

- AGENTS.md: a change to `crates/launcher` comes with the changes it needs
  in every app, in the same pull request.
- Units need the format-2 launcher over SSH before they see anything in Get
  apps.
- GitHub Actions run numbers are per workflow: renaming or replacing
  `publish.yml` restarts them at 1, which would make new betas look older.
  The workflow keeps its name; if it must change, the fourth number gets an
  offset (_call_).
- Nothing of Get apps has been tried on a unit yet (CATALOG.md). The first
  published betas are the first chance to.

## Checks

Host: format 2 parsing and a format-1 launcher refusing it; `put` per
channel; which entry is offered with Beta apps on and off; no downgrade
mark; `pack --build`; `publish --channel` against a folder; the workflow's
app selection on a sample of changed paths.

Unit, on the spare: Beta apps off shows stable only; on shows betas with the
label; install a beta, turn Beta apps off, promote it, update to stable.

## Decided

- Spotify is published with its icon (Erik, 2026-12-08). AGENTS.md's
  exception for it is extended to its published packages.

## Left to the builder

The workflow's exact layout and caching, how changed apps are listed, the
Settings row's wording and place, the label's look, and how the start-and-
stop check reads the app's exit.

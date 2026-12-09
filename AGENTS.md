# Repository Guidelines

## Project Structure & Module Organization

Nest-Sys is an app launcher and control surface apps for the Nest Learning Thermostat (3rd generation, `diamond3`), in a Rust 2021 workspace. A unit is rooted with unfr0zen's own release first; this repository holds none of unfr0zen's code, and the tag `unfr0zen-base` marks the upstream commit it split from.

- `crates/launcher`: the program that runs at boot in place of nlclient: the list of apps, Settings and Info, running one app at a time. `src/package/` is the `.nestapp` format (read, pack, sign, install); `src/bin/` holds `nest-launcher` (the unit), `nest-app` (packs, signs and installs apps from a computer over SSH) and `launcher-sim` (the browser simulator). `rootfs/` and the `*-unit.sh` scripts put it on a unit and take it off; `tests/boot/` tests them.
- `crates/nest-ui`: what apps share: the screen, ring, click, backlight, piezo, fonts and look, and the browser simulator (`src/sim.rs`). `examples/hello.rs` is a whole app in one file.
- `tools/launcher/`: the launcher's design and findings: `APPS.md` (the guide to writing an app, read it before writing one), `BOOT.md`, `HARDWARE.md`, `PACKAGES.md`, and the plans they came from.
- `apps/<id>/`: one folder per app, named after its id: its crate (`Cargo.toml`, `src/`, `tests/`; an app of several crates keeps each in a subfolder), `package/` (`app.json` and `icon.png`, for `nest-app pack`) and its notes (`README.md`, and `DESIGN.md` and `PLAN.md` when there are some). An app not started yet is an issue titled `app: ...` until its first code lands.
- `docs/`: the website, plain HTML served by GitHub Pages from `docs/` on `main` at `https://ecarlson88.github.io/Nest-Sys/`.

Generated outputs belong in ignored `build/`, `target/`, `dist/`, or `.work/` directories.

## Branches

Everything, apps included, is on `main`. Work happens on short-lived branches, `feature/<short-name>` or `bugfix/<short-name>`, one pull request each, rebased on `main` and squash-merged.

- An app joins `main` once it builds and CI passes, not once it is finished; its README and the README's status table say how far along it is.
- A change to shared code (`crates/launcher`, `crates/nest-ui`) comes with the changes it needs in every app, in the same pull request.
- An app's pull request touches only its own folder, `Cargo.toml` and `Cargo.lock` for its crate, and the root `README.md`: its row in the status table and, for an app that controls another company's product, that company and its trademark in "Disclaimers".

## Build, Test, and Development Commands

Run commands from the repository root:

```sh
cargo test --workspace --locked
cargo run -p launcher --bin launcher-sim     # then http://127.0.0.1:8480
cargo run -p nest-ui --example hello
sh crates/launcher/build-unit.sh             # build/nest-launcher-armv7
cargo run -p launcher --bin nest-app -- --help
sh crates/launcher/publish-apps.sh [ID...]   # publish by hand; CI runs --build-only, then --publish-only
```

Programs for the unit are static `armv7-unknown-linux-musleabihf` binaries, built with the `thermostat` profile; `build-unit.sh` uses cargo-zigbuild when there is one, and otherwise Rust's own lld with a C compiler for the target (the launcher's TLS compiles C).

## Coding Style & Naming Conventions

Every language has a formatter and a linter, run by pre-commit (`.pre-commit-config.yaml`, each tool's configuration at the root) and by CI on every push; before committing run `pre-commit run --all-files`, or `pre-commit install` to run them on each commit. Match surrounding style and use four-space indentation in Rust. Use `snake_case` for functions/modules, `PascalCase` for types, and `SCREAMING_SNAKE_CASE` for constants. Keep changes focused; avoid unrelated formatting or refactoring. Comments explain current behavior and lasting constraints, not debugging history.

## Testing Guidelines

Changes are verified on a unit: try them on the gen 3 and fix what shows up there. New tests are optional; add one where it is cheaper than checking by hand, such as parsing, a protocol, or the launcher's install and boot scripts. The existing tests stay and run in CI, so they must keep passing: update or delete a test a change makes wrong. Rust tests use `#[test]`, with integration tests under each crate's `tests/`, named after observable behavior. CI runs:

```sh
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
dash crates/launcher/tests/boot/host.sh      # and app.sh, edits.sh
```

`crates/launcher/tests/boot/init.sh` runs on a unit. Report hardware verification separately from host tests, and go through `APPS.md`'s "Before calling an app done" for an app. No numeric coverage threshold is specified.

## Commits and PR titles

```text
subsys: lowercase imperative summary
```

Everything after the colon is **lowercase**. The subject fits in 72 columns, no trailing period. The subsystem prefix matches the area the change touches — check `git log --format=%s -20 -- <path>` for precedent. Common prefixes:

| Prefix      | Area                                                           |
| ----------- | -------------------------------------------------------------- |
| `launcher:` | the launcher, `nest-app`, app packages, the boot scripts       |
| `nest-ui:`  | the shared screen, input and look                              |
| `<id>:`     | an app, by its id (`pomodoro:`, `qsys:`); its own crates too   |
| `ci:`       | GitHub Actions and the pre-commit configuration                |
| `docs:`     | documentation and the website only                             |
| `repo:`     | the workspace as a whole (members, lock file, repo-wide files) |

Never `WIP`, `fix`, or bare verbs without a subsystem prefix.

Body is optional — omit it for self-explanatory changes. When present, wrap at 72 columns, at most three lines: why the change is needed and any non-obvious choice.

- One logical change per commit, and every commit builds and passes its tests on its own. Fold review fixes into the commit that owns the lines instead of adding fixup commits; without an interactive terminal: `git commit --fixup=<sha>`, then `GIT_SEQUENCE_EDITOR=true GIT_EDITOR=true git rebase -i --autosquash origin/main`.
- Update a branch with `git rebase origin/main`, never by merging `main` into it.
- Stage explicit paths (`git add <file>`) rather than `git add -A` or `commit -a`, which pick up stray files. Before pushing, review `git show --stat origin/main..HEAD`.

## Pull requests

- A PR is one self-contained change. PRs are squash-merged: the PR title becomes the commit subject on `main` (with `(#N)` appended after a space), so it must follow the `subsys: lowercase summary` format above.
- PR body is short — one or two sentences describing the change. No padding.
- CI (`.github/workflows/ci.yml`) runs on every pull request and every push to `main`: pre-commit, clippy, the tests, the boot scripts' tests and the launcher's build for the unit. The job `ci` passes only when all of them do, and is the check to require.
- Never describe an undisclosed vulnerability in a public issue, PR or commit.
- This repository is listed on GitHub as a fork of `unfr0zen/unfr0zen`: open pull requests against `ecarlson88/Nest-Sys`, never upstream.

## Security & Device Configuration

Do not commit firmware dumps, credentials, pairing keys, signing keys, addresses or private device logs. Do not commit other companies' logos; they go on the unit only, except Spotify's and Q-SYS's icons in `apps/spotify/package/` and `apps/qsys/package/` and their published packages (a personal, non-commercial project). Preserve saved network credentials during device testing. `APPS.md`, "Working on one unit with others", covers sharing a unit: never restart the launcher or reboot while someone's app is open, and never start nlclient or edit Nest's own scripts.

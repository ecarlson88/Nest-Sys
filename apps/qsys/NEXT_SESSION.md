# Taking over: the Nest as a Q-SYS control surface

Notes for the next session. Read this first, then what you need of:

- [`../../tools/launcher/APPS.md`](../../tools/launcher/APPS.md): building an app for the
  launcher and putting it on a unit; rules for sharing the unit.
- [`README.md`](README.md): how the Q-SYS app behaves and is installed (**the
  reference for how the screen behaves today**).
- [`../../tools/launcher/BOOT.md`](../../tools/launcher/BOOT.md),
  [`DISCOVERY.md`](DISCOVERY.md): the boot and Core discovery designs, each
  with what was built.
- [`../../tools/launcher/HARDWARE.md`](../../tools/launcher/HARDWARE.md): facts found on the
  hardware; [`HANDOFF.md`](HANDOFF.md): Q-SYS's own, older ones, and history.
- [`../../tools/launcher/PLAN.md`](../../tools/launcher/PLAN.md): the plan and its phases.

Where older parts of `HANDOFF.md` or of this file disagree with `README.md`
or the code, those are current.

## Status, 2026-12-01

The spare gen 3 boots into the launcher on USB power, with nlclient never
running, and starts the app last used. The Q-SYS app finds Designer's
emulation by itself and connects. The launcher and
what apps share are on `feature/launcher`, this app on `feature/qsys` on top of
it (Erik, 2026-12-01; it replaces "all work goes on `feature/qsys`" below).
APPS.md, "Branches", has the rules.

**Done and confirmed by Erik on the spare:** launcher list with icons, boot
and shutdown, crash and uninstall paths, leaving from "Connecting…", no clock
flash as the screen goes off, Core discovery and the 1.5 s pause.

**Phase 0's questions, answered (PC's USB port, one unit):** it does not
suspend or reboot without nlclient (a night, 18.8 h, nothing logging; nothing
found that holds it awake); nlsleepd need not be stopped; Wi-Fi comes back by
itself after a reboot without nlclient.

**Open:**

1. An hour on a **wall charger** (no USB host). Suspends are counted in
   `/sys/kernel/debug/suspend_stats`; `/proc/uptime` counts suspended time.
   If it sleeps there, the launcher needs its keep-awake (PLAN.md).
2. A **real Core**: how it announces itself, and every login. Erik has none;
   what a Core answers to a wrong PIN is not documented. The code to change
   once that is seen is `failed` in `apps/qsys/surface/src/runner.rs`.
3. A real **unfr0zen re-setup** on a unit with the launcher. Its functions
   accept the edited files (temporary tests); NAND backup first, Erik runs it.
4. **Joining Wi-Fi from a file** (a connman provisioning file): format seen,
   not tried. Erik types any password.
5. Not tried: a power cut while installing or saving; discovery on a network
   with no gateway; two Cores at once on the unit.
6. Not built: an on-screen Wi-Fi page; the launcher's keep-awake; rereading
   the apps without a restart of the launcher; an accent colour and sensors
   as Q-SYS triggers (below).

**Working on Windows (Erik's PC):** builds with Rust alone
(`crates/launcher/build-unit.sh`, or the variables in APPS.md). Two launcher
tests fail there and only there (`/bin/sh` is no absolute path on Windows):
`an_app_whose_program_is_missing...` and
`reads_apps_sorted...`. Tests that pass on the PC have failed on the unit:
run them there too. `pre-commit` needs `core.autocrlf` off for the checkout
it runs in.

**Rules that came out of the work:**

- nlclient's monit rule can **factory reset** a unit. Read BOOT.md before
  touching nlclient, `nestlabs` or monit.
- On the unit, never `rm -r` with a variable in the path. Toybox's `mkdir`
  succeeds on a folder that exists: it is no lock.
- Never inject presses while an app is connected to something real.
- Ask before restarting the launcher while an app is open.
- Logos of other companies, Nest's scripts, addresses and device logs stay
  out of the repository. Push only when Erik says so; no force, no pull
  request.

Everything below is older, kept for the decisions and leads in it.

## Status, 2026-11-30: read `tools/launcher/PLAN.md` first

- **New direction:** the unit becomes a launcher for control surface apps
  (Q-SYS first), with nlclient not started, on USB power only, no sensors.
  This replaces the stock-vs-nuclear question and the "Apps in unfr0zen"
  plan below for now. Next step: phase 0 of the plan, the hardware check,
  from a session on Erik's PC.
- The fork's `main` was fast-forwarded to upstream (`880a65e`), and
  `feature/qsys` rebased onto it (Erik's go-ahead); the Crestron, Extron
  and OpenAVC branches now sit on top of `feature/qsys`. Upstream's own
  #65 replaced our gen 3 key-only SSH commit, which was dropped.
- Upstream renamed `unfr0zen-core/src/patch.rs` to `setup.rs` (and the
  bundle's `*-patch.sh` hooks to `*-setup.sh`); references below to
  `patch.rs` mean `setup.rs` now.
- Upstream findings worth knowing (`origin/main`):
  `crates/nestlocal/src/motion.rs` decodes the base's frame (`d5 aa 96`,
  type u16 LE, length u16 LE, payload, CRC-16/XMODEM; motion is type 5)
  and injects motion into nlclient's UART; `device/diamond3.rs` names
  `ttymxc5` the sensor MCU's UART and `ttymxc4` the BLE chip's;
  `power.rs` reads backplate detect and USB power; `brightness.rs` and
  `screen.rs` set nlclient's brightness and timeout through files.

## Where things stood, 2026-11-15

- **All work goes on branch `feature/qsys`** of `ecarlson88/Nest-Sys` (a
  fork of `unfr0zen/unfr0zen`), on top of the fork's `main`; Erik wants no
  other session branches (2026-11-15). The earlier session branches were
  folded into it. No `upstream` remote is set up yet.
  **Not merged, no pull request: Erik does not want either yet.** Do not open
  one or touch `main` unless asked.
- Hardware since 2026-11-14: the surface runs on Erik's gen 3 (also his
  house thermostat; see HANDOFF.md, "Erik's unit as patched"), against
  Designer's emulation; a sacrificial second unit is coming.
- Tests: `cargo test -p qsys -p surface` (86 tests) and
  `cargo clippy -p qsys -p surface --locked --all-targets -- -D warnings`,
  both clean. They also pass as 32-bit ARM under `qemu-arm` (below).

## What is in the branch (all new; upstream files untouched except

`Cargo.toml`/`Cargo.lock` gaining the two crates and `.gitignore` one line)

| Path                                                        | What                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `apps/qsys/qsys`                                            | QRC client (std + serde_json, blocking): framing, Logon, GetComponents/GetControls/Get/Set, change groups, NoOp; `Transport` trait; widget choice (`widget::pick_for`). Fixtures from Designer in `tests/data/designer/`.                                                                                                                                                                                                                                                   |
| `apps/qsys/surface/src/app.rs`                              | The screen's state machine, pure and tested: screens per component, layouts (Volume, Selector, Controls), edit mode, Controls list, Settings, idle home screen, hiding (Invisible/Disabled/bypass), Mute folded into a Level.                                                                                                                                                                                                                                               |
| `apps/qsys/surface/src/render.rs`                           | Draws the round 480x480 face; drum-style wheels animated by `Renderer`.                                                                                                                                                                                                                                                                                                                                                                                                     |
| `crates/nest-ui`                                            | Shared with the launcher and other apps (moved out of `surface`, 2026-11-30): `canvas` (anti-aliased shapes, Inter text with fontdue, round mask, PNG, the gen 3 panel layout), `input` (ring counts to detents, click/hold), `device` (Linux: `/dev/fb0`, console, `/dev/input` grabbed, backlight, piezo), `look` (colours, drum, dots, edge arc, exit arc), `sim` (the browser simulator's server), `diag`. `surface` re-exports `canvas`, `input`, `device` and `diag`. |
| `apps/qsys/surface/src/runner.rs`                           | Shared loop for every front end: connect/retry/reconnect, inputs, polling, clock, settings file, drawing.                                                                                                                                                                                                                                                                                                                                                                   |
| `apps/qsys/surface/src/bin/sim.rs` + `sim.html`             | Simulator: serves the face to a browser (mouse, keyboard, phone touch).                                                                                                                                                                                                                                                                                                                                                                                                     |
| `apps/qsys/surface/src/bin/nest-surface.rs`                 | The unit's program: config from `/media/data/nest-surface/config.json`.                                                                                                                                                                                                                                                                                                                                                                                                     |
| `apps/qsys/surface/{build-unit.sh,install-unit.sh,rootfs/}` | Cross-build for ARMv7, copy over SSH (the program to `/nestlabs/sbin`, the rest to `/media/data/nest-surface`), launcher using nlclient's screen hand-over (as Doom's), init script, monit file.                                                                                                                                                                                                                                                                            |
| `apps/qsys/surface/examples/bench.rs`                       | Frame timings (desktop: ~0.2-0.5 ms a screen, ~1 ms to lay out for the panel).                                                                                                                                                                                                                                                                                                                                                                                              |
| `apps/qsys/`                                                | `qrc_discover.py` (+ `--raw`, `--get`, `--set`, `--watch`), `mock_qrc_server.py`, `test_bed.lua` (Text Controller with one of each control), `combo_box.lua`, `HANDOFF.md`, `README.md`.                                                                                                                                                                                                                                                                                    |

## Decisions Erik made (keep to them)

- One screen per component. Code Name prefix `NEST_`, any case. Script Access
  None and `bypass` on keep a component off the Nest.
- Custom Controls' widgets come from Q-SYS's own names (`led.N`, `meter.N`,
  `momentary.N`, `text.display.N`); a script component's own controls
  (`code`, `log.*`, `script.*`, ...) are hidden.
- Gain component = volume knob: ring sets level at once, shown 0-100% (1% a
  detent), click mutes, red when muted, a turn while muted only unmutes.
- A toggle named **Mute** beside a dial (the one named **Level** if several)
  folds into it: same look; click to adjust, then ring = level, click =
  mute, hold or 5 s = done.
- A component whose only control is a combo box: the ring scrolls the
  choices at once, a click selects (nothing sent before), 5 s reverts.
  Choices come from `Component.Get` (GetControls lacks them).
- Editing ends after 5 s without input. "Controls" (not "Components") names
  the list; it ends with Settings; hold does nothing inside it. Each screen
  ends with a Controls stop. Hold on a momentary keeps it pressed.
- Labels: the design's Legend (verified to reach the Nest) else a readable
  name ("toggle.1" -> "Toggle").
- Settings: helper text on/off, home screen delay (30 s/1 min/5 min/never),
  12/24-hour clock, Network page. Later, with hardware: screen timeout,
  brightness, Wi-Fi details.
- Momentary buttons are rough over polling and rarely used: low priority.
- Repository plan, after hardware (nothing done): likely an almost-stock
  unfr0zen fork plus a separate repo for the Q-SYS app, and a PR to upstream
  for a generic "run this app instead of the thermostat UI" option. If the
  stock stack proves clunky, a "nuclear" minimal system instead. Criteria in
  `HANDOFF.md`, "Hardware decision".

## How Erik likes to work

- Asks for clarifying questions when something is ambiguous; prefers "I
  don't know" to guesses. Offer options with a recommendation, then build.
- Tests in Designer on Windows (PowerShell; `py`), pastes output back.
- Wants commits pushed as work lands, in the repo's style (`AGENTS.md`):
  `subsys: lowercase summary`, `qsys:`/`surface:`/`docs:` prefixes used
  here, one logical change per commit, staged by explicit path.
- **No force pushes** from a session. (Erik rebased `feature/qsys` onto a
  newer `main` himself; that is his call.)

## Tooling notes

- Device build: `sh apps/qsys/surface/build-unit.sh` needs zig 0.16.0 and
  cargo-zigbuild 0.23.4 (`BUILDING.md`). In the cloud container: zig via
  `pip install ziglang==0.16.0` in a venv put on `PATH`;
  `cargo install --locked cargo-zigbuild@0.23.4`. Output:
  `build/nest-surface-armv7` (~930 KB, static).
- ARM tests: `cargo zigbuild --tests -p surface -p qsys --target
armv7-unknown-linux-musleabihf --message-format=json`, then run each test
  executable with `qemu-arm` (`apt-get install qemu-user`), from
  `apps/qsys/surface` so fixture paths resolve.
- Simulator: `cargo run --release -p surface --bin sim -- CORE_HOST`, open
  <http://127.0.0.1:8480> (`--listen 0.0.0.0:8480` for a phone). Offline:
  `python3 apps/qsys/tools/mock_qrc_server.py 11710` and `--port 11710`.
- Screenshots in a session: Playwright + Chromium are preinstalled.
- GitHub raw downloads are blocked from the cloud container; package
  registries (crates.io, npm, PyPI, apt) work.

## Next, before hardware (agreed list, not started)

1. ~~**`nest-surface --diag`**~~: done (`src/diag.rs`, README.md "On the
   unit"). First thing to run on the unit.
2. ~~**Connect off the loop**~~: done; connecting and discovery run on a
   thread. Still blocking: a Core that is connected but stops answering
   holds a step for up to 3 s per request (`exchange`) before it counts as
   lost. Rare; worth doing only if seen.
3. ~~**Runner tests**~~: done, `apps/qsys/surface/tests/runner.rs`, sharing
   qsys's mock by `#[path]`.
4. ~~**Hardware session checklist**~~: done, at the top of `HANDOFF.md`.
5. Optional: keep-awake as nestlocal does (`crates/nestlocal/src/wake.rs`:
   D-Bus `RegisterEntity` with nlsleepd, declining `RequestSleep`), behind an
   off-by-default option.

## Status, 2026-11-15

The surface runs on Erik's gen 3 against Designer's emulation (HANDOFF.md,
"Erik's unit as patched"). Open from that first run: how smooth it feels
(~30 frames a second; the panel layout step is the slow part), whether
nlclient ever takes the screen back, whether the unit sleeps while the
surface runs, and starting at boot.

## Apps in unfr0zen (Erik's decision, 2026-11-15; not started)

The upstream feature should be generic **Apps**, not a Q-SYS entry: an
Apps section in the unfr0zen exe where users tick the apps to install, as
Doom is ticked today, and an Apps entry on the UNFR0ZEN screen to launch
one. Doom's wiring is the model (firmware build -> host assets ->
`patch.rs` `Options::doom` overlay and nestlocal's `-doom` flag -> the
UNFR0ZEN screen's page in nlclient, `platform/common/nlclient` -> a
`.request` -> `crates/nestlocal/src/doom.rs` runs the launcher with the
screen hand-over). For the Apps feature, later: the hand-over's keeper thread
(`custom_screen.c`, `keeper` -> `wake_display` -> `light_display`) both
marks activity (keeps nlclient from sleeping) and returns
`nlUIResultLightDisplay` (relights at nlclient's brightness) every 2 s, so
an app cannot own the backlight while nlclient runs. Idea: while the
screen is owned, mark activity but return a result that does not light
the display, so the app owns the backlight. Needs the patched nlclient
rebuilt, its tests (`platform/common/nlclient/tests`) and a unit to try.
Erik decided: apps come as **bundle files**
(the Q-SYS app can live in its own repo); an app's settings (Q-SYS's Core
address) are entered **on the Nest itself**, with a ring keyboard like
the stock one (HANDOFF.md describes it); raise the idea upstream first: a
draft issue is in `UPSTREAM_APPS_ISSUE.md`, **for Erik to post, not us**.

## Later: an accent colour set from Q-SYS (Erik's idea, 2026-11-15)

To brand a unit to a customer's colour, the accent blue should be settable
from the design, by a dropdown rather than a colour picker. Leads, none
checked: polls already carry a `Color` field per control (HANDOFF.md, QRC
facts), never inspected; Erik suggests a Call Sync component's User Button
colour dropdown. Call Sync (for syncing mic LEDs and panel accents to call
status; controls listed by Erik in Designer) has, per state (idle, mute,
unmute, ringing) and for the user button, a `*.color` String (the
dropdown) and a `*.color.rgb` String twin, e.g. `user.button.color` and
`user.button.color.rgb`; not yet read: whether `.rgb` follows the dropdown
and its format (`qrc_discover.py IP --get Sync.user.button.color.rgb`).
Open choice: borrow the room's Call Sync colour, or a `NEST_` setting of
its own; a fallback is a `NEST_` combo box choosing from a fixed
list of colours. Settled UI choices to keep: no on/off or true/false text
on toggles or indicators; buttons keep "Press"/"Hold", Settings keeps
"Helper text: On/Off".

## Later: the Nest's sensors as Q-SYS triggers (Erik's wish)

Erik wants the unit's sensors as triggers for Q-SYS. Found so far
(HANDOFF.md): nlclient follows an ambient light sensor (auto-brightness)
and a far-field presence sensor (display on when someone is in view at
4-5 ft, off after they leave). Neither is a Linux device; nlclient holds
one serial port, `/dev/ttymxc5`, the best lead. Next: nlclient's log for
what it calls them; then, on the sacrificial unit with `--exclusive`
(nlclient stopped), listen on `ttymxc5`. If readable: publish presence and
light to the Core (e.g. as controls of a NEST_ component) and use presence
to wake the surface.

2026-11-20: on USB power alone `ttymxc5` read nothing in 30 s with
nlclient stopped (HANDOFF.md). Next: repeat on a powered base (24 V AC).
2026-11-21: on a powered base it sends framed messages unasked
(format and checksum in HANDOFF.md). Next: timed captures (still, covered,
lit, approach) to tie message types to light and presence.
2026-11-21, later: nlclient traced with strace while running (HANDOFF.md):
light found (`0x0a`), the host's frames and a set-up burst that wakes the
PIR data. Next: a presence trace with Erik in the room; then try replaying
the set-up with nlclient stopped (and the unit held awake).
2026-12-13: a listen-only capture on a freshly powered house base, with
nlclient never started, got no sensor frames at all (HANDOFF.md): the base
waits for the host. Next: replay the set-up burst, on a bench base (24 V AC
on R and C only, no HVAC wired), and watch for `0x0a`, `0x15` and `0x16`.

## Later: power from USB alone (Erik's wish, 2026-11-14)

Erik wants the unit to run from its USB port only, without the base's 24 V
(C wire). On USB alone the stock UI shows only "reconnect to base", but
unfr0zen's own screens showed during flashing, so the display and SoC run
on USB. Likely routes, not yet tried: the backplate simulator
(`--backplate-sim`, not in the current patch), and our surface owning the
screen anyway through the hand-over. Unknown: whether nlclient or nlsleepd
shut down or sleep without a base, and how the battery charges on USB.

## With hardware (in order)

1. **NAND backup before anything writes to the unit**; keep it outside the
   repository (never commit dumps or credentials, `AGENTS.md`). Ideally from a
   unit not yet on Erik's Wi-Fi or Nest account.
2. Root with unfr0zen (the Windows app's window; its CLI is not on Windows),
   with SSH. Recovery path: confirm it works.
3. Look around over SSH: `ps`, `/etc/init.d`, `/etc/monit*`, D-Bus services,
   who manages Wi-Fi, any watchdog, `/sys/class/backlight`, `/dev/fb0` and
   `/dev/input`. A NAND backup can also be unpacked offline (UBIFS root) to read
   the same; findings, in our own words, go in `HANDOFF.md`.
4. `install-unit.sh`, `nest-surface.sh --diag`, then `nest-surface.sh`:
   face upright and round, ring direction, frame rate, the hand-over (note `keeper.pid` is
   written only after nlclient's first bucket commit or a click on its
   UNFR0ZEN screen), and whether the unit suspends.
5. Then Settings that need hardware, starting at boot, and the stock vs
   nuclear decision.

A Claude Code session on Erik's own PC (or `claude remote-control` there) can
reach the unit over SSH, Designer and the backup; a cloud session cannot.

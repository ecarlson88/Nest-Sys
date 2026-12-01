# A launcher for control surface apps

Plan agreed with Erik on 2026-11-30. The gen 3 becomes a small device that
runs one control surface app at a time (Q-SYS today; OpenAVC, Crestron,
Extron and others later), chosen from a list on its own screen. It is not a
thermostat any more.

## Decisions

- **nlclient is not started.** It stays installed (unfr0zen's restore and
  updates keep working) but nothing runs it at boot. No thermostat
  functions, and no screen hand-over: the launcher owns the screen,
  backlight and sleep. Nothing else of the stock system is removed.
- **USB power only**, no base and no 24 V. On USB the sensors' serial line
  (`ttymxc5`) is silent, so **no light or presence sensors**: no
  auto-brightness, no presence wake (a turn or press wakes the screen).
  Revisit only for presence wake or Q-SYS triggers.
- **Apps are separate programs**, each described by a small file, so they
  can be built and installed independently.
- **At boot the last-used app starts**; holding the click inside an app
  quits it to the list.
- **Wi-Fi is set over SSH for now.** An on-screen Wi-Fi page comes later.
- **Branches** (since 2026-12-01): the launcher and what apps share are on
  `feature/launcher`, each app on a branch on top of it ([APPS.md](APPS.md),
  "Branches"). Before, all of it was on `feature/qsys`.
- Hardware work runs from a Claude Code session on Erik's PC (or Remote
  Control there): a cloud session cannot reach the unit.

## Shape

```text
crates/nest-ui    the shared device layer: framebuffer and panel layout,
                  ring and click, backlight, piezo, fonts and canvas (moved
                  out of crates/surface, unchanged in behaviour)
crates/launcher   the program run at boot: app list, Settings, Info,
                  starts and watches one app at a time, keeps the unit awake
crates/surface    the Q-SYS app, using nest-ui; launched by the launcher
```

### The app contract

An app is a folder `/media/data/apps/<id>/` holding `app.json`:

```json
{ "name": "Q-SYS", "icon": "icon.png", "exec": "/nestlabs/sbin/nest-surface", "args": [] }
```

- `exec` must be on the root file system (e.g. `/nestlabs/sbin`):
  `/media/data` is mounted noexec. The folder holds the rest: icon (PNG,
  drawn in the list), config, settings.
- The launcher lets go of the framebuffer and the input devices, then
  starts `exec` with `args`, the app's folder as working directory and
  `NEST_APP_DIR` set to it. The app owns the screen, ring, click,
  backlight and piezo until it exits.
- **Leaving:** a long hold quits the app (exit status 0), as the Q-SYS
  surface already does on its Controls list; each app shows the same exit
  arc while the hold builds (drawn by nest-ui, so all apps feel the same).
  The launcher cannot see the hold itself while an app has the ring
  grabbed, so this is the app's job.
- **Whatever the exit** (quit, crash, killed), the launcher takes the
  screen back and shows the list; a crash shows its exit status for a few
  seconds.
- An app does not need to keep the unit awake; the launcher does.

### The launcher

- **List:** the installed apps (name and icon), then Settings and Info;
  ring scrolls, click starts, in the surface's style (drum list, Inter,
  sounds).
- **Last used:** remembered in `/media/data/launcher/state.json`. At boot
  the last app starts directly. If it exits within 10 s of starting twice
  in a row, the launcher stays on the list instead (no crash loop at
  boot).
- **Settings:** brightness and screen timeout (the launcher's own screen;
  apps may keep their own), restored when an app exits.
- **Info:** IP address, Wi-Fi network and signal, launcher and app
  versions.
- **Awake:** holds the unit awake for as long as it runs, by the method
  phase 0 finds (stopping nlsleepd, or registering as a sleep entity that
  declines `RequestSleep`, as `crates/nestlocal/src/wake.rs` does).
- **Boot:** an init script and a monit check start and keep the launcher
  running; nlclient is not started (how is settled by phase 0).

## Phases

### 0. Hardware check (Erik's PC, the second unit, USB power; about an hour)

Confirms the foundation before anything is built on it. Record findings,
in our own words, in [HARDWARE.md](HARDWARE.md).

First, set the unit up again with the latest unfr0zen release (v0.6.1 on
2026-11-30; it was v0.5.1), before anything of ours goes on it, so the
check runs on what we build on. v0.6.0 moved unfr0zen's own programs
off the root volume to `/media/scratch/.unfr0zen` (see
`crates/unfr0zen-core/src/common/scratch.rs`). Options: SSH (an RSA
key, as the website now recommends for the gen 3) and the USB shell;
none of MQTT, Matter, Zigbee, Thread or Doom. Afterwards confirm SSH
works and Wi-Fi is still joined; note the version in `HANDOFF.md`.

1. Stop nlclient: `monit unmonitor nlclient; kill -9 $(pidof nlclient)`.
2. Log once every 10 s to a file in `/media/data`: wall time,
   `/proc/uptime`, `ip addr show wlan0`, a ping to the gateway. A suspend
   shows as the kernel's suspend count (`/sys/kernel/debug/suspend_stats`)
   rising, or as the monotonic clock falling behind uptime (`/proc/uptime`
   counts suspended time, so it shows no gap); a reset uptime is a reboot
   (watchdog). Run it for an hour, untouched.
3. If it suspends: repeat with nlsleepd also stopped (`monit unmonitor`,
   then kill) and see whether that alone keeps the unit awake and on Wi-Fi.
   Note anything else that dies or complains (`/var/log`, `logread`).
4. Find what starts nlclient at boot (`/etc/init.d`, `/etc/monit*`,
   `/etc/inittab`) and how to keep it from starting without editing stock
   files where possible (unfr0zen's overlays, or a boot script of ours that
   unmonitors and stops it).
5. Reboot with nlclient kept from starting: does Wi-Fi come back by
   itself (connman with its saved network), with no nlclient at all?
6. Wi-Fi over SSH: check whether this connman reads provisioning files
   (`/var/lib/connman/*.config`, `[service_*] Type = wifi`, `Name`,
   `Passphrase`); try one with a second network, or record what nlclient
   writes when it joins.
7. With nlclient stopped, `nest-surface --diag` and the backlight:
   brightness and off/on from `/sys/class/backlight`.
8. Where our programs should live: `mount` (is `/media/scratch` exec or
   noexec?) and `df` of `/`, `/media/scratch` and `/media/data`. Today
   `install-unit.sh` puts `nest-surface` in `/nestlabs/sbin` on root; if
   scratch allows running programs, `/media/scratch/.nest-apps` (a
   dot-name, which Nest's boot script leaves alone) may be the better
   home, as unfr0zen now does for its own. Also check that a later
   unfr0zen setup leaves our files on root and in `/media/data/apps`.

### 1. Shared device layer (cloud or PC; no unit needed) — done 2026-11-30

Move `canvas`, `input`, `device`, the fonts and the exit arc from
`crates/surface` into `crates/nest-ui`; `surface` uses it. A pure move:
the surface's tests and the simulator behave as before.

### 2. Launcher (cloud or PC; simulator first) — done 2026-11-30, not yet run on a unit

`crates/launcher`: app list, manifest reading, Settings, Info, last used
and the crash rule, tested like `surface` (state machine tests, mock apps
as scripts). A simulator front end in the browser, as `surface`'s, to see
and use the list. On Linux: hand the devices to the child and take them
back.

Done as planned, with these choices: an app's icon is its `icon.png`
(at most 512x512), or a disc with its initials without one; the list
slides as the Q-SYS surface's Controls list does; Settings holds
brightness (10 to 100%) and screen off (30 s, 1 min, 5 min, never); Info
shows the launcher's version, this unit's address, the Wi-Fi signal, and
any folder in the apps folder that is not a valid app, with why. An app
whose program is missing is listed as "Not installed" and not started.
The launcher keeps the console and backlight for its whole run and hands
an app only the framebuffer and the input devices.

Try it in a browser: `cargo run -p launcher --bin launcher-sim`, then open
<http://127.0.0.1:8480>. The examples in `crates/launcher/sim-apps` start a
stand-in (the app's name, and a long hold to quit back to the list). Tests:
`cargo test -p launcher -p nest-ui`. The unit's program is
`nest-launcher` (`src/bin/nest-launcher.rs`), built for Linux but never
run on a unit yet.

### 3. The Q-SYS surface as an app — done 2026-11-30, not yet run on a unit

`crates/surface/app/app.json`, which `install-unit.sh` puts in
`/media/data/apps/qsys` (with `config.json` when a Core is given). Under
the launcher (`NEST_APP_DIR` set) `nest-surface` keeps its config and
Settings in that folder, drives the backlight itself, and a long hold on
its Controls list quits back to the list, saying "Back to the apps". The
hand-over route (`nest-surface.sh`, `/media/data/nest-surface`) still
works, for running it beside the thermostat. No icon yet: the list shows
its initials. Leaving still takes two holds from a control's screen (a
hold opens the Controls list, a long hold there quits), as before.

### 4. On the unit (Erik's PC) — boot done 2026-12-01; keep-awake waits for the charger hour

`BOOT.md` has the design and what changed while building it. Build:
`sh crates/launcher/build-unit.sh`; install: `sh crates/launcher/install-unit.sh
UNIT`, then reboot the unit; apps: `install-app.sh`; back to the thermostat:
`sh crates/launcher/uninstall-unit.sh UNIT`, then reboot. Tests:
`crates/launcher/tests/boot/` (`edits.sh` and `host.sh` anywhere with dash,
`init.sh` on a unit). The plan it was:

Build and install script for launcher plus apps, the init script and
monit check, nlclient kept from starting (phase 0's way), keep-awake.
Then: boot to the last app, hold to the list, switch apps, reboot, Wi-Fi
drop, an hour untouched.

### Later

On-screen Wi-Fi page (ring keyboard, connman over D-Bus); OpenAVC, Crestron
and Extron apps from their branches' notes; an app's settings on the unit;
revisit the upstream "Apps" idea (`tools/qsys/UPSTREAM_APPS_ISSUE.md`) once
this works.

## Open questions (phase 0 answers them)

- Does the unit suspend, or reboot, with nlclient stopped on USB?
- Is stopping nlsleepd enough to stay awake, and safe?
- Does Wi-Fi come back after a reboot without nlclient?
- Can Wi-Fi be provisioned by a file over SSH?

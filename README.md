# Nest-Sys

**An app launcher and control surfaces for the Nest Learning Thermostat (3rd
generation).**

Nest-Sys turns a rooted 3rd generation Nest into a small round control panel.
At boot it starts a launcher in place of the thermostat app. The launcher
lists control surface apps on the Nest's own screen, and you use the ring and
the click to choose one.

> [!CAUTION]
> **The unit stops being a thermostat.** Once the launcher is installed,
> Nest's thermostat app (nlclient) no longer runs at boot. Don't install it
> on a unit that controls your heating or cooling. `uninstall-unit.sh` puts
> the thermostat back (see [Install](#install)).
>
> Nest-Sys is experimental and comes **without any warranty**. You use it at
> your own risk.

## Status

| Part                      | State                                                                      |
| ------------------------- | -------------------------------------------------------------------------- |
| Launcher                  | Boots on a gen 3 in place of nlclient. Tried on a spare unit on USB power. |
| App packages (`nest-app`) | Built and tested on a computer. Not yet tried on a unit.                   |
| Get apps                  | Shows on a unit; CI publishes apps from `main`. Installing not yet tried.  |
| Pomodoro app              | Runs on a unit: a 50/5 focus and break cycle and exit work.                |
| Timer app                 | Built and tested on a computer. Not yet tried on a unit.                   |
| Q-SYS app                 | Runs on a unit. Tried against Designer's emulation only, no real Core.     |
| Spotify app               | Runs on a unit: sign-in, playback and volume work. A few checks left.      |
| Sonos app                 | Runs on a unit with real speakers, grouped rooms included.                 |
| Music Assistant app       | Built and tested on a computer. Not yet tried on a unit.                   |
| Macropad app              | Runs on a unit: keys, volume and the drive work. Packed by hand.           |
| OpenAVC app (AV Panel)    | Tested on a computer against a real server. Not yet tried on a unit.       |
| Planned apps              | Issues with their notes: Crestron, Extron, …                               |

Only the **3rd generation** (`diamond3`) is supported, powered over USB with
no base. Light and presence sensors aren't used: a turn or a click wakes the
screen.

## How it works

- **Launcher** (`crates/launcher`): the program that runs at boot. It shows
  the installed apps, Settings (brightness, screen timeout, time zone, sounds) and Info (address,
  Wi-Fi, versions). It runs one app at a time and keeps the unit awake. At
  boot it starts the app you used last.
- **Apps**: separate programs, each with a folder under
  `/media/data/apps/<id>/` holding its `app.json`. An app takes over the
  screen, ring, click, backlight and piezo until it exits. A 3 s hold in any
  app returns to the list.
- **nest-ui** (`crates/nest-ui`): the screen, ring, click, backlight, piezo,
  fonts and look that apps share, plus a browser simulator.

[tools/launcher/APPS.md](tools/launcher/APPS.md) is the guide to writing an
app and installing it on a unit.

## Requirements

- A Nest Learning Thermostat (3rd generation), rooted with
  [unfr0zen](https://github.com/unfr0zen/unfr0zen) with SSH turned on (tried
  with v0.6.1), and already joined to Wi-Fi.
- Rust with the `armv7-unknown-linux-musleabihf` target. cargo-zigbuild is
  optional.

## Try it in a browser

No unit needed:

```sh
cargo run -p launcher --bin launcher-sim     # then open http://127.0.0.1:8480
cargo run -p nest-ui --example hello         # a sample app
```

The mouse wheel turns the ring. A click or Space is the click.

## Install

The gen 3's old SSH server needs these options on a newer computer:

```sh
export SSH_OPTS="-o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"
```

Build the launcher and install it, then reboot the unit:

```sh
sh crates/launcher/build-unit.sh
sh crates/launcher/install-unit.sh UNIT_ADDRESS
```

Add apps with `nest-app` ([APPS.md](tools/launcher/APPS.md), "Putting it on a
unit"):

```sh
cargo run -p launcher --bin nest-app -- install UNIT_ADDRESS app.nestapp
```

To put the thermostat back, uninstall, then reboot:

```sh
sh crates/launcher/uninstall-unit.sh UNIT_ADDRESS
```

[BOOT.md](tools/launcher/BOOT.md) explains how the unit boots into the
launcher. [HARDWARE.md](tools/launcher/HARDWARE.md) records what was found on
the unit.

## Tests

```sh
cargo test --workspace --locked
```

CI (`.github/workflows/ci.yml`) also runs `pre-commit run --all-files`,
clippy, the install scripts' tests and the launcher's build for the unit.

## Apps

Every app is on `main`, in `apps/<id>/`: its crate, its package folder
(`app.json`, `icon.png`) and its notes. An app not started yet is an issue
titled `app: ...` until its first code lands. See
[APPS.md](tools/launcher/APPS.md), "Where apps live".

## Built on unfr0zen

This repository began as a fork of
[unfr0zen](https://github.com/unfr0zen/unfr0zen), which roots and frees the
Nest over USB, and no longer follows it: unfr0zen's own code was removed, and
the tag `unfr0zen-base` marks the upstream commit it split from. A unit is
still rooted with unfr0zen's release, and keeps the nestlocal service it
installs. To root the unit, or to back up and restore its NAND, follow
[unfr0zen's documentation](https://unfr0zen.com/). Please don't report
Nest-Sys problems to unfr0zen.

## Disclaimers

- Modifying the thermostat voids its warranty.
- Nest-Sys is not affiliated with, endorsed or sponsored by Google LLC, Nest
  Labs, the unfr0zen project, or the makers of the products its apps control:
  Spotify AB (Spotify), QSC, LLC (Q-SYS), Sonos, Inc. (Sonos), OpenAVC LLC
  (OpenAVC) and the Music Assistant project. Nest and Nest Learning Thermostat
  are trademarks of Google LLC; Spotify is a trademark of Spotify AB; Q-SYS is
  a trademark of QSC, LLC; Sonos is a trademark of Sonos, Inc.; OpenAVC is a
  trademark of OpenAVC LLC. Other product names are trademarks of their
  owners.

## License

[GNU General Public License v3.0](LICENSE), as unfr0zen. The Inter fonts in
`crates/nest-ui/fonts` are under the SIL Open Font License.

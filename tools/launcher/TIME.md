# Local time for apps: design

Agreed with Erik on 2026-12-06. The launcher learns the unit's time zone
and hands it, with its screen-off setting, to every app it starts. Built
([TIME_PLAN.md](TIME_PLAN.md)); not yet tried on a unit. Written for the Timer app ([apps/timer/DESIGN.md](../../apps/timer/DESIGN.md)),
whose alarms need local time; any app showing a clock can use it.

## Why

Nothing in Nest-Sys knows the time zone. The system clock is set over
the network by Nest's `nestlocal` (APPS.md, "The unit") and is very
likely UTC, so an alarm set for 12:30 would ring hours off. Erik wants
the zone found on its own where possible, with a manual setting in the
launcher that overrides it. He also wants apps to dim the way the
launcher does, which apps cannot do today: the launcher's screen-off
setting lives in its own `state.json` and apps are not told it.

## Goals

- Local time, daylight saving included, available to every app.
- The zone found without Erik doing anything, when it can be.
- A Time zone row in the launcher's Settings that overrides it.
- Apps told the launcher's screen-off setting.

## Non-goals

- Setting the system clock: `nestlocal` does it. If the unit check
  (below) shows it does not under our launcher, a network time client
  is a separate piece of work.
- Changing Pomodoro or Q-SYS to use the new settings. They keep their own
  dimming; they can adopt it later.
- Changing a running app's settings: a change takes effect the next time
  an app starts.

## Anti-goals

- A wrong zone shown as if it were right: Settings always says where the
  zone came from, and "Not set" when it is UTC by default.
- The launcher's list waiting on the network: the lookup runs on a thread
  of its own, with time limits.

## Approaches considered

- **Environment variables set by the launcher (chosen).** The launcher
  sets them on every app it starts, as it sets `NEST_APP_DIR`; a helper in
  `nest-ui` reads them. Apps never see the launcher's files.
- **Apps read the launcher's `state.json`.** No launcher change, but every
  app would depend on the launcher's private file format.

## Design

### Launcher settings and app settings

The rule, agreed with Erik and added to APPS.md ("What it should do, to
feel like the others"):

1. The launcher owns the settings that are the same everywhere:
   brightness, screen off, time zone. It hands them to every app.
2. Apps follow them, and depart only where their purpose calls for it
   (Pomodoro and Timer keep the screen lit while counting; Timer is a
   desk clock). The app's design says so; it is not a setting.
3. An app has settings of its own only for what is unique to it, such as
   which Q-SYS Core it controls.

Q-SYS keeps its own brightness, screen-off, idle and clock settings for
now; moving it onto the launcher's is an issue of its own, opened with
this change.

### Where the zone comes from, in order

1. **Manual:** the zone picked in Settings, if one is.
2. **The unit:** a zone Nest left on the unit. `/etc/localtime`, if
   present, is a TZif file whose last line is the POSIX rule. Where else
   Nest may keep it (its own settings files) is to be found on the unit:
   the first hardware step. Whatever is found is read here.
3. **The network:** once per boot, when 1 and 2 find nothing and Wi-Fi is
   up, the launcher asks an IP geolocation service for the zone name
   (`ip-api.com/json?fields=timezone`, plain HTTP: TLS on the unit is
   untried). Erik accepted that this sends the unit's public IP to a
   third party and that a VPN gives a wrong answer. Connect and read
   limited to 5 s, the reply to 4 KB; the name is used only if it is in
   the built-in table. On failure it tries again every 5 min until it
   succeeds once. The answer is kept in `state.json` so a boot with no
   network still has it.
4. **UTC**, shown as "Not set".

### The zone table

Built into the launcher: every IANA zone name with its POSIX rule (for
example `America/Chicago` → `CST6CDT,M3.2.0,M11.1.0`), generated from the
tz database by a script under `tools/launcher/` and committed. Settings
offers a short list of common zones from it (about 30), plus "Automatic";
a zone found by the unit or the network shows by name even when it is not
on the short list.

### Settings

A row between Screen off and Back:

```text
   Screen off  1 min
   Zone  US Central          <- in the middle
   Back
   From the network
   Click to change
```

The row reads "Zone" and the place ("Not set" for none; a zone with no
name by its offset, "UTC-6"), short enough to fit the drum. While it is in
the middle, the line above the hint says where the zone came from:
"Picked here", "From the thermostat", "From the network", or "UTC until
one is found". Clicking edits it, as the other rows: a drum of
"Automatic" then the short list. "Automatic" clears the manual zone.

`state.json` gains `"tz"` (the manual zone name, absent when automatic)
and `"tz_found"` (`{ "name": ..., "rule": ..., "from": "unit" | "network" }`). Missing
or unknown names are ignored, as the file's other fields are.

### What apps are given

Set on every app the launcher starts (`launcher-sim` runs its sample
apps in-process and starts none):

| Variable          | Value                                         |
| ----------------- | --------------------------------------------- |
| `TZ`              | the POSIX rule, or `UTC0` when not set        |
| `NEST_TZ_NAME`    | the zone's name (`America/Chicago`), or unset |
| `NEST_SCREEN_OFF` | seconds (`60`) or `never`                     |
| `NEST_SOUNDS`     | `on`, or `off` for no ring and click sounds   |

`nest-ui` gets a small module that reads them: the screen-off time (the
launcher's default, 60 s, when unset or malformed), and local time from
`TZ` (UTC when unset or malformed), including whether the clock looks set
(after 2025; before nestlocal it can read 1969 or 2000). Static musl has
no tz database, so the rule string is parsed in Rust.

APPS.md gets a line on these variables, and the rule above.

## Constraints

- Static `armv7-unknown-linux-musleabihf`; no new C dependencies.
- Anything from the network is hostile: size and time limits, the name
  checked against the table.
- One pull request (`launcher:`), changing shared code and no app; apps
  need nothing from it to keep working.

## Calls made in writing this (Erik to check)

- `ip-api.com` as the lookup service, over plain HTTP.
- The lookup retries every 5 min until it succeeds once per boot.
- The full table built in, about 30 zones offered in Settings.
- Settings names the source on the hint line, so the row fits the drum.
- A settings change reaches an app only when it next starts.

## Left to the builder

The table's generator and format; the HTTP client (a few lines over
`TcpStream` will do); whether to parse POSIX rules by hand or with a
pure-Rust crate; the curated list; layout of the new row; the tests (the
source order, `state.json` round trips, the env values, the rule parser
across a daylight-saving change, malformed replies and rules).

## On the unit

1. Find whether and where Nest keeps a zone: `ls -l /etc/localtime; echo
$TZ; date`, and a look through Nest's settings files. Read only.
2. Confirm the clock is set by `nestlocal` with our launcher running.
3. After the change: the zone shows in Settings, an app sees `TZ`.

# Pomodoro: design

Agreed with Erik on 2026-12-02. A focus timer for the gen 3, run by the
launcher like any other app ([APPS.md](../../tools/launcher/APPS.md)). Not built yet.

## Why

Erik's own focus timer, on the unit at his desk. He has not used the
Pomodoro technique before and expects to change it once he tries it, so
the first version is small and easy to change: two presets, nothing
clever.

## Goals

- Two presets: **25/5** (25 min focus, 5 min break) and **50/10**.
- Quick to start: pick a preset, click.
- Hard to miss when a phase ends; easy to ignore while it runs.
- Readable at a glance from the desk while running.
- Behaves as every launcher app must (APPS.md, "What your app must do").

## Non-goals (for now)

- A long break every fourth round.
- Lengths other than the two presets.
- A running timer surviving a power cut or restart.
- History across days, or any network use.

All could come later; nothing here should make them hard.

## Anti-goals

- A phase running out while Erik is away from the desk: phases never
  start on their own.
- A bump of the ring changing a running timer.
- A screen that goes dark while a timer runs, so it cannot be read at a
  glance.

## Approaches considered

- **A standalone app on `nest-ui` (chosen).** A crate of its own,
  `apps/pomodoro`, packed and installed with
  `nest-app`. Follows `hello.rs`.
- **An example in `nest-ui`, as `hello` is.** `nest-ui` is shared by every
  app, and an example cannot be packed as an app.
- **A page of the launcher.** Against "apps are separate programs"; a
  timer change would mean a launcher update.

## Design

### Names

| What              | Name                                              |
| ----------------- | ------------------------------------------------- |
| Crate and program | `apps/pomodoro`, binary `pomodoro`                |
| Package folder    | `apps/pomodoro/package/`                          |
| App id and name   | `pomodoro`, "Pomodoro"                            |
| Notes             | `apps/pomodoro/` (this file)                      |
| Package           | `pomodoro-<version>.nestapp`, starting at `0.1.0` |

`app.json`:

```json
{ "id": "pomodoro", "name": "Pomodoro", "version": "0.1.0", "exec": "bin/pomodoro", "devices": ["diamond3"] }
```

### Screens and controls

The exit rule holds everywhere: from the ordinary hold (0.7 s) on, the
screen shows `look::exit_arc`; at the long hold (3 s) the app exits with
status 0. "Hold to exit" is written somewhere on every screen.

**Pick.** A drum (`look::drum`) of the two presets, "25 / 5" and
"50 / 10". Turning moves between them (`input::ListGear`, `Tick` per
step, `End` against an end); a click starts a focus block. It opens on
the preset used last.

```text
          25 / 5        <- chosen
          50 / 10
       Hold to exit
```

**Running (focus or break).** Minutes and seconds left, large, in the
middle; the phase and the round below ("Focus · round 2", "Break"); an
edge arc (`look::edge`) that empties as the phase runs. Focus and break
have different arc colours.

- Turning does nothing.
- Click: pause or resume. Paused, the time stops, "Paused" is shown and
  the arc dims.
- A hold released before the long hold (between 0.7 s and 3 s) opens the
  menu.

**Menu.** A drum: **Resume**, **Skip to break** (in a break: **Skip
break**), **Restart** (this phase from its full length), **Change
preset** (back to Pick). Click chooses, a hold released before 3 s goes
back to the timer. The timer keeps running behind the menu unless it was
paused. Left untouched for 15 s the menu closes back to the timer, so a
running timer is never hidden for long; if the phase reaches zero while
the menu is open, the menu closes and Phase over shows.

**Phase over.** At zero the screen goes to full brightness, a chime
plays, and it shows what is next and waits:

```text
            Break
            5:00
       Click to start
```

A click starts it (focus then break then focus, and so on). Nothing
starts on its own. A hold released before 3 s does nothing here, nor on
Pick: only the exit arc shows while it builds. If nothing is touched the chime repeats once a minute,
five times in all, then stops; the screen keeps waiting.

**Rounds.** A focus block that runs to zero adds a round. Skipped focus
does not. The count is kept only while the app runs; it starts at 1 for
the first block.

### Screen brightness

"Normal" is the level the backlight had when the app started (the
launcher's brightness setting, which `device::Backlight` reads on open).

| State                                            | Backlight                                       |
| ------------------------------------------------ | ----------------------------------------------- |
| Running (menu open or not), after 15 s untouched | dim (readable, about 10 %)                      |
| Running, touched in the last 15 s                | normal                                          |
| Phase over, waiting                              | normal from the chime, dim after the last chime |
| Pick or paused, 60 s untouched                   | off                                             |

The first press or turn on a dim or dark screen only wakes it: a turn
moves nothing and a click does nothing. A press that wakes the screen
still counts toward a hold, so the exit (and the menu) work from a dim
screen without pressing twice. `device::Backlight` fades over about 2 s;
only while it fades to off is nothing new drawn. Dimming and waking keep
drawing, so the countdown never stops moving.

### Sound

The chime is three short rising tones, by ear on the unit. `device::Beeper`
drops tones sent while others wait, so the app sends each tone once the
one before has had time to sound, from its loop, not all at once.
`Tick` and `End` as other apps; silent on a click.

### What it keeps

`settings.json` in `NEST_APP_DIR`: the last preset only. Written whole
(`x.new`, `sync_all`, rename), so a power cut leaves the old or the new.
A missing or unreadable file means 25/5. A running timer is not kept.

### Time

All timing uses `Instant` (the wall clock can be wrong after boot). The
state machine takes the time as an argument and never reads a clock, so
tests drive it through whole phases in no time, as `hello.rs` does.

### Icon

The flat tomato chosen from the mockups (red body with darker ribs, a
highlight, a green leaf and stem): `apps/pomodoro/icon.svg`, committed
with this design, from which `icon.png` (256x256, transparent) is made. It is drawn by
hand for this app; no other company's artwork.

## Constraints

- Static `armv7-unknown-linux-musleabihf`, as APPS.md says; no network.
- Code shared with other apps changes on `feature/launcher` only. This
  design needs nothing new from `nest-ui`.
- On the unit: SIGTERM ends it within 3 s, exit 0 on leaving, nothing
  started that outlives it, and the "Before calling an app done" list in
  APPS.md.
- Hardware tries run from Erik's PC: a cloud session cannot reach the unit.

## Calls made in writing this (Erik to check)

- Dim after 15 s while running, at about 10 %; off after 60 s when
  nothing runs. Normal is the launcher's brightness.
- The menu closes itself after 15 s untouched; a phase ending closes it.
- A press that wakes the screen still builds a hold.
- A short hold does nothing on Pick and on Phase over.
- Chime five times at most, a minute apart.
- The menu's items, and that the timer runs on behind it.
- A skipped focus block does not count as a round.
- The round count resets when the app starts.

## Left to the builder

The module layout inside the crate; exact colours, sizes and the chime's
pitches (by ear, on the unit); how `icon.png` is made from the SVG; the
tests, which cover the whole state machine with a fake clock (presets,
pause, menu, skip, restart, phase over, chime repeats, wake-only first
input, brightness states, exit from every screen) and the settings file
(missing, malformed, written whole); and a short `apps/pomodoro/README.md`
on building, packing and installing it.

# Timer: design

Agreed with Erik on 2026-12-06. A kitchen-style timer and a short list of
alarms for the gen 3, run by the launcher like any other app
([APPS.md](../../tools/launcher/APPS.md)). Built ([PLAN.md](PLAN.md)); not
yet tried on a unit. It needs local
time from the launcher first ([TIME.md](../../tools/launcher/TIME.md)).

## Why

Erik's unit sits on his desk. He wants it for cooking and work
reminders: start a timer quickly, often one he has used before, and set
an alarm for a meeting or a call. Both work only while the app is open,
which is how he will use it.

## Goals

- One countdown timer: set a length on the ring, click to start.
- The last four lengths started kept as recents, one click to start again.
- Up to 6 alarms, each a time of day and on or off, ringing once.
- Hard to miss when time is up; readable from the desk while running.
- The screen never dims while a timer counts down.
- A desk clock when idle: a dim clock face that stays on while the app is
  open.
- No settings of its own: brightness and time zone come from the
  launcher (TIME.md, "Launcher settings and app settings").
- Behaves as every launcher app must (APPS.md, "What your app must do").

## Non-goals (for now)

- Several timers at once. One at a time now, but the running timer is
  kept apart from the screens so a list of them can come later without
  starting over.
- Snooze.
- Alarms repeating on weekdays, or labels.
- Timers or alarms while the app is closed, or surviving a restart.
- A stopwatch counting up.

## Anti-goals

- Missing the end: the chime repeats until it is dismissed.
- A bump of the ring changing a running timer.
- An alarm ringing at the wrong hour: alarms are not armed until the
  clock is set, and use the launcher's zone.

## Approaches considered

- **A new app, copying from Pomodoro (chosen).** `apps/timer`, its own
  crate, taking Pomodoro's countdown, chime, settings saver and
  brightness handling and adapting them. Pomodoro is untouched; the cost
  is two copies.
- **Move those pieces into `nest-ui` first.** One copy, but it changes
  Pomodoro and grows the first pull request. Worth it once a third app
  wants them.
- **Timer modes inside Pomodoro.** A different app with a different job.

## Design

### Names

| What              | Name                                    |
| ----------------- | --------------------------------------- |
| Crate and program | `apps/timer`, binary `timer`            |
| App id and name   | `timer`, "Timer"                        |
| Package           | `timer-<version>.nestapp`, from `0.1.0` |

```json
{ "id": "timer", "name": "Timer", "version": "0.1.0", "exec": "bin/timer", "devices": ["diamond3"] }
```

### Screens and controls

The exit rule holds everywhere, as in Pomodoro: from the hold (0.7 s)
`look::exit_arc` shows; at 3 s the app exits with status 0. Turning lists
uses `input::ListGear` with `Tick` and `End`.

**Home.** The local time large at the top (`--:--` until the clock is
set), the next alarm under it if one is on ("Alarm 12:30 PM"), and a drum:

```text
         2:07 PM
     Alarm 12:30 PM
     ---------------
          10:00          <- recents, newest first
          3:00
        New timer
         Alarms
       Hold to exit
```

It opens on the newest recent, or on New timer when there are none.
Clicking a recent starts it at once.

**Set.** The length, large; turning changes it, in steps that grow with
it: 5 s below 1 min, 15 s to 10 min, 1 min to 1 h, 5 min above, up to
12 h. It opens on the last length started (5:00 when none). Click starts;
a hold released before 3 s goes back to Home.

**Running.** Time left large (`m:ss`, `h:mm:ss` from an hour), an edge
arc emptying, the length below ("of 10:00"). Turning does nothing. Click
pauses or resumes ("Paused", the arc dims). A hold released before 3 s
opens the menu: **Resume**, **Restart**, **Cancel** (back to Home). The
timer runs on behind the menu, which closes itself after 15 s untouched.

**Time's up.** Full brightness, the chime, and the count past zero:

```text
         Time's up
        over by 0:42
      Click to dismiss
```

The chime repeats every minute until clicked; Home after.

**Alarms.** A drum of the alarms by time, then **Add alarm** (hidden at
6), then **Back**:

```text
     7:45 AM   off
    12:30 PM   on
       Add alarm
         Back
```

Clicking an alarm opens it: **On / Off**, **Time**, **Delete**, **Back**.
Time is set hour, then minutes, then AM or PM on the ring, a click moving
from one to the next. Add alarm goes straight to setting a time, and the new
alarm is on. Giving an alarm a time turns it on too, so a one-off alarm
that has rung is used again by setting its time.

**Ringing.** At an alarm's time, from any screen (a running timer keeps
running behind it): full brightness, the chime, "Alarm 12:30 PM", "over by"
counting, until clicked; then back where it was. The alarm turns off. If
a timer ends or another alarm comes due while one is showing, it shows
next.

### Alarms and the clock

Times are shown in 12-hour form only (`2:07 PM`), on Home and in alarms;
there is no 24-hour option.

An alarm rings once, in the first minute after its time, then turns off.
While the clock is not set (before 2025), nothing is armed and Home shows
`--:--`. An alarm whose time passed while the app was closed does not
ring later; it waits for its next time. Daylight saving is the rule's
job: the alarm is a local time of day.

### Clock face

Left untouched on any screen but Running, Time's up and Ringing, the app
goes to the clock face and dims, after the launcher's screen-off delay
(`NEST_SCREEN_OFF`; 60 s when unset or "never"). Where the launcher would
go dark, Timer becomes a desk clock instead: it never turns the screen
off while open.

```text
         2:07 PM
      Sun, Dec 6
     Alarm 12:30 PM
```

The time large, the date, and the next alarm if one is on. A paused
timer shows instead of the alarm ("Paused · 3:12 left"). Until the clock
is set it shows `--:--` and no date. The first press or turn only wakes
it, back to the screen it left; a hold still builds from it, as Pomodoro.

### Screen brightness

"Normal" is the launcher's brightness, which `device::Backlight` reads on
open.

| State                               | Backlight                             |
| ----------------------------------- | ------------------------------------- |
| A timer counting down (menu or not) | normal, always                        |
| Time's up or ringing                | normal until dismissed                |
| Anything else, touched lately       | normal                                |
| Clock face                          | dim (readable, about 10 %), never off |

The screen never goes dark while the app is open; leaving it returns the
unit to the launcher's own screen-off.

### Sound

Pomodoro's chime and its tone pacing, with longer, higher notes (2.5,
3 and 3.5 kHz, 400 ms each) to be heard across a room. Silent on a click.

### What it keeps

`settings.json` in `NEST_APP_DIR`, written whole (`x.new`, `sync_all`,
rename) on its own thread, as Pomodoro:

```json
{ "recents": [600, 180], "alarms": [{ "at": "12:30", "on": true }] }
```

Recents are seconds, newest first, at most 4, no repeats (starting one
again moves it to the front). A missing or malformed file, or bad
entries, are dropped. A running timer is not kept. Alarm times are kept
as 24-hour `HH:MM`; only the screen uses 12-hour.

### Time

Countdowns use `Instant`, as Pomodoro. Alarms use the wall clock in local
time via `nest-ui`'s helper (TIME.md). The state machine takes both times
as arguments and reads no clock, so tests drive it through days.

### Icon

A stopwatch, flat, drawn by hand in `icon.svg`, rendered to `icon.png`
(256x256, transparent).

## Constraints

- Static `armv7-unknown-linux-musleabihf`; no network.
- Lands after the launcher change; one `timer:` pull request touching
  only `apps/timer` and the workspace's `Cargo.toml` and `Cargo.lock`.
- On the unit: SIGTERM ends it within 3 s, exit 0 on leaving, and the
  "Before calling an app done" list in APPS.md. Hardware tries run from
  Erik's PC: a cloud session cannot reach the unit.

## Calls made in writing this (Erik to check)

- Up to 6 alarms; no labels.
- The Set screen's step sizes, a 12 h maximum, 5:00 as the first length.
- The clock face comes after the launcher's screen-off delay (60 s when
  that is "never"), at about 10 %, never off; it shows the date.
- A paused timer goes to the clock face, shown on it.
- The chime repeats every minute with no limit until dismissed.
- A recent starts at once on click; there is no way to delete one, as
  newer ones push it out.
- An alarm turns itself off after ringing; a missed one does not ring.
- The timer menu: Resume, Restart, Cancel.

## Left to the builder

The module layout; colours, sizes and the stopwatch's drawing; the tests
(every screen and control, recents order, alarm arming and the clock not
set, alarm and timer ending together, brightness states, wake-only first
input, exit from every screen, the settings file); a README like
Pomodoro's, and the app's row in the repository README's status table.

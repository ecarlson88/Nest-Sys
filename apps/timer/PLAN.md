# Timer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Timer app for the launcher: one countdown with four recents, up to six one-off alarms, and a dim desk clock when idle, packed as `timer-0.1.0.nestapp`.

**Architecture:** A crate `apps/timer` on `nest-ui`, shaped like Pomodoro. A pure state machine (`app.rs`) takes events, the monotonic `now_ms` and the local wall time (`Option<Local>`, `None` while the clock is not set) as arguments. The running timer is a field of its own (`timer: Option<Countdown>`), apart from the screens, so a list can replace it later. Alerts (timer up, alarm) queue in a `VecDeque` shown over the screen. `draw.rs` paints, `chime.rs` and `timer.rs` are copied from Pomodoro, `settings.rs` keeps recents and alarms, and `main.rs` runs it in the browser or on the unit.

**Tech Stack:** Rust 2021; `nest-ui` (path, with `clock` and `env` from the launcher plan); `serde_json` 1; `tempfile` 3 (tests).

**Spec:** [`apps/timer/DESIGN.md`](DESIGN.md); [`tools/launcher/TIME.md`](../../tools/launcher/TIME.md) for local time; [`tools/launcher/APPS.md`](../../tools/launcher/APPS.md) for the rules every app keeps.

## Global Constraints

- Starts after [TIME_PLAN.md](../../tools/launcher/TIME_PLAN.md) has landed on `main`: it uses `nest_ui::clock` and `nest_ui::env`.
- One pull request, `timer: ...`, touching only `apps/timer`, the workspace `Cargo.toml` (member) and `Cargo.lock`, and the app's row in the root README's status table.
- App id `timer`, name `"Timer"`, version `0.1.0`, exec `bin/timer`, devices `["diamond3"]`.
- Exit: `look::exit_arc` from the hold (0.7 s); the long hold (3 s) quits with status 0 on every screen, the clock face included. "Hold to exit" is on Home.
- Set steps: 5 s below 1 min, 15 s below 10 min, 1 min below 1 h, 5 min from 1 h; 5 s to 12 h; first length 5:00.
- Recents: at most 4, seconds, newest first, no repeats.
- Alarms: at most 6; minute of day; one-off (turn off after ringing); ring only in their own minute; nothing armed while the clock is not set.
- Times shown 12-hour only (`nest_ui::clock::hm_12`); kept as `"HH:MM"` 24-hour in `settings.json`.
- Chime: Pomodoro's three notes, repeated every 60 s while an alert shows, no limit.
- Light: `Normal` while counting, alerting or touched lately; `Dim` (`0.10`, never above normal) on the clock face; never off. Clock face after `nest_ui::env::screen_off_from_env()` seconds untouched, 60 s when that is `None`.
- Clock face appears on any screen except while the timer counts down (Running or its Menu) or an alert shows. The first input on it only wakes; a hold still builds.
- Settings: `settings.json` in `NEST_APP_DIR`, `x.new` + `sync_all` + rename, on a saver thread. Malformed entries dropped.
- Every commit: `cargo test --workspace --locked`, clippy `-D warnings`, pre-commit clean. Subjects `timer: ...`, lowercase.

## Review Focus

1. **The clock not set** (1970 or 2000 after boot): no alarm rings, the face and Home show `--:--`. Once the time arrives, alarms whose minute has passed do not ring late. Test `nothing_rings_until_the_clock_is_set` in Task 4.
2. **A timer and an alarm due together, or two alarms in one minute**: both show, one after the other, and nothing is lost. Test `alerts_queue_one_after_another` in Task 4.
3. **Daylight-saving days**: a 2:30 AM alarm on the spring-forward night does not ring, and 1:30 AM on the fall-back night rings once, not twice. Test `alarms_across_daylight_saving` in Task 4.
4. **A settings file from a hand edit or a newer version** (9 recents, duplicates, `"at": "25:99"`, 10 alarms, a 0 or 2-day recent): loads within the limits. Test `settings_are_cleaned_on_load` in Task 2.
5. **Turning hard at the ends on Set** (below 5 s, past 12 h): it stops with `End`, never wraps. Test `set_stops_at_the_ends` in Task 1.

---

### Task 1: crate, countdown and lengths

**Files:**

- Create: `apps/timer/Cargo.toml` (as Pomodoro's, `name = "timer"`, description "A timer and alarms for the Nest launcher"), `apps/timer/src/lib.rs`, `apps/timer/src/timer.rs`, `apps/timer/src/chime.rs`
- Modify: root `Cargo.toml` (add `"apps/timer"` to `members`), `Cargo.lock`

**Interfaces:**

- Produces:
  - `timer::Countdown`: a copy of Pomodoro's (`start`, `pause`, `resume`, `is_paused`, `left_ms`, `is_done`, `fraction_left`) plus `pub fn over_ms(&self, now_ms: u64) -> u64` (time past zero) and `pub fn length_ms(&self) -> u64`
  - `pub const MIN_MS: u64 = 5_000; pub const MAX_MS: u64 = 12 * 3_600_000; pub const FIRST_MS: u64 = 300_000;`
  - `pub fn step(ms: u64, steps: i32) -> u64` (moves one step per unit; a step down uses the step size of the band below `ms`, so `step(60_000, -1) == 55_000`; clamps to MIN..=MAX)
  - `pub fn fmt_len(ms: u64) -> String` (`"0:05"`, `"10:00"`, `"1:05:00"`; seconds rounded up for a running timer by the caller)
  - `chime::{Chimer, Note, NOTES}` copied unchanged from Pomodoro.

- [ ] **Step 1: Failing tests** in `timer.rs`:

```rust
#[test] fn steps_grow_with_the_length() {
    assert_eq!(step(30_000, 1), 35_000);
    assert_eq!(step(55_000, 1), 60_000);
    assert_eq!(step(60_000, 1), 75_000);
    assert_eq!(step(60_000, -1), 55_000);
    assert_eq!(step(600_000, 1), 660_000);
    assert_eq!(step(600_000, -1), 585_000);
    assert_eq!(step(3_600_000, 1), 3_900_000);
    assert_eq!(step(3_600_000, -1), 3_540_000);
    assert_eq!(step(300_000, 3), 345_000);
}
#[test] fn set_stops_at_the_ends() {
    assert_eq!(step(MIN_MS, -1), MIN_MS);
    assert_eq!(step(10_000, -50), MIN_MS);
    assert_eq!(step(MAX_MS, 1), MAX_MS);
    assert_eq!(step(MAX_MS - 60_000, 500), MAX_MS);
}
#[test] fn lengths_read_as_clocks() {
    assert_eq!(fmt_len(5_000), "0:05");
    assert_eq!(fmt_len(600_000), "10:00");
    assert_eq!(fmt_len(3_900_000), "1:05:00");
}
#[test] fn over_counts_past_zero() {
    let c = Countdown::start(10_000, 0);
    assert_eq!((c.is_done(10_000), c.over_ms(52_000)), (true, 42_000));
}
```

- [ ] **Step 2: Run** `cargo test -p timer`; expect compile failure.
- [ ] **Step 3: Implement.** Copy `timer.rs`'s `Countdown` and `chime.rs` from `apps/pomodoro/src`, dropping `Preset`, `Phase` and `MINUTE_MS`. Add the functions above. `lib.rs` lists the modules with a doc line pointing to DESIGN.md.
- [ ] **Step 4: Run** `cargo test -p timer`, expect pass.
- [ ] **Step 5: Commit** `timer: add the crate, its countdown and lengths`.

### Task 2: settings: recents and alarms

**Files:**

- Create: `apps/timer/src/settings.rs`

**Interfaces:**

- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Alarm { pub minute: u16, pub on: bool }` (`minute` 0..1440)
  - `#[derive(Clone, Debug, Default, PartialEq, Eq)] pub struct Settings { pub recents: Vec<u64>, pub alarms: Vec<Alarm> }` (`recents` in ms; file holds seconds)
  - `pub const RECENTS: usize = 4; pub const ALARMS: usize = 6;`
  - `impl Settings { pub fn used(&mut self, length_ms: u64); }` (to the front, no repeats, at most 4)
  - `pub fn load(dir: &Path) -> Settings`, `pub fn save(dir: &Path, s: &Settings) -> io::Result<()>`, `pub struct Saver` with `spawn(dir)` and `keep(Settings)` (as Pomodoro, keeping only the latest waiting)
  - Alarms kept sorted by `minute`; two alarms with the same minute kept once (on wins).

- [ ] **Step 1: Failing tests:**

```rust
#[test] fn used_moves_to_the_front_and_keeps_four() {
    let mut s = Settings::default();
    for ms in [60_000, 120_000, 180_000, 240_000, 120_000, 300_000] { s.used(ms); }
    assert_eq!(s.recents, [300_000, 120_000, 240_000, 180_000]);
}
#[test] fn round_trips_whole() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings { recents: vec![600_000, 180_000], alarms: vec![Alarm { minute: 7 * 60 + 45, on: false }, Alarm { minute: 12 * 60 + 30, on: true }] };
    save(dir.path(), &s).unwrap();
    assert_eq!(load(dir.path()), s);
    let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(text.contains("\"07:45\"") && text.contains("600"));
}
#[test] fn settings_are_cleaned_on_load() {
    // recents [1,2,3,4,5,6,7,8,9]*60 with a repeat, a 0 and 172800: first four valid kept, in order.
    // alarms: "25:99", "7:5", 10 valid ones, a duplicate "12:30": only valid "HH:MM", sorted, unique, at most 6.
    // a file over 4096 bytes, or not JSON: Settings::default().
}
```

- [ ] **Step 2: Run** `cargo test -p timer settings`; expect failure.
- [ ] **Step 3: Implement**, on Pomodoro's `settings.rs` (4096-byte cap, write-new-then-rename, saver thread). Recents in the file must lie within MIN..=MAX and be whole seconds.
- [ ] **Step 4: Run**, expect pass.
- [ ] **Step 5: Commit** `timer: keep recent timers and alarms`.

### Task 3: the state machine: timer screens

**Files:**

- Create: `apps/timer/src/app.rs`

**Interfaces:**

- Consumes: `timer::{Countdown, step, FIRST_MS}`, `settings::{Settings, Alarm}`, `nest_ui::input::{Event, ListGear}`, `nest_ui::clock::Local`, `nest_ui::Sound`.
- Produces:

```rust
pub enum Screen {            // Clone, Copy, Debug, PartialEq, Eq
    Home { at: usize },      // rows: recents.., NewTimer, Alarms
    Set { ms: u64 },
    Running,                 // the timer, counting or paused
    Menu { at: usize },      // Resume, Restart, Cancel
    Alarms { at: usize },    // alarms.., Add alarm (when < 6), Back
    Alarm { index: usize, at: usize },            // On/Off, Time, Delete, Back
    AlarmTime { index: Option<usize>, field: Field, hour: u8, minute: u8, pm: bool },
}
pub enum Field { Hour, Minute, AmPm }
pub enum HomeRow { Recent(u64), NewTimer, Alarms }
pub enum Alert { TimerUp, Alarm { minute: u16 } }   // Clone, Copy, Debug, PartialEq, Eq
pub enum Light { Normal, Dim }
pub enum Cue { Sound(Sound), Chime }
pub struct App {
    pub screen: Screen,
    pub timer: Option<Countdown>,
    pub settings: Settings,
    pub alerts: VecDeque<(Alert, u64)>, // with when it became due (now_ms)
    pub face: bool,                     // the clock face is showing
    pub held_ms: Option<u64>,
    pub quit: bool,
    pub out: Vec<Cue>,
    pub save: bool,                     // settings changed, for the front end
    pub face_after_ms: u64,
    pub minute_ms: u64,                 // 60_000; --fast makes it 1_000 (timers only)
    // private: gear, touched_ms, waking, pressed_on, last_local, last_chime_ms
}
impl App {
    pub fn new(settings: Settings, face_after_ms: u64, now_ms: u64) -> App;
    pub fn home_rows(&self) -> Vec<HomeRow>;
    pub fn handle(&mut self, ev: Event, now_ms: u64);
    pub fn tick(&mut self, now_ms: u64, local: Option<Local>);
    pub fn light(&self, now_ms: u64) -> Light;
    pub fn counting(&self) -> bool;     // timer exists and is not paused
}
```

Timer lengths are scaled by `minute_ms / 60_000` when started, so `--fast` shortens timers only.

- [ ] **Step 1: Failing tests** in `app.rs` (`fn app() -> App` = `App::new(Settings::default(), 60_000, 0)`; `click(&mut a, t)` = `Down` then `Click`/`Up` at `t`; `turn(&mut a, n, t)` sends `Turn(n * 2)` for `n` list steps):

```rust
#[test] fn home_opens_on_the_newest_recent_or_new_timer() {
    assert_eq!(app().home_rows(), [HomeRow::NewTimer, HomeRow::Alarms]);
    let a = App::new(Settings { recents: vec![600_000, 180_000], ..Default::default() }, 60_000, 0);
    assert_eq!(a.screen, Screen::Home { at: 0 });
    assert_eq!(a.home_rows()[..2], [HomeRow::Recent(600_000), HomeRow::Recent(180_000)]);
}
#[test] fn a_recent_starts_at_once_and_moves_to_the_front() { /* click on Recent(180_000): Running, timer length 180_000, recents [180_000, 600_000], save */ }
#[test] fn set_starts_from_the_last_length() { /* New timer → Set { ms: FIRST_MS }; with recents → Set { ms: recents[0] }; turn 2 detents → step(.., 2); click → Running */ }
#[test] fn set_hold_goes_back_home() { /* Hold then Up before LongHold on Set → Home */ }
#[test] fn turning_does_nothing_while_running() {}
#[test] fn click_pauses_and_resumes() {}
#[test] fn menu_restart_and_cancel() { /* Restart: full length again, counting. Cancel: timer None, Home */ }
#[test] fn menu_closes_itself_after_15_s() {}
#[test] fn timer_up_alerts_and_chimes_every_minute_until_dismissed() {
    // start 5 s; tick at 5_000 → alerts [(TimerUp, 5_000)], out has Chime;
    // ticks at 65_000 and 125_000 each add one Chime; click → alerts empty, timer None, Home.
}
#[test] fn long_hold_quits_from_every_screen() {}
```

- [ ] **Step 2: Run** `cargo test -p timer app`; expect failures.
- [ ] **Step 3: Implement the timer half.**
  - `handle`: Pomodoro's waking and pressed-on rules, list turning with `ListGear`, and `Tick`/`End` sounds.
  - `tick`:
    - a timer reaching zero pushes `TimerUp` and a `Cue::Chime`;
    - while an alert shows, chime again every 60 s of `now_ms` (real time, not `minute_ms`);
    - close the menu after 15 s.
  - Clicking the front alert dismisses it:
    - `TimerUp` clears the timer and goes Home;
    - an `Alarm` returns to the screen below.
  - Alarm screens and `local` are left for Task 4: Alarms on Home goes to `Screen::Alarms { at: 0 }`, but its handling can be a stub that only goes Back.
- [ ] **Step 4: Run**, expect pass.
- [ ] **Step 5: Commit** `timer: add the timer screens and recents`.

### Task 4: the state machine: alarms, the clock face and light

**Files:**

- Modify: `apps/timer/src/app.rs`

**Interfaces:** as Task 3. `tick(now_ms, local)` arms alarms: for each alarm `on`, when `local` is `Some` and `local.hour * 60 + local.minute == alarm.minute`, it pushes `Alert::Alarm { minute }` and sets `on = false` (`save = true`). Only a minute seen change in a tick can ring: the first `Some(local)` after `None`, or after the app starts, records the minute without ringing alarms in it. The clock face sets `face = true` after `face_after_ms` untouched, unless `counting()` or alerts show.

- [ ] **Step 1: Failing tests:**

```rust
fn at(h: u8, m: u8) -> Option<Local> { Some(Local { year: 2026, month: 12, day: 7, weekday: 1, hour: h, minute: m, second: 0 }) }
#[test] fn an_alarm_rings_in_its_minute_and_turns_off() {
    // alarms [12:30 on]; tick(.., at(12,29)), tick(.., at(12,30)) → alerts [Alarm{minute:750}], alarm off, save, Chime.
}
#[test] fn nothing_rings_until_the_clock_is_set() {
    // alarm 12:30 on; tick(.., None) many times; then tick(.., at(12,30)) as the first known time → no alert (minute only recorded);
    // tick(.., at(12,31)) → none; alarm still on.
}
#[test] fn alerts_queue_one_after_another() {
    // timer due at the same tick as alarm 12:30 → two alerts; click → one left; click → none, Home.
    // alarms 12:30 and (edited) 12:30: settings keep one, so one alert.
}
#[test] fn alarms_across_daylight_saving() {
    // spring forward: ticks at(1,59) then at(3,0) — alarm 2:30 does not ring, stays on.
    // fall back: at(1,29), at(1,30) rings, turns off; at(1,59), at(1,0) … at(1,30) again → no second alert.
}
#[test] fn alarm_list_add_edit_delete() {
    // Alarms: Add alarm → AlarmTime { index: None, field: Hour, hour: 7, minute: 0, pm: false };
    // turn hour +5 (12 wraps to 1 within 1..=12), click → Minute, turn +30, click → AmPm, turn → pm, click
    // → alarm {minute: 12*60+30, on: true}, back to Alarms; at 6 alarms the Add row is gone;
    // Alarm screen: On/Off toggles, Delete removes, Time edits keep `on`.
}
#[test] fn the_face_comes_after_screen_off_and_not_while_counting() {
    // App::new(.., face_after_ms: 30_000, ..): Home untouched 30_000 → face, light Dim.
    // counting timer untouched 10 min → no face, Normal. Paused → face after 30 s.
    // an alert shows → face false, Normal.
}
#[test] fn the_first_input_on_the_face_only_wakes() {
    // face; Turn → face false, screen unchanged, no Tick. Down+Click → face false, nothing else.
    // face; Down, hold 3 s → quit.
}
```

- [ ] **Step 2: Run**, expect failures.
- [ ] **Step 3: Implement** alarms, the AlarmTime editor (hour 1..=12 and minute 0..=59 wrap; AM/PM toggles; a hold goes back one field, or out from Hour), the face and `light`.
- [ ] **Step 4: Run** `cargo test -p timer`, expect pass.
- [ ] **Step 5: Commit** `timer: add alarms and the desk clock face`.

### Task 5: drawing

**Files:**

- Create: `apps/timer/src/draw.rs`

**Interfaces:**

- Produces: `pub fn draw(app: &App, local: Option<Local>, canvas: &mut Canvas, motion: &mut Motion, now_ms: u64)`.
- Consumes: `look::{drum, edge, exit_arc, exit_progress, status}`, `clock::{hm_12, date_short}`, `timer::fmt_len`.

What each screen shows is DESIGN.md's sketches:

- Home: the time, the next alarm on, and a drum.
- Set: the length, large.
- Running: time left rounded up to the second, an edge arc emptying, "of 10:00", and "Paused".
- Menu: a drum.
- Alerts: "Time's up" or "Alarm 12:30 PM", "over by 0:42", and "Click to dismiss".
- Alarms, Alarm and AlarmTime: drums and the field being set, highlighted in `EDIT`.
- Face: the time, `date_short`, and the next alarm or "Paused · 3:12 left".

`--:--` when `local` is `None`. `mask_round` last, and the exit arc on top while held.

- [ ] **Step 1: Failing test:** `draws_every_screen` builds an `App` in every `Screen` and with an alert and with the face, draws each, and asserts some pixels lit (`lit(&canvas) > 0`), as `crates/launcher/src/render.rs`'s test does.
- [ ] **Step 2: Run**, expect failure.
- [ ] **Step 3: Implement** `draw.rs`, after Pomodoro's.
- [ ] **Step 4: Run**, expect pass.
- [ ] **Step 5: Commit** `timer: draw the screens and the clock face`.

### Task 6: front ends, package and notes

**Files:**

- Create: `apps/timer/src/main.rs`, `apps/timer/package/app.json`, `apps/timer/icon.svg`, `apps/timer/package/icon.png`, `apps/timer/README.md`
- Modify: root `README.md` (status row), `apps/timer/DESIGN.md` ("Not built yet." → built)

**Interfaces:**

- Consumes: everything above; `nest_ui::env::{screen_off_from_env, zone_from_env}`, `nest_ui::clock::{is_set, Zone}`.

#### What to build

- **`main.rs`:** Pomodoro's `Front`/`Runner` shape. Each round:
  - reads `SystemTime::now()` into `utc_s`;
  - computes `local = is_set(utc_s).then(|| zone.local(utc_s))`;
  - calls `tick(now_ms, local)` and redraws when the shown second or minute changes.
- **`face_after_ms`:** `screen_off_from_env().unwrap_or(60) * 1000`.
- **Unit backlight:**
  - `Normal` is the launcher's level;
  - `Dim` is `0.10_f32.min(normal)`;
  - it never sets 0.
- **Simulator:**
  - `--fast` sets `minute_ms = 1_000`.
  - The terminal prints `light:` and `chime:` as Pomodoro's does.
  - The env is read the same way, so `TZ=CST6CDT,M3.2.0,M11.1.0 NEST_SCREEN_OFF=30 cargo run -p timer` works.
- **`app.json`:** as in DESIGN.md.
- **Icon:** a flat stopwatch, drawn by hand in SVG and rendered to a 256x256 transparent PNG, e.g. with Chromium headless via Playwright.
- **`README.md`:** like Pomodoro's README: browser, unit build, pack and install, and the items still to try on the unit.

#### Steps

- [ ] **Step 1: Failing test** in `main.rs`: `a_long_hold_quits_from_the_face`. Drive `Front` with no input past `face_after_ms` and see the face. Then `Down`, a tick at +3 s, and assert `quit`.
- [ ] **Step 2: Implement**, then run the full gate:
  - `cargo test --workspace --locked`
  - clippy
  - pre-commit
  - `cargo build --profile thermostat --target armv7-unknown-linux-musleabihf -p timer` (the target as in Pomodoro's README)
- [ ] **Step 3: Try it in the browser.** Run `cargo run -p timer -- --fast` and open `http://127.0.0.1:8480`, then:
  - start a recent;
  - pause it;
  - let it end and dismiss it;
  - add an alarm for the next minute and see it ring;
  - leave it until the face shows "light: Dim".
- [ ] **Step 4: Pack.** `nest-app pack apps/timer/package --program target/armv7-unknown-linux-musleabihf/thermostat/timer -o target/timer-0.1.0.nestapp` succeeds.
- [ ] **Step 5: Commit** `timer: add the front ends, package and readme`.

### Task 7: on the unit (Erik, from his PC)

Report separately from host tests (AGENTS.md); go through APPS.md's "Before calling an app done".

- [ ] Install, open, check:
  - the time and zone match the room's clock;
  - a 0:30 timer ends with the chime;
  - an alarm a minute ahead rings;
  - idle, it dims to the face and stays on;
  - the first touch only wakes it.
- [ ] Leave it running an hour: the face stays readable, and no step of the backlight is visible.
- [ ] Hold to exit returns to the launcher, whose own screen-off applies again.

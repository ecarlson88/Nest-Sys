# Pomodoro Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A focus timer app for the gen 3's launcher, with presets 25/5 and 50/10, packed as `pomodoro-0.1.0.nestapp`.

**Architecture:** A crate `crates/pomodoro` built on `nest-ui`, shaped like `crates/nest-ui/examples/hello.rs`. A pure state machine (`app.rs`, using `timer.rs`) takes input events and the time as arguments, and says what to show, what to play and how bright the screen should be. `draw.rs` paints it, `chime.rs` paces the chime's notes, `settings.rs` keeps the last preset. `main.rs` drives the state machine from the browser simulator, or from the unit's ring, screen, backlight and piezo.

**Tech Stack:** Rust 2021; `nest-ui` (path); `serde_json` 1; `tempfile` 3 (tests). Both are already in `Cargo.lock`.

**Spec:** [`apps/pomodoro/DESIGN.md`](DESIGN.md), and [`tools/launcher/APPS.md`](../../tools/launcher/APPS.md) for the rules every app keeps.

## Global Constraints

- Branch `feature/app-pomodoro`. It touches only `crates/pomodoro`, `tools/pomodoro`, and `Cargo.toml` and `Cargo.lock` for the crate. Nothing in `crates/nest-ui`, `crates/launcher` or `tools/launcher` changes.
- Presets: 25 min focus / 5 min break, and 50 / 10. Labels `"25 / 5"` and `"50 / 10"`. Default 25/5.
- App id `pomodoro`, name `"Pomodoro"`, version `0.1.0`, exec `bin/pomodoro`, devices `["diamond3"]`.
- Exit: the exit arc (`look::exit_arc`) from the hold (0.7 s); at the long hold (3 s) the app quits with status 0, on every screen. "Hold to exit" is shown on every screen.
- Phases never start on their own. Turning the ring never changes a running timer.
- Timing only from the `now_ms` passed in (`Instant` in `main.rs`), never the wall clock.
- Brightness: dim at about 10 % after 15 s untouched while running. Off after 60 s untouched on Pick or when paused. Normal is the level the backlight had when the app started.
- Chime: up to 5 times, 60 s apart, from the moment a phase ends.
- Settings: `settings.json` in `NEST_APP_DIR`, last preset only, written as `settings.json.new` + `sync_all` + rename.
- Unit build: static `armv7-unknown-linux-musleabihf`, profile `thermostat`.
- Style: rustfmt; `cargo clippy -p pomodoro --all-targets -- -D warnings`. Commit subjects `pomodoro: ...` for code and `docs: ...` for docs only, lowercase (AGENTS.md).

## Review Focus

1. **A wake press that becomes a hold.** The screen is dim. Holding the click 3 s must still exit, and releasing between 0.7 and 3 s must open the menu, both without a second press. Test `waking_press_still_holds` in Task 4.
2. **A phase ending under the menu.** It must close the menu and show Phase over, and chime. Test `phase_end_closes_the_menu` in Task 3.
3. **Pausing near zero, then resuming.** The time left must not jump or go negative, and the end must still fire exactly once. Test `pause_at_the_last_second_then_resume` in Task 1.
4. **A broken or half-written `settings.json`.** Garbage, an unknown preset, or a leftover `.new` from a power cut must start at 25/5 or the last good preset, never crash. Tests in Task 2.
5. **Leaving the unit untouched for an hour on Phase over.** Exactly 5 chimes, then dim, then nothing more. Test `chimes_five_times_then_dims` in Task 4.

---

### Task 1: Crate, presets and the countdown

**Files:**

- Modify: `Cargo.toml` (add `"crates/pomodoro"` to `members`)
- Create: `crates/pomodoro/Cargo.toml`
- Create: `crates/pomodoro/src/lib.rs`
- Create: `crates/pomodoro/src/timer.rs`
- Create: `crates/pomodoro/src/main.rs` (placeholder `fn main() {}` until Task 6)

**Interfaces:**

- Produces, in `pomodoro::timer`:
  - `pub const MINUTE_MS: u64 = 60_000;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Preset { Short, Long }`, with:
    - `pub const ALL: [Preset; 2]` (`[Short, Long]`)
    - `fn minutes(self, phase: Phase) -> u64` (25/5, 50/10)
    - `fn label(self) -> &'static str` (`"25 / 5"`, `"50 / 10"`)
    - `fn key(self) -> &'static str` (`"25/5"`, `"50/10"`)
    - `fn from_key(&str) -> Option<Preset>`
    - `fn index(self) -> usize`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Phase { Focus, Break }`, with `fn next(self) -> Phase`.
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Countdown`, with:
    - `fn start(length_ms: u64, now_ms: u64) -> Countdown`
    - `fn pause(&mut self, now_ms: u64)`
    - `fn resume(&mut self, now_ms: u64)`
    - `fn is_paused(&self) -> bool`
    - `fn left_ms(&self, now_ms: u64) -> u64`
    - `fn is_done(&self, now_ms: u64) -> bool`
    - `fn fraction_left(&self, now_ms: u64) -> f32`
  - `pub fn mmss(ms: u64) -> String`: minutes and seconds, the seconds rounded up.
- `crates/pomodoro/Cargo.toml`: package `pomodoro`, `edition.workspace = true`. A `[lib]` and a `[[bin]] name = "pomodoro"`. Dependencies `nest-ui = { path = "../nest-ui" }` and `serde_json = "1"`; dev-dependency `tempfile = "3"`.

- [ ] **Step 1: Write the failing tests** in `timer.rs`:

```rust
#[test]
fn presets_are_25_5_and_50_10() {
    assert_eq!((Preset::Short.minutes(Phase::Focus), Preset::Short.minutes(Phase::Break)), (25, 5));
    assert_eq!((Preset::Long.minutes(Phase::Focus), Preset::Long.minutes(Phase::Break)), (50, 10));
    assert_eq!(Preset::from_key("50/10"), Some(Preset::Long));
    assert_eq!(Preset::from_key("nonsense"), None);
}

#[test]
fn counts_down_and_pauses() {
    let mut c = Countdown::start(10_000, 1_000);
    assert_eq!(c.left_ms(4_000), 7_000);
    c.pause(4_000);
    assert_eq!(c.left_ms(60_000), 7_000);
    c.resume(60_000);
    assert_eq!(c.left_ms(61_000), 6_000);
    assert!(c.is_done(67_000) && c.left_ms(90_000) == 0);
}

#[test]
fn pause_at_the_last_second_then_resume() {
    let mut c = Countdown::start(5_000, 0);
    c.pause(4_999);
    assert!(!c.is_done(100_000));
    c.resume(100_000);
    assert_eq!(c.left_ms(100_000), 1);
    assert!(c.is_done(100_001));
}

#[test]
fn shows_minutes_and_seconds_rounded_up() {
    assert_eq!(mmss(25 * MINUTE_MS), "25:00");
    assert_eq!(mmss(59_001), "1:00");
    assert_eq!(mmss(59_000), "0:59");
    assert_eq!(mmss(0), "0:00");
}
```

- [ ] **Step 2: Run the tests and check they fail**

Run: `cargo test -p pomodoro timer`
Expected: compile errors (nothing is defined yet).

- [ ] **Step 3: Implement the crate and `timer.rs` to the interfaces above.** `Countdown` keeps its length, the time used before the last resume, and when it last resumed (`None` while paused).

- [ ] **Step 4: Run the tests and check they pass**

Run: `cargo test -p pomodoro timer && cargo clippy -p pomodoro --all-targets -- -D warnings`
Expected: 4 passed, no warnings.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/pomodoro
git commit -m "pomodoro: add the crate, its presets and the countdown"
```

### Task 2: The settings file

**Files:**

- Create: `crates/pomodoro/src/settings.rs`

**Interfaces:**

- Consumes: `Preset::{key, from_key}`.
- Produces, in `pomodoro::settings`:
  - `pub fn load(dir: &Path) -> Preset`: `Preset::Short` when the file is missing or unusable.
  - `pub fn save(dir: &Path, preset: Preset) -> std::io::Result<()>`
- The file is `dir/settings.json`, holding `{"preset": "25/5"}`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn missing_or_broken_means_25_5() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(load(d.path()), Preset::Short);
    for junk in ["", "{", "[]", r#"{"preset": 7}"#, r#"{"preset": "90/30"}"#] {
        std::fs::write(d.path().join("settings.json"), junk).unwrap();
        assert_eq!(load(d.path()), Preset::Short, "{junk:?}");
    }
}

#[test]
fn keeps_the_last_preset() {
    let d = tempfile::tempdir().unwrap();
    save(d.path(), Preset::Long).unwrap();
    assert_eq!(load(d.path()), Preset::Long);
    assert!(!d.path().join("settings.json.new").exists());
}

#[test]
fn a_half_written_new_file_is_ignored_and_replaced() {
    let d = tempfile::tempdir().unwrap();
    save(d.path(), Preset::Long).unwrap();
    std::fs::write(d.path().join("settings.json.new"), "{\"pre").unwrap();
    assert_eq!(load(d.path()), Preset::Long);
    save(d.path(), Preset::Short).unwrap();
    assert_eq!(load(d.path()), Preset::Short);
}
```

- [ ] **Step 2: Run and check they fail**

Run: `cargo test -p pomodoro settings`
Expected: compile errors.

- [ ] **Step 3: Implement `load` and `save`.** `save` writes `settings.json.new`, calls `sync_all` on it, then renames it over `settings.json`. It also reads at most 4 KiB, so a huge file can't use up memory.

- [ ] **Step 4: Run and check they pass**

Run: `cargo test -p pomodoro settings`
Expected: 3 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/pomodoro/src/settings.rs crates/pomodoro/src/lib.rs
git commit -m "pomodoro: keep the last preset in the app's folder"
```

### Task 3: The app's screens, controls and rounds

**Files:**

- Create: `crates/pomodoro/src/app.rs`

**Interfaces:**

- Consumes: Task 1's `Preset`, `Phase`, `Countdown`, `MINUTE_MS`; `nest_ui::input::{Event, ListGear}`; `nest_ui::Sound`.
- Produces, in `pomodoro::app`:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Screen { Pick { at: usize }, Running, Menu { at: usize }, Over }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum MenuItem { Resume, Skip, Restart, ChangePreset }`, with `fn label(self, phase: Phase) -> &'static str`. The labels are `"Resume"`, `"Skip to break"` (in a break `"Skip break"`), `"Restart"` and `"Change preset"`.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Cue { Sound(Sound), Chime }`
  - `pub struct App`, with these public fields:
    - `screen: Screen`
    - `preset: Preset`
    - `phase: Phase`
    - `countdown: Option<Countdown>`
    - `rounds_done: u32`
    - `held_ms: Option<u64>`
    - `quit: bool`
    - `out: Vec<Cue>`
    - `save: Option<Preset>`
    - `minute_ms: u64`
  - Methods on `App`:
    - `pub fn new(preset: Preset, now_ms: u64) -> App`: starts on `Pick { at: preset.index() }`, with `minute_ms = MINUTE_MS`.
    - `pub fn handle(&mut self, ev: Event, now_ms: u64)`
    - `pub fn tick(&mut self, now_ms: u64)`
    - `pub const MENU: [MenuItem; 4]`
    - `pub fn round(&self) -> u32` (`rounds_done + 1`)
- Rules, as DESIGN.md "Screens and controls" sets them:
  - **Turning:** on Pick and Menu, the ring moves `at` through `ListGear`, clamped at the ends, with `Cue::Sound(Tick)` per step or `Cue::Sound(End)` against an end. On Running and Over, turning does nothing and plays nothing.
  - **Clicking:**
    - Pick: start a focus block with the preset at `at`, and set `save` when that preset differs from `self.preset`.
    - Running: pause or resume.
    - Menu: carry out the item.
    - Over: start the phase shown.
  - **Holding:** `Hold` sets `held_ms`. `Up` with `held_ms` set opens the menu at 0 from Running, goes back to Running from Menu, and does nothing on Pick or Over. `LongHold` sets `quit`.
  - **Menu items:**
    - Resume: back to Running, unpausing if paused.
    - Skip: start the next phase now, without counting a round.
    - Restart: this phase again from its full length, running.
    - ChangePreset: go to `Pick { at: preset.index() }` and drop the countdown.
  - **`tick` at zero, on Running or Menu:** a focus block adds to `rounds_done`. Then `phase` moves on, `countdown` becomes `None`, the screen becomes `Over`, and `Cue::Chime` is pushed.
  - Phase lengths are `preset.minutes(phase) * minute_ms`.

- [ ] **Step 1: Write the failing tests.** `App::new(Preset::Short, 0)` with a helper `click(app, t)` that sends `Event::Down`, `Event::Up` and `Event::Click` at `t`.

```rust
#[test]
fn picks_a_preset_and_runs_focus_then_waits_for_the_break() {
    let mut a = App::new(Preset::Short, 0);
    a.handle(Event::Turn(2), 0);
    assert_eq!(a.screen, Screen::Pick { at: 1 });
    click(&mut a, 0);
    assert_eq!((a.screen, a.preset, a.phase, a.save), (Screen::Running, Preset::Long, Phase::Focus, Some(Preset::Long)));
    a.tick(50 * MINUTE_MS);
    assert_eq!((a.screen, a.phase, a.rounds_done), (Screen::Over, Phase::Break, 1));
    assert!(a.out.contains(&Cue::Chime));
    // At 51 min, still inside Task 4's bright window, so the click acts.
    a.tick(51 * MINUTE_MS);
    assert_eq!(a.screen, Screen::Over, "a break never starts by itself");
    click(&mut a, 51 * MINUTE_MS);
    assert_eq!((a.screen, a.phase), (Screen::Running, Phase::Break));
}

#[test]
fn turning_does_nothing_while_running() { /* start 25/5; Turn(10); left_ms and screen unchanged; out has no Sound */ }

#[test]
fn click_pauses_and_resumes() { /* click at 1 min; tick to 30 min: not Over; click; tick to 54 min: Over */ }

#[test]
fn hold_released_opens_the_menu_and_long_hold_quits() {
    // Running: Down, Hold at +0.7 s, Up at +1 s -> Screen::Menu { at: 0 }, quit false.
    // Then Down, Hold, LongHold -> quit true. Also from Pick, Menu and Over: LongHold sets quit.
}

#[test]
fn skip_does_not_count_a_round() { /* Menu -> turn to Skip -> click: phase Break, Running, rounds_done 0 */ }

#[test]
fn restart_and_change_preset() { /* Restart: left_ms back to full; ChangePreset: Screen::Pick { at: 0 }, countdown None */ }

#[test]
fn phase_end_closes_the_menu() {
    // Start 25/5, open the menu at 24:50 and keep turning in it; tick(25 min) -> Screen::Over with Cue::Chime.
}
```

Write out the bodies sketched in comments with these exact assertions.

- [ ] **Step 2: Run and check they fail**

Run: `cargo test -p pomodoro app`
Expected: compile errors.

- [ ] **Step 3: Implement `App` to the interfaces and rules above.**

- [ ] **Step 4: Run and check they pass**

Run: `cargo test -p pomodoro app && cargo clippy -p pomodoro --all-targets -- -D warnings`
Expected: 7 passed, no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/pomodoro/src/app.rs crates/pomodoro/src/lib.rs
git commit -m "pomodoro: add the screens, controls and rounds"
```

### Task 4: Brightness, wake-only input, menu timeout and chime repeats

**Files:**

- Modify: `crates/pomodoro/src/app.rs`

**Interfaces:**

- Consumes: Task 3's `App`.
- Produces, in `pomodoro::app`:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Light { Off, Dim, Normal }`
  - `pub fn light(&self, now_ms: u64) -> Light` on `App`.
  - Constants:
    - `DIM_AFTER_MS = 15_000`
    - `OFF_AFTER_MS = 60_000`
    - `MENU_CLOSE_MS = 15_000`
    - `CHIME_EVERY_MS = 60_000`
    - `CHIMES = 5`
- Rules (DESIGN.md "Screen brightness" and "Phase over"):
  - **What counts as touched:** every event passed to `handle` counts.
  - **Brightness by screen:**
    - Running (menu open or not, and not paused): Normal when touched in the last 15 s, otherwise Dim.
    - Pick, or paused: Normal when touched in the last 60 s, otherwise Off.
    - Over: Normal until 15 s after the last chime is due, that is `(CHIMES - 1) * CHIME_EVERY_MS + DIM_AFTER_MS` after the phase ended, or when touched in the last 15 s. Otherwise Dim.
  - **Wake-only input:** when `light` is not Normal as an event arrives, a `Turn` does nothing. A `Down` marks the press as waking, and that press's `Click` does nothing. Its `Hold`, `Up` after a hold, and `LongHold` act as usual.
  - **Menu timeout:** the menu goes back to Running after 15 s untouched (in `tick`).
  - **Chime repeats:** `tick` pushes `Cue::Chime` at the end of the phase, then every 60 s, 5 in all, while still on Over.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn dims_while_running_and_goes_off_when_idle() {
    let mut a = App::new(Preset::Short, 0);
    assert_eq!(a.light(59_000), Light::Normal);
    assert_eq!(a.light(60_000), Light::Off);
    click(&mut a, 60_000); // only wakes
    assert_eq!(a.screen, Screen::Pick { at: 0 });
    click(&mut a, 61_000);
    assert_eq!(a.screen, Screen::Running);
    assert_eq!(a.light(61_000 + 14_999), Light::Normal);
    assert_eq!(a.light(61_000 + 15_000), Light::Dim);
}

#[test]
fn first_click_on_a_dim_timer_only_wakes() { /* running, dim at +15 s; click: not paused; click again: paused */ }

#[test]
fn waking_press_still_holds() {
    // Running and dim. Down, Hold, Up -> Menu. Again dim: Down, Hold, LongHold -> quit.
}

#[test]
fn menu_closes_after_15_s_untouched() { /* open menu at t; tick(t + 14_999): Menu; tick(t + 15_000): Running */ }

#[test]
fn chimes_five_times_then_dims() {
    // End a phase at T; tick every second until T + 60 min.
    // Count Cue::Chime: exactly 5, at T, T+1m, ..., T+4m.
    // light(T + 4 min + 14_999) == Normal; light(T + 4 min + 15_000) == Dim; screen still Over.
}
```

- [ ] **Step 2: Run and check they fail**

Run: `cargo test -p pomodoro app`
Expected: the 5 new tests fail or don't compile; Task 3's still pass.

- [ ] **Step 3: Implement `light`, the wake rule in `handle`, and the menu timeout and chime repeats in `tick`.**

- [ ] **Step 4: Run and check they pass**

Run: `cargo test -p pomodoro && cargo clippy -p pomodoro --all-targets -- -D warnings`
Expected: all passed, no warnings.

- [ ] **Step 5: Commit**

```bash
git add crates/pomodoro/src/app.rs
git commit -m "pomodoro: dim, wake, close the menu and repeat the chime"
```

### Task 5: Drawing, and pacing the chime

**Files:**

- Create: `crates/pomodoro/src/draw.rs`
- Create: `crates/pomodoro/src/chime.rs`

**Interfaces:**

- Consumes: `App`, `Screen`, `MenuItem`, `mmss`; from `nest_ui::look`:
  - `drum(canvas, rows, pos, pill, rgb)`
  - `edge(canvas, fraction, rgb, knob)`
  - `exit_arc(canvas, progress, text)`
  - `exit_progress(held_ms, now_ms)`
  - `Motion::{start, drum}`
  - the constants `BG`, `FG`, `DIM`, `DIM2`, `ACCENT`, `C`
- Produces:
  - `pomodoro::draw::draw(app: &App, canvas: &mut Canvas, motion: &mut Motion, now_ms: u64)`
  - `pub const FOCUS: u32 = 0xe8452c;`
  - `pub const BREAK: u32 = 0x3fa34d;`
  - `pomodoro::chime`:
    - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Note { pub hz: i32, pub ms: u64 }`
    - `pub const NOTES: [Note; 3]` (2000, 2500 and 3000 Hz, 150 ms each; to be tuned by ear on the unit)
    - `pub const GAP_MS: u64 = 60;`
    - `#[derive(Default)] pub struct Chimer`, with `fn start(&mut self, now_ms: u64)`, `fn due(&mut self, now_ms: u64) -> Option<Note>` and `fn busy(&self) -> bool`
- What each screen shows (DESIGN.md):
  - **Pick:** a drum of the preset labels.
  - **Running:**
    - the time left, 110 px bold, at the centre
    - `"Focus · round N"` or `"Break"` below it
    - `edge(fraction_left)` in `FOCUS` or `BREAK`, or in `DIM2` with `"Paused"` while paused
  - **Menu:** a drum of `App::MENU` labels.
  - **Over:**
    - the next phase's name
    - its full length as `mmss`
    - `"Click to start"`
  - **Everywhere:**
    - `"Hold to exit"` at the bottom, except while held, when `exit_arc(exit_progress(held_ms, now), "Keep holding to exit")` takes its place
    - `mask_round()` last

- [ ] **Step 1: Write the failing tests**

```rust
// chime.rs
#[test]
fn plays_each_note_once_the_last_has_sounded() {
    let mut c = Chimer::default();
    c.start(0);
    assert_eq!(c.due(0), Some(NOTES[0]));
    assert_eq!(c.due(209), None);
    assert_eq!(c.due(210), Some(NOTES[1]));
    assert_eq!(c.due(420), Some(NOTES[2]));
    assert_eq!(c.due(10_000), None);
    assert!(!c.busy());
}

// draw.rs
#[test]
fn every_screen_draws_with_hold_to_exit() {
    // For Pick, Running, Running paused, Menu and Over: draw() without panic;
    // pixel (240, 240) area not all BG (something is in the middle);
    // the corner (0, 0) is BG (mask_round ran).
}

#[test]
fn a_hold_draws_the_exit_arc() {
    // held_ms = Some(0), draw at now 1_000: the pixel at (C, C - EDGE_R - 8) is look::RED.
}
```

- [ ] **Step 2: Run and check they fail**

Run: `cargo test -p pomodoro draw chime`
Expected: compile errors.

- [ ] **Step 3: Implement `chime.rs` and `draw.rs`.**

- [ ] **Step 4: Run and check they pass**

Run: `cargo test -p pomodoro && cargo clippy -p pomodoro --all-targets -- -D warnings`
Expected: all passed.

- [ ] **Step 5: Commit**

```bash
git add crates/pomodoro/src/draw.rs crates/pomodoro/src/chime.rs crates/pomodoro/src/lib.rs
git commit -m "pomodoro: draw the screens and pace the chime"
```

### Task 6: The program: simulator and unit

**Files:**

- Modify: `crates/pomodoro/src/main.rs`

**Interfaces:**

- Consumes: everything above; `nest_ui::input::{Button, Input}`; `nest_ui::sim::Server`.
- On Linux it also uses these from `nest_ui::device`:
  - `stop_flag`
  - `Framebuffer`
  - `Console`
  - `Inputs`
  - `Backlight`
  - `Beeper`
  - `Tone`
  - `Tones`
- Produces:
  - `struct Front { app: App, button: Button }`, with `fn step(&mut self, inputs: Vec<Input>, now_ms: u64) -> bool`. As in `hello.rs`, it turns inputs and holds into events, calls `app.tick`, and returns true when there is something new to draw.
- **Shared rules for both runners:**
  - Redraw when `step` returns true, while `motion.moving`, while held, or when the shown seconds change. Never redraw while `light` is Off.
  - Settings are loaded at start; `app.save` is written and cleared each round.
  - `Cue::Chime` starts the `Chimer`. Each round, `chimer.due(now)` is played.
  - `Cue::Sound` plays through `Tones::default()`.
- **Unit**, when `NEST_APP_DIR` is set (Linux):
  - The loop is `hello.rs`'s.
  - Wait 8 ms while held or while the chimer is busy, otherwise 30 ms.
  - Normal brightness is read once at start, before `Backlight::open`. It is the fraction `brightness / max_brightness` of the first folder in `/sys/class/backlight` (sorted, as `Backlight::open` picks it). Use 0.7 when it can't be read.
  - The levels are Normal = that fraction, Dim = `min(0.10, normal)` and Off = 0. Call `set` only when the light changes.
  - SIGTERM ends the loop; it then calls `fb.keep_shown()` and exits 0.
  - Log only changes, never per frame: start, the preset saved, a failed save, and stopping.
- **Simulator**, otherwise:
  - It serves `127.0.0.1:8480`, as `hello` does.
  - Settings live in `std::env::temp_dir().join("pomodoro-sim")`.
  - `--fast` sets `app.minute_ms = 1_000`, so a minute lasts a second.
  - It prints the light whenever it changes.

- [ ] **Step 1: Write the failing test** (in `main.rs`, as `hello.rs` has):

```rust
#[test]
fn a_long_hold_quits_from_a_running_timer() {
    let mut f = Front { app: App::new(Preset::Short, 0), button: Button::default() };
    f.step(vec![Input::Down, Input::Up], 0);
    assert_eq!(f.app.screen, Screen::Running);
    f.step(vec![Input::Down], 1_000);
    f.step(vec![], 1_700);
    f.step(vec![], 4_000);
    assert!(f.app.quit);
}
```

- [ ] **Step 2: Run and check it fails**

Run: `cargo test -p pomodoro --bin pomodoro`
Expected: compile errors.

- [ ] **Step 3: Implement `main.rs` to the interfaces and rules above.**

- [ ] **Step 4: Run the tests, then try it in the simulator**

Run: `cargo test -p pomodoro && cargo clippy -p pomodoro --all-targets -- -D warnings`
Expected: all passed.

Run: `cargo run -p pomodoro -- --fast`, then use Playwright against `http://127.0.0.1:8480`. Turn with the mouse wheel and click with Space. Take a screenshot (deviceScaleFactor 1) of each screen: Pick, Running, Paused, Menu, Over, and a hold in progress. Then let a 25 s focus run out.
Expected: each screen as DESIGN.md sketches it, `Over` after 25 s, and the light printed going Normal, then Dim after 15 s untouched.

- [ ] **Step 5: Commit**

```bash
git add crates/pomodoro/src/main.rs
git commit -m "pomodoro: run in the simulator and on the unit"
```

### Task 7: The package and its notes

**Files:**

- Create: `tools/pomodoro/app/app.json`
- Create: `tools/pomodoro/app/icon.png` (made from `tools/pomodoro/icon.svg`)
- Create: `tools/pomodoro/README.md`

**Interfaces:**

- Consumes: the `pomodoro` program; `nest-app` (`cargo run -p launcher --bin nest-app --`).
- Produces: `tools/pomodoro/app/` as the FOLDER `nest-app pack` takes, holding only `app.json` and `icon.png`.

- [ ] **Step 1: Write `app.json` exactly:**

```json
{ "id": "pomodoro", "name": "Pomodoro", "version": "0.1.0", "exec": "bin/pomodoro", "devices": ["diamond3"] }
```

- [ ] **Step 2: Make the icon and check it**

Run: `convert -background none -density 192 tools/pomodoro/icon.svg -resize 256x256 tools/pomodoro/app/icon.png && file tools/pomodoro/app/icon.png`
Expected: `PNG image data, 256 x 256, 8-bit/color RGBA`. Look at it once (Read the PNG): the tomato, on a transparent background.

- [ ] **Step 3: Build for the unit**

Run:

```sh
rustup target add armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
cargo build --profile thermostat --target armv7-unknown-linux-musleabihf -p pomodoro
file target/armv7-unknown-linux-musleabihf/thermostat/pomodoro
```

Expected: `ELF 32-bit LSB executable, ARM, EABI5 ..., statically linked`.

- [ ] **Step 4: Pack, unsigned (APPS.md: "Pack unsigned for now")**

Run: `cargo run -p launcher --bin nest-app -- pack tools/pomodoro/app --program target/armv7-unknown-linux-musleabihf/thermostat/pomodoro -o target/pomodoro-0.1.0.nestapp && tar tzf target/pomodoro-0.1.0.nestapp`
Expected: it lists `manifest.json`, `app.json`, `bin/pomodoro` and `icon.png`. The package stays in `target/` and isn't committed.

- [ ] **Step 5: Write `tools/pomodoro/README.md`.** It covers:
  - trying it in the browser (`--fast` included)
  - Steps 3 and 4 above
  - installing from Erik's PC with `nest-app install <unit> target/pomodoro-0.1.0.nestapp`, with APPS.md's SSH options
  - the checks still to do on the unit: APPS.md's "Before calling an app done" list, plus tuning the chime's notes and the dim level by eye and ear

- [ ] **Step 6: Run the formatters on what changed**

Run: `npx -y prettier@3.10.1 --check tools/pomodoro && npx -y markdownlint-cli2 "tools/pomodoro/**/*.md" && cargo fmt -p pomodoro --check`
Expected: no changes needed, 0 issues.

- [ ] **Step 7: Commit**

```bash
git add tools/pomodoro/app/app.json tools/pomodoro/app/icon.png tools/pomodoro/README.md
git commit -m "docs: add the pomodoro package folder, icon and notes"
```

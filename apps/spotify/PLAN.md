# Spotify M1: Crate and State Machine, Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The `spotify` crate on `main`: a tested state machine for every screen and rule of the app, and a program that runs it in the browser simulator with placeholder drawing. No real drawing (M2), no network (M3), no sign-in (M4).

**Architecture:** Shaped like `apps/pomodoro`. Pure modules take input events, `now_ms` and network replies as arguments and say what to show, what to send and how bright the screen is: `player.rs` (what Spotify says is playing), `net.rs` (the messages to and from the network thread, types only), `poll.rs` (when to poll), `volume.rs` (the volume throttle), `screen_off.rs` (the launcher's setting) and `app.rs` (the screens). `draw.rs` is a placeholder; `main.rs` drives it in the simulator, with canned replies standing in for the network.

**Tech Stack:** Rust 2021; `nest-ui` (path); `serde_json` 1; `tempfile` 3 (tests). All already in `Cargo.lock`.

**Spec:** issue #1 and its work-plan comment (decisions of 2026-12-03 under "Decided"); `tools/launcher/APPS.md` for the rules every app keeps. Task 1 copies the design into `apps/spotify/DESIGN.md`.

## Global Constraints

- The pull request touches only `apps/spotify/`, `Cargo.toml` (members), `Cargo.lock`, and one row in the root `README.md`'s status table. Nothing in `crates/` changes in M1.
- Commit subjects `spotify: ...`, lowercase, 72 columns (AGENTS.md).
- Time only from the `now_ms` passed in (`Instant` in `main.rs`), never the wall clock.
- Every `Request` the app sends gets exactly one `Reply` with the same `id` (the network thread's promise, M3). The app never has two polls in flight.
- Poll every 5 s with the screen on, 30 s with it off, at once on waking, at once after every command's reply, and 1 s after the track should end. On 429, nothing is sent until `Retry-After` has passed (capped at 1 hour, my call, so a bad header cannot wedge the app).
- Volume: 1 % per detent, 0 to 100; sent at most every 250 ms, and the last value always sent.
- Screen off after the launcher's `screen_off` from `/media/data/launcher/state.json` (seconds, or `"never"`; missing or unreadable is 60 s). No dim stage. The first input after the screen is off only wakes it.
- Hold (0.7 s) shows the exit arc; release before 3 s opens the menu (or goes back from it); 3 s quits with status 0. On every screen.
- Problem messages, exactly: Offline "Can't reach Spotify. Check Wi-Fi."; RateLimited "Spotify asked us to slow down. Trying again soon."; Premium "Spotify Premium is needed to control playback."; Server "Spotify isn't responding. Trying again."; sign-in expired "Sign in to Spotify again".
- Style: rustfmt; `cargo clippy -p spotify --all-targets -- -D warnings`.

## Calls made in this plan (check these)

- **Control order:** the ring steps Volume → Previous → Play/Pause → Next, clockwise forward (left to right across the screen), and stops at the ends with `End`. It starts on Play/Pause.
- **Greyed volume** (`supports_volume` false) is skipped by the ring rather than selectable.
- **Previous and Next** change nothing on screen until the poll that follows; only Play/Pause is shown at once.
- **The menu** (hold, then release) has two items, "Sign in again" and "Back", and closes itself after 15 s untouched, as pomodoro's does.

## Review Focus

1. **A poll that left before a click and answers after it.** Click pause while a poll is in flight; the poll's "playing" reply must not undo the pause on screen. Test `stale_poll_does_not_undo_a_click` in Task 6.
2. **The device changes under volume mode.** The active device stops supporting volume, or playback stops, while the user is turning the volume. The app must leave volume mode, not send volume. Test `volume_mode_ends_when_the_device_loses_volume` in Task 7.
3. **Progress past the end, or no duration.** A paused track, a duration of 0, or a stale reply far past the end must neither count past the duration nor schedule a poll in the past over and over. Tests in Tasks 2 and 4.
4. **A strange `Retry-After`.** 0, or days. 0 still waits one regular poll; days wait 1 hour. Test `retry_after_is_kept_within_bounds` in Task 4.
5. **The launcher's file missing, garbled, or half-written by a power cut.** Must give 60 s, never a crash. Tests in Task 3.

---

### Task 1: The crate, its design notes, and a program that starts

**Files:**

- Create: `apps/spotify/Cargo.toml`, `apps/spotify/src/lib.rs`, `apps/spotify/src/main.rs`, `apps/spotify/DESIGN.md`, `apps/spotify/README.md`
- Modify: `Cargo.toml` (add `"apps/spotify"` to `members`, keeping the list sorted), `Cargo.lock`, `README.md` (status table row)

**Interfaces:**

- Produces: package `spotify`, lib `spotify`, bin `spotify` (`src/main.rs`), dependencies as `apps/pomodoro/Cargo.toml`, description `"A remote for Spotify on the Nest launcher: play, pause, skip and volume for the active device"`.

- [ ] **Step 1:** Create the crate as pomodoro's (lib + bin), with `main.rs` printing nothing and exiting 0 for now, and `lib.rs` with a module doc pointing at `DESIGN.md`.
- [ ] **Step 2:** Write `DESIGN.md`: issue #1's body, then the "Decided" section of the work plan, then this plan's "Calls made". Link the issue.
- [ ] **Step 3:** Write `README.md`: one paragraph on what the app is, "Status: M1, state machine only; nothing talks to Spotify yet", and how to run the simulator (`cargo run -p spotify`, then `http://127.0.0.1:8480`). Add the app's row to the root README's status table in the same words as its neighbours.
- [ ] **Step 4:** Run `cargo build -p spotify --locked` after updating the lock with `cargo check -p spotify`. Expected: builds.
- [ ] **Step 5:** Commit: `spotify: add the crate and its design notes`.

### Task 2: What is playing (`player.rs`)

**Files:** Create `apps/spotify/src/player.rs`; modify `lib.rs`.

**Interfaces:**

- Produces:

```rust
pub struct Track { pub id: String, pub name: String, pub artists: String, pub art_url: Option<String>, pub duration_ms: u64 }
pub struct Device { pub supports_volume: bool, pub volume_percent: Option<u8> }
pub struct Playback { pub track: Option<Track>, pub device: Device, pub is_playing: bool, pub progress_ms: u64 }
// All derive Clone, Debug, PartialEq.
impl Playback {
    /// Progress at `now_ms` for a reply received at `at_ms`: counts up while
    /// playing, never past the duration (a duration of 0 means unknown: no cap, no count).
    pub fn progress_at(&self, at_ms: u64, now_ms: u64) -> u64;
    /// When the track should end, for a reply received at `at_ms`; None when
    /// paused, with no track, or the duration is 0 or already passed.
    pub fn ends_at(&self, at_ms: u64) -> Option<u64>;
}
```

- [ ] **Step 1: Failing tests** in `player.rs`:
  - `progress_counts_up_while_playing`: playing, progress 10 000, duration 200 000, received at 1 000 → `progress_at(1_000, 6_000) == 15_000`.
  - `progress_stops_at_the_duration`: progress 199 000 → `progress_at(0, 10_000) == 200_000`.
  - `paused_progress_stands_still`: `is_playing` false → `progress_at(0, 10_000) == 10_000`.
  - `unknown_duration_does_not_count`: duration 0 → stays at `progress_ms`, and `ends_at` is None.
  - `ends_at_is_when_the_rest_runs_out`: progress 190 000, duration 200 000, at 5 000 → `Some(15_000)`; paused → None; progress ≥ duration → None.
- [ ] **Step 2:** `cargo test -p spotify player` fails (not defined).
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p spotify player` passes.
- [ ] **Step 5:** Commit: `spotify: model what spotify says is playing`.

### Task 3: The launcher's screen-off setting (`screen_off.rs`)

**Files:** Create `apps/spotify/src/screen_off.rs`; modify `lib.rs`.

**Interfaces:**

- Produces:

```rust
pub const DEFAULT_MS: u64 = 60_000;
/// The launcher's state file seen from an app's folder:
/// `<app_dir>/../../launcher/state.json`, i.e. `/media/data/launcher/state.json`
/// for `/media/data/apps/spotify`.
pub fn path(app_dir: &Path) -> PathBuf;
/// Milliseconds untouched before the screen goes off; None for never.
/// Missing, unreadable or nonsense gives Some(DEFAULT_MS).
pub fn load(path: &Path) -> Option<u64>;
```

Read only; the format is the launcher's (`crates/launcher/src/state.rs`, `State::load`): `"screen_off"` is a positive number of seconds or the string `"never"`. Do not depend on the `launcher` crate.

- [ ] **Step 1: Failing tests** (with `tempfile`):
  - `reads_seconds`: `{"screen_off": 300}` → `Some(300_000)`.
  - `reads_never`: `{"screen_off": "never"}` → `None`.
  - `missing_file_is_a_minute`, `garbage_is_a_minute` (`"{not json"`), `zero_or_negative_is_a_minute` (`0`, `-5`), `half_written_is_a_minute` (`{"screen_off": 3`) → `Some(60_000)`.
  - `path_is_the_launchers`: `path("/media/data/apps/spotify") == "/media/data/launcher/state.json"`.
- [ ] **Step 2:** Run; fails.
- [ ] **Step 3:** Implement with `serde_json::Value`.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: follow the launcher's screen-off setting`.

### Task 4: When to poll (`poll.rs`)

**Files:** Create `apps/spotify/src/poll.rs`; modify `lib.rs`.

**Interfaces:**

- Produces:

```rust
pub const POLL_MS: u64 = 5_000;
pub const POLL_OFF_MS: u64 = 30_000;
pub const TRACK_END_SLACK_MS: u64 = 1_000;
pub const RETRY_AFTER_MAX_MS: u64 = 3_600_000;
#[derive(Default)] pub struct Poller { .. }
impl Poller {
    /// Whether a poll should leave now. Never while one is in flight or held.
    pub fn due(&self, now_ms: u64, screen_on: bool) -> bool;
    pub fn started(&mut self, now_ms: u64);
    pub fn finished(&mut self, now_ms: u64);
    /// Poll as soon as nothing is in flight (after a command, on waking).
    pub fn soon(&mut self);
    /// Also poll at this time (the track's end + slack); None clears it.
    pub fn track_ends_at(&mut self, at_ms: Option<u64>);
    /// 429: nothing, polls or commands, before `now_ms + retry_after_ms`
    /// (retry_after_ms capped at RETRY_AFTER_MAX_MS; 0 waits POLL_MS).
    pub fn hold(&mut self, now_ms: u64, retry_after_ms: u64);
    pub fn held(&self, now_ms: u64) -> bool;
}
```

A new `Poller` is due at once. The regular interval counts from the last `finished`.

- [ ] **Step 1: Failing tests:**
  - `first_poll_is_at_once`; `polls_every_five_seconds`: finished at 1 000 → not due at 5 999, due at 6 000.
  - `polls_every_thirty_seconds_with_the_screen_off`: finished at 0 → `due(29_999, false)` false, `due(30_000, false)` true.
  - `never_two_in_flight`: started, then `due(100_000, true)` false until finished.
  - `soon_polls_once_nothing_is_in_flight`: in flight, `soon()`, not due; finished at 2 000 → due at 2 000.
  - `polls_when_the_track_ends`: finished at 0, `track_ends_at(Some(2_000))` → due at 3 000 (2 000 + slack), not at 2 999.
  - `a_past_track_end_polls_once`: `track_ends_at(Some(0))`, poll, finished at 5 000 → next due at 10 000, not again at once.
  - `held_sends_nothing`: `hold(0, 20_000)` → not due and `held` at 19 999; due at 20 000.
  - `retry_after_is_kept_within_bounds`: `hold(0, 0)` holds until 5 000; `hold(0, 10 days)` holds until 3 600 000.
- [ ] **Step 2:** Run; fails.
- [ ] **Step 3:** Implement. The track-end time is used once: clear it when a poll starts.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: decide when to ask spotify what is playing`.

### Task 5: The volume throttle (`volume.rs`)

**Files:** Create `apps/spotify/src/volume.rs`; modify `lib.rs`.

**Interfaces:**

- Produces:

```rust
pub const VOLUME_EVERY_MS: u64 = 250;
#[derive(Default)] pub struct Throttle { .. }
impl Throttle {
    /// The user set `percent`: the value to send now, if VOLUME_EVERY_MS has
    /// passed since the last one sent; else it waits for `tick`.
    pub fn set(&mut self, percent: u8, now_ms: u64) -> Option<u8>;
    /// A waiting value, once VOLUME_EVERY_MS has passed since the last sent.
    pub fn tick(&mut self, now_ms: u64) -> Option<u8>;
    /// Drops a waiting value (volume mode left because the device changed).
    pub fn clear(&mut self);
}
```

- [ ] **Step 1: Failing tests:**
  - `first_value_goes_at_once`: `set(40, 0) == Some(40)`.
  - `values_within_250_ms_wait`: then `set(41, 100) == None`, `set(42, 200) == None`, `tick(249) == None`, `tick(250) == Some(42)`, `tick(600) == None`.
  - `last_value_is_always_sent`: `set(40, 0)`, `set(45, 10)`, then ticks from 11 to 1 000 send exactly `[45]`.
  - `a_value_already_sent_is_not_sent_again`: `set(40, 0)`, `set(40, 300) == None`.
  - `clear_drops_the_waiting_value`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: send volume at most every 250 ms`.

### Task 6: Network messages, and the screens they lead to (`net.rs`, `app.rs`)

**Files:** Create `apps/spotify/src/net.rs`, `apps/spotify/src/app.rs`; modify `lib.rs`.

**Interfaces:**

- Consumes: `Playback` (Task 2), `Poller` (Task 4), `Throttle` (Task 5).
- Produces, in `net.rs`:

```rust
pub enum Request { Poll, Play, Pause, Next, Previous, Volume(u8) }
pub struct Sent { pub id: u64, pub request: Request }      // ids rise from 1
pub enum Problem { Offline, RateLimited, Premium, Server }
impl Problem { pub fn message(self) -> &'static str; }      // the exact texts in Global Constraints
pub enum Outcome { Player(Option<Playback>), Done, Failed(Problem), RateLimited { retry_after_ms: u64 }, SignInExpired }
pub struct Reply { pub id: u64, pub outcome: Outcome }
```

- Produces, in `app.rs`:

```rust
pub enum Control { Volume, Previous, PlayPause, Next }
pub enum MenuItem { SignInAgain, Back }
pub enum Screen {
    Setup,                         // not signed in: the QR (M4)
    Starting,                      // signed in, no reply yet: the logo
    Playing { focus: Control },
    Volume,
    Idle,                          // nothing playing, or no active device: the logo
    Problem(Problem),
    SignInExpired,
    Menu { at: usize },
}
pub enum Light { On, Off }
pub struct App { pub held_ms: Option<u64>, pub quit: bool, pub out: Vec<Sent>, pub sounds: Vec<nest_ui::Sound>, .. }
impl App {
    pub const MENU: [MenuItem; 2] = [MenuItem::SignInAgain, MenuItem::Back];
    pub fn new(signed_in: bool, screen_off_ms: Option<u64>, now_ms: u64) -> App;
    pub fn screen(&self) -> Screen;
    /// The playback shown: the last reply, with the user's Play/Pause applied.
    pub fn playback(&self) -> Option<&Playback>;
    /// (progress, duration) at now_ms, counting up between polls.
    pub fn progress(&self, now_ms: u64) -> Option<(u64, u64)>;
    pub fn light(&self, now_ms: u64) -> Light;
    /// The art to have on screen; None while the screen is off.
    pub fn art_wanted(&self, now_ms: u64) -> Option<&str>;
    pub fn handle(&mut self, ev: nest_ui::input::Event, now_ms: u64);   // Task 7
    pub fn reply(&mut self, reply: Reply, now_ms: u64);
    /// Time going by: polls due, the volume throttle, the menu closing.
    pub fn tick(&mut self, now_ms: u64);
}
```

Replies decide the screen, except that Menu and Setup stay until the user leaves them (the screen under the menu still changes): a playback with a track → Playing (keeping the focus; Volume stays Volume); `Player(None)` or no track → Idle; `Failed(p)` → Problem(p); `RateLimited` → Problem(RateLimited) and `Poller::hold`; `SignInExpired` → SignInExpired, and polling stops. `Done` → `Poller::soon`. A `Player` reply whose id is lower than the last command's id is not shown (the poll after the command will be).

In this task, test through `reply` and `tick` only; Task 7 adds input.

- [ ] **Step 1: Failing tests** in `app.rs` (a helper `playing(at_ms)` builds a playback with a track):
  - `not_signed_in_shows_setup_and_sends_nothing`.
  - `signed_in_starts_with_a_poll`: `new(true, ..)`, `tick(0)` → `out == [Sent { id: 1, request: Poll }]`, screen Starting.
  - `a_track_shows_playing_on_play_pause`; `nothing_playing_shows_idle` (both `Player(None)` and a playback without a track).
  - `each_problem_shows_its_message`: Offline, Premium, Server from `Failed`; `RateLimited { retry_after_ms: 20_000 }` → Problem(RateLimited), and no `Sent` from ticks before `now + 20_000`.
  - `a_good_reply_clears_a_problem`.
  - `sign_in_expired_stops_polling`: no `Sent` from ticks for the next 10 minutes.
  - `stale_poll_does_not_undo_a_click`: Playing and playing; poll id 2 in flight; a Pause command is sent (push it with Task 7's click, or by calling the private sender from the test module); reply id 2 says playing → `playback().is_playing` stays false; the next poll's reply decides.
  - `progress_counts_between_polls`: playing at progress 10 000 received at 0 → `progress(4_000) == Some((14_000, 200_000))`.
  - `the_track_end_is_polled`: reply at 0 with 3 000 left → a Poll goes out at 4 000, before the 5 s one.
  - `no_art_while_the_screen_is_off`: `art_wanted` is the track's URL while on, None once `light` is Off.
- [ ] **Step 2:** Run; fails.
- [ ] **Step 3:** Implement `net.rs` and the reply side of `App`.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: show what spotify replies`.

### Task 7: The ring, the click and the screen light (`app.rs`)

**Files:** Modify `apps/spotify/src/app.rs`.

**Interfaces:**

- Consumes: Task 6's `App`; `nest_ui::input::{Event, ListGear}`, `nest_ui::Sound::{Tick, End}`.
- Produces: `App::handle` as declared in Task 6.

Rules: on Playing the ring steps the controls with `ListGear` (two detents a step), `Tick` a step and `End` at either end, skipping Volume when `supports_volume` is false. A click on Play/Pause flips `is_playing` on screen at once and sends Pause or Play; on Previous or Next sends it; on Volume enters Volume. In Volume each detent is 1 % (`Tick`, `End` at 0 and 100), sent through `Throttle`; a click goes back to Playing on Volume. Hold then release before 3 s: Menu from every screen but Setup when not signed in; from Menu, back. In Menu the ring steps the items; a click on "Sign in again" goes to Setup, on "Back" goes back; 15 s untouched closes it. LongHold quits, from every screen. Light is Off once `screen_off_ms` has passed since the last input; with the screen off, a turn does nothing and a press only wakes it (its click does nothing; its hold and long hold work as usual), and waking polls at once. Commands are not sent while `Poller::held`.

- [ ] **Step 1: Failing tests:**
  - `ring_steps_the_controls_in_order`: from PlayPause, +2 detents → Next; +2 → Next and `End`; −6 → Volume; −2 → Volume and `End`.
  - `greyed_volume_is_skipped`: `supports_volume` false, from PlayPause −4 → Previous and `End`.
  - `click_play_pause_shows_at_once_and_sends`: playing → click → `is_playing` false, `out` ends with `Pause`; and the reverse.
  - `click_next_and_previous_send`.
  - `volume_mode_turns_and_throttles`: click on Volume (volume 40), turn +3 at 0, +2 at 100 → `Volume(43)` sent at 0, `Volume(45)` sent by tick at 250; click → Playing { focus: Volume }.
  - `volume_stops_at_its_ends`: 99, +3 → 100 and `End`.
  - `volume_mode_ends_when_the_device_loses_volume`: in Volume, a reply with `supports_volume` false → Playing { focus: PlayPause }, and no Volume sent after; a reply of `Player(None)` → Idle.
  - `hold_released_opens_the_menu_and_long_hold_quits`, on Playing, Volume, Idle, Problem, SignInExpired, Starting and Setup.
  - `menu_sign_in_again_goes_to_setup`; `menu_closes_after_15_s`.
  - `screen_goes_off_after_the_launchers_delay`: `new(true, Some(60_000), 0)` → On at 59 999, Off at 60 000; `None` → never Off.
  - `first_press_after_off_only_wakes`: off, then Down, Up, Click → screen On, no command sent but a Poll; a turn while off changes no focus.
  - `waking_press_still_holds`: off, Down, Hold, LongHold → quits.
  - `no_commands_while_rate_limited`: held, click Next → nothing sent.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: drive the controls from the ring`.

### Task 8: A placeholder front end in the simulator (`draw.rs`, `main.rs`)

**Files:** Create `apps/spotify/src/draw.rs`; modify `apps/spotify/src/main.rs`, `lib.rs`, `README.md`.

**Interfaces:**

- Consumes: `App` (Tasks 6–7), `screen_off::{path, load}` (Task 3).
- Produces: `pub fn draw(app: &App, canvas: &mut Canvas, now_ms: u64)`: `look::status` with the screen's name as title and a detail line (Playing: `"<artist> · <track> · <focus>"`; Volume: the percent; Problem: its message; Menu: the item at `at`), `mask_round`, and `look::exit_arc(.., "Hold to exit")` while `held_ms` is set. M2 replaces it.

`main.rs` follows `apps/pomodoro/src/main.rs`: a `Front` turning inputs into events, a `Runner` drawing only when something changed, `simulate()` on `127.0.0.1:8480`, and the unit loop with `device::stop_flag()`, `Backlight` (off for `Light::Off`, the starting level for `On`) and exit status 0. No network thread yet: in the simulator a `Canned` answerer replies to each `Sent` after 300 ms with one fixed playback (artist "Khruangbin", track "Time (You and I)", 240 000 ms, volume 40, `supports_volume` true; Play/Pause flip it); on the unit every request gets `Failed(Offline)`. `signed_in` is true in the simulator, false on the unit.

- [ ] **Step 1:** Write `draw.rs` and `main.rs`.
- [ ] **Step 2:** `cargo run -p spotify`, open `http://127.0.0.1:8480`: the screen goes Starting → Playing; the wheel moves the focus; a click on Play/Pause flips it; Volume mode changes the number; a 3 s hold quits the program with status 0.
- [ ] **Step 3:** Full checks: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --files` on every file changed, and `sh crates/launcher/build-unit.sh`-style cross-build of the app: `cargo zigbuild --profile thermostat --target armv7-unknown-linux-musleabihf -p spotify` (or the rust-lld form in `APPS.md`). All pass.
- [ ] **Step 4:** Commit: `spotify: run the state machine in the simulator`.

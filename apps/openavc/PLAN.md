# OpenAVC app implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An app that makes the Nest a round panel for an OpenAVC server, showing its `nest_` pages.

**Architecture:** A network thread owns the check-in and the WebSocket, and passes plain messages to `App`, a state machine with no network, clock or display in it. `App` keeps the server's state map and the parsed pages, and works out each control's reading from them when asked. Drawing reads `App`; `main.rs` joins the parts for a browser and for the unit.

**Tech Stack:** Rust 2021, `nest-ui`, `serde_json`, `qrcodegen`, `tungstenite` 0.30.

**Spec:** [DESIGN.md](DESIGN.md)

## Global Constraints

- Branch `claude/festive-fermi-xvuzra`. No pull request unless the user asks. Its title is `openavc: add a panel for an openavc server`.
- Commits are `openavc: lowercase imperative summary`, at most 72 columns, each building and passing on its own. Stage explicit paths. End messages with the session's attribution lines.
- Touch only `apps/openavc/`, the root `Cargo.toml`, `Cargo.lock` and `README.md`.
- Dependencies: `nest-ui` (path), `serde_json = "1"`, `qrcodegen = "1"`, `tungstenite = { version = "0.30", default-features = false, features = ["handshake"] }`; dev: `tempfile = "3"`.
- Comments explain current behavior and lasting constraints, not history.
- Page prefix `nest_`, any case. Default port 8080. `App` takes time as `now_ms: u64`.
- OpenAVC's source is at `/home/user/open-avc/openavc` (`git clone --depth 1 https://github.com/open-avc/openavc` if gone). Paths marked `OA/` are under its `openavc/` folder. Anything it and DESIGN.md disagree on is settled by the recording from Task 1, and DESIGN.md is corrected.
- Gates before each commit: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --all-files`.
- Merging `apps/openavc/package/` to `main` publishes the app to Get apps as a beta.

## Review Focus

- The project is edited while a level is open on the Nest: the page stays if its ID is still there, and nothing is sent to a control that is gone. (Task 5)
- The connection drops while a held button is down: it shows as up, and no press or release is sent on return. (Task 6)
- A project with odd values (`min` equal to `max`, a `step` of 0, a container that is its own parent): no panic and no endless loop. (Tasks 3, 4)
- A server that is not OpenAVC, or answers rubbish: setup says so, and a running app keeps retrying. (Tasks 7, 8)
- The ring is spun fast on a slow network: the last value still arrives, and no backlog plays out afterwards. (Task 6)

## Files

| File in `apps/openavc/`                         | What it does                                             | Task |
| ----------------------------------------------- | -------------------------------------------------------- | ---- |
| `tools/record.py`, `tests/data/`                | records a real server; the recording and OpenAVC's cases | 1    |
| `src/rules.rs`                                  | OpenAVC's comparisons, visibility, devices away          | 2    |
| `src/level.rs`                                  | a level's travel, scaling and send rate                  | 3    |
| `src/page.rs`                                   | the UI definition to pages and controls                  | 4    |
| `src/reading.rs`                                | what a control shows now, from the state                 | 4    |
| `src/app.rs`, `src/app/edit.rs`                 | the screens and gestures; open levels and choices        | 5, 6 |
| `src/net.rs`                                    | the messages between `App` and the network thread        | 5    |
| `src/http.rs`, `src/saved.rs`, `src/checkin.rs` | requests, the two files, the check-in                    | 7    |
| `src/worker.rs`, `src/fake.rs`                  | the network thread; a made-up server                     | 8    |
| `src/qr.rs`, `src/setup.rs`                     | the QR code and the phone's page                         | 9    |
| `src/draw.rs`                                   | every screen                                             | 10   |
| `src/main.rs`, `package/`                       | the simulator, the unit, the package                     | 11   |

### Task 1: record a real server

**Files:** Create `apps/openavc/tools/record.py`, `apps/openavc/tools/project.avc`, `apps/openavc/tests/data/` (`check_in.json`, `session.jsonl`, `level_scale_cases.json`, `condition_parity_cases.json`, `LICENSE`). Modify `DESIGN.md`.

**Interfaces:** Produces `session.jsonl`, one frame a line as `{"from": "server"|"panel", "frame": {...}}`, and `check_in.json`, a list of `{"step", "status", "set_cookie_name", "body"}` for `new`, `pending`, `approved` and `denied`. No cookie value is ever written.

- [ ] **Step 1: Write `project.avc`**, starting from `OA/templates/simple_projector.avc`. Page `main` with one button, and page `nest_room` holding one of each: a tap button with a two-state look, a toggle, a `hold_repeat` button, a button with a `release` action, a slider (`output_min: 0`, `output_max: 255`), a logarithmic fader, a select, a list with items and one with a `key_pattern`, a page nav to `nest_volume` and one to `main`, a bound label and a fixed one, a status LED, a gauge, a level meter, a button hidden by `visible_when`, and two of them inside a container. Page `nest_volume` has a fader and a toggle with the ID `btn_mute`. Everything is bound to `var.` keys, with macros that set them.
- [ ] **Step 2: Run the server** in the scratchpad: a virtual environment, `pip install -r requirements.txt`, then `python -m openavc.main` with `OPENAVC_DATA_DIR` and `OPENAVC_PROJECT` in the scratchpad, `OPENAVC_PANEL_ACCESS=approved`, `OPENAVC_ALLOW_ANONYMOUS=false`, `OPENAVC_BIND=0.0.0.0`, and a made-up `OPENAVC_PROGRAMMER_PASSWORD`. Read the server's own docs if a name has changed. Expected: the Programmer answers on port 8080. If it cannot run here, stop and ask the user to run it on their PC.
- [ ] **Step 3: Write and run `record.py`** (standard library plus `websockets`). It must use the machine's LAN address: a loopback client is let in without approval. It checks in, approves itself through `POST /api/panel/devices/{id}/approve`, connects to `/ws` as DESIGN.md says, works each control once, and saves the frames.
- [ ] **Step 4: Check DESIGN.md against the recording.** Settle and correct: the frame order on connect; whether a tap needs `ui.release`; that a toggle flips both ways; that the slider's reading is the scaled value; the refusal frame's fields; that deny gives `denied`; which close code follows a revoke.
- [ ] **Step 5: Copy** the two case files from OpenAVC's `tests/fixtures/`, with its MIT `LICENSE` beside them.
- [ ] **Step 6: Check for secrets:** `grep -riE 'openavc_panel_[a-z0-9]+=|password|secret' apps/openavc/tests/data` prints nothing but licence text and field names.
- [ ] **Step 7: Commit** `openavc: record a server and settle the protocol`.

### Task 2: the crate, and OpenAVC's rules

**Files:** Create `Cargo.toml`, `src/lib.rs`, `src/rules.rs`; test `tests/rules.rs`. Modify the root `Cargo.toml` (`members`) and `Cargo.lock`.

**Interfaces:** Produces

```rust
pub type State = std::collections::HashMap<String, Value>;
pub fn as_number(v: &Value) -> Option<f64>;                 // OA/web/panel/modules/readings.js
pub fn same(actual: Option<&Value>, target: &Value) -> bool; // compare.js sameValue
pub fn compare(op: &str, actual: Option<&Value>, target: &Value) -> bool; // evalOperator, surface mode
pub fn pick_key<'a>(keys: &[&'a str], reading: Option<&Value>) -> Option<&'a str>;
pub fn block_holds(block: &Value, state: &State) -> bool;    // `$key` values included
/// Whether the device `key` reports from is away. `wakes`: devices whose sleep keeps its reading.
pub fn away(key: &str, state: &State, wakes: &[String]) -> bool;
```

- [ ] **Step 1: Write the failing tests.** `follows_openavcs_condition_cases` runs every entry of `cases` (expecting `surface` where present, else `expected`; `"error"` means false), `keys` and `blocks`. `knows_a_device_that_is_away`:

```rust
let state = |word: &str| State::from([("device.amp.presence".into(), json!(word))]);
assert!(!away("device.amp.level", &state("online"), &[]));
assert!(away("device.amp.level", &state("offline"), &[]));
assert!(away("device.amp.output.1.level", &state("paused"), &[]));
assert!(away("device.amp.level", &state("asleep"), &[]));
assert!(!away("device.amp.level", &state("asleep"), &["amp".into()]));
assert!(!away("device.amp.connected", &state("offline"), &[])); // OpenAVC's own account
assert!(!away("device.amp.level", &State::new(), &[]));         // no word yet
assert!(!away("var.level", &state("offline"), &[]));
```

- [ ] **Step 2: Run** `cargo test -p openavc --test rules`. Expected: FAIL, unresolved functions.
- [ ] **Step 3: Implement** after `compare.js`, `readings.js` and `availability.js`. The key sets are in `device_keys.gen.js`, the words in `truth_words.gen.js`.
- [ ] **Step 4: Run** it again. Expected: PASS.
- [ ] **Step 5: Commit** `openavc: add the crate and openavc's comparison rules`.

### Task 3: levels

**Files:** Create `src/level.rs`; test `tests/level.rs`.

**Interfaces:** Consumes `rules::as_number`. Produces

```rust
#[derive(Clone, Debug, PartialEq)]
pub struct Scale { /* min, max, step, curve, output range, decimals, unit, rate_ms, on_release */ }
impl Scale {
    pub fn from_json(element: &Value) -> Scale;       // slider and fader defaults differ: level.js
    pub fn reading(&self, raw: Option<&Value>) -> Option<f64>; // device value to display value
    pub fn turn(&self, value: f64, detents: i32) -> f64;       // held to the range
    pub fn fraction(&self, value: f64) -> f32;                 // of the travel, 0..=1
    pub fn text(&self, value: f64) -> String;                  // decimals and unit
}
/// Holds values back to `rate_ms`, or until SETTLE_MS after the last with `on_release`.
pub struct Sender { .. }
pub const SETTLE_MS: u64 = 400;
impl Sender {
    pub fn new(rate_ms: u64, on_release: bool) -> Sender;
    pub fn set(&mut self, value: f64, now_ms: u64);
    pub fn due(&mut self, now_ms: u64) -> Option<f64>;
    pub fn finish(&mut self) -> Option<f64>;                   // the value held back, now
}
```

- [ ] **Step 1: Write the failing tests.** `follows_openavcs_scale_cases` checks that each pair's device value reads as its display value within 1e-6, and that turning 1,000 detents each way ends at `ends`. Then:

```rust
// a_detent_is_a_hundredth_of_the_travel_and_at_least_a_step
let s = |v| Scale::from_json(&v);
let fine = s(json!({"type": "slider", "min": 0, "max": 100, "step": 1}));
assert_eq!(fine.turn(50.0, 1), 51.0);
let coarse = s(json!({"type": "slider", "min": 0, "max": 10, "step": 1}));
assert_eq!(coarse.turn(5.0, 1), 6.0);
assert_eq!(coarse.turn(10.0, 1), 10.0);
// survives_a_range_of_nothing
let flat = s(json!({"type": "fader", "min": 5, "max": 5, "step": 0}));
assert_eq!(flat.turn(5.0, 3), 5.0);
assert!(flat.fraction(5.0).is_finite());
// sends_at_the_rate_and_always_the_last
let mut tx = Sender::new(100, false);
tx.set(1.0, 0); assert_eq!(tx.due(0), Some(1.0));
tx.set(2.0, 10); tx.set(3.0, 20); assert_eq!(tx.due(20), None);
assert_eq!(tx.due(100), Some(3.0)); assert_eq!(tx.due(300), None);
// waits_for_the_ring_to_rest
let mut rest = Sender::new(100, true);
rest.set(1.0, 0); rest.set(2.0, 300); assert_eq!(rest.due(600), None);
assert_eq!(rest.due(700), Some(2.0));
```

- [ ] **Step 2: Run** `cargo test -p openavc --test level`. Expected: FAIL.
- [ ] **Step 3: Implement** after `LevelScale` and `snapToStep` in `OA/web/panel/modules/level.js`. A turn moves the travel by 0.01 a detent and snaps; if the value has not moved, it moves one step (1% of the range when `step` is not positive).
- [ ] **Step 4: Run** it again. Expected: PASS. **Step 5: Commit** `openavc: scale levels as openavc's panel does`.

### Task 4: pages and readings

**Files:** Create `src/page.rs`, `src/reading.rs`; test `tests/page.rs`.

**Interfaces:** Consumes `State`, `rules::*`, `Scale`. Produces

```rust
pub struct Page { pub id: String, pub title: String, pub controls: Vec<Control> }
pub struct Control { pub id: String, pub kind: Kind, /* element JSON, ancestors, wakes: private */ }
pub enum Kind {
    Tap, Toggle, Held { repeat_ms: Option<u64> },
    Level(Scale), Meter(Scale), Select, List { read_only: bool }, Nav { page: String }, Light, Label,
}
pub fn pages(ui: &Value) -> Vec<Page>;
impl Page {
    pub fn shown(&self, state: &State) -> Vec<usize>;
    /// (level, mute) when the shown controls are a volume knob.
    pub fn volume(&self, state: &State) -> Option<(usize, Option<usize>)>;
}
pub struct Reading {
    pub label: String,           // ui.<id>.label, else the look's or toggle's words, else label, else id
    pub on: bool,
    pub color: Option<u32>,      // the look's bg_color, or the light's
    pub value: Option<f64>,      // display value; None is unknown
    pub text: String,            // the value as words, "--" when unknown
    pub choices: Vec<(String, Value)>, // label, value to send
    pub chosen: Option<usize>,
}
pub fn read(control: &Control, state: &State) -> Reading;
```

- [ ] **Step 1: Write the failing tests.** Each builds its UI with `json!`.
  - `takes_only_nest_pages`: IDs `main`, `nest_a`, `NEST_B`, and `nest_c` with `render_mode: "custom"` give `["nest_a", "NEST_B"]`.
  - `orders_controls_as_read`: placements (x, y) of `a` (50, 0), `b` (0, 1), `c` (0, 50), and `d` (0, 0) in a container at (0, 25) of height 50 give `["b", "a", "d", "c"]`. Rows are 5% tall, so `a` and `b` share one. A child's place is a percentage of its container.
  - `leaves_out_what_cannot_change_or_be_shown`: a fixed label, a keypad, an unknown type, a nav to `main`, and an element in the primary layout's `hidden` are absent.
  - `sorts_buttons_by_how_they_are_pressed`: mode `toggle` with a `toggle_key` is `Toggle` and without one `Tap`; `hold_repeat` with no time is `Held { repeat_ms: Some(200) }`; a `release` action gives `Held { repeat_ms: None }`; `tap_hold` is `Tap`.
  - `hides_with_its_container`, and `ui.<id>.visible` of `false` hides while `true` shows over a `visible_when` that fails.
  - `a_level_and_a_mute_are_a_volume_knob`: a fader and toggle `btn_mute` give `Some((0, Some(1)))`; with the toggle's ID and label both without "mute", `None`; a fader alone gives `Some((0, None))`.
  - `reads_nothing_from_a_device_that_is_away`: with `device.amp.presence` `offline`, a level's `value` is `None` and its `text` `--`, a toggle's `on` is false, a light is unlit.
  - `rows_come_from_state`: `key_pattern: "var.src.*"` gives rows sorted by key, with the part under `*` as the value.
  - `survives_a_container_inside_itself` returns, and `survives_rubbish` gives no pages for `null`, `[]`, `{"pages": 3}` and `{"pages": [null, {"id": 5}]}`.
  - `reads_the_recording`: `nest_room` from `session.jsonl` has the kinds put in it in Task 1.
- [ ] **Step 2: Run** `cargo test -p openavc --test page`. Expected: FAIL.
- [ ] **Step 3: Implement.** Looks follow `OA/web/panel/modules/looks.js`, a label's words `label.js` (`**` and `*` taken out), modes `press.js`, list rows `list.js`. Climb at most 32 containers. `on` for a button with a look and no toggle is the two-state form's active half.
- [ ] **Step 4: Run** it again. Expected: PASS. **Step 5: Commit** `openavc: read nest pages and what their controls show`.

### Task 5: moving around, and buttons

**Files:** Create `src/net.rs`, `src/app.rs`; test `tests/app.rs`.

**Interfaces:** Consumes `pages`, `read`, `nest_ui::input::{Event, ListGear}`, `nest_ui::Sound`. Produces

```rust
// net.rs
pub enum FromServer {
    Waiting { code: String, space: String }, Denied, Full, NeedsHttps,
    Connected, Lost, Snapshot(State), Pages(Vec<Page>),
    Changed(Vec<(String, Value)>), Deleted(Vec<String>),
    Go(String), Refused { control: Option<String>, message: String },
}
pub enum ToServer { Press(String), ToggleOff(String), Release(String), Change(String, Value), Select(String, Value) }
impl ToServer { pub fn frame(&self) -> Value; }
// app.rs
pub enum View {
    Setup, Connecting, Waiting { code: String, space: String }, Problem { title: String, detail: String },
    Reconnecting, NoPages, List { at: usize }, Page { page: usize, stop: Stop },
}
pub enum Stop { Control(usize), Pages, Volume }
impl App {
    pub fn new(server: Option<String>, page: Option<String>, screen_off_ms: Option<u64>, now_ms: u64) -> App;
    pub fn take(&mut self, m: FromServer, now_ms: u64);
    pub fn handle(&mut self, ev: Event, now_ms: u64);
    pub fn tick(&mut self, now_ms: u64);
    pub fn view(&self) -> View;
    pub fn pages(&self) -> &[Page];
    pub fn state(&self) -> &State;
    pub fn take_sent(&mut self) -> Vec<ToServer>;
    pub fn take_sounds(&mut self) -> Vec<Sound>;
    pub fn take_page_to_save(&mut self) -> Option<String>;
    pub fn message(&self) -> Option<&str>;     // a refusal, for 3 s
    pub fn exit_progress(&self) -> f32;        // 0 when not held
    pub fn lit(&self) -> bool;                 // false: screen off
    pub fn wants_setup(&self) -> bool;         // no server, or Change server
    pub fn set_server(&mut self, server: String, now_ms: u64);
    pub fn quit(&self) -> bool;
}
```

- [ ] **Step 1: Write the failing tests**, driving `App` through `nest_ui::input::Button` so that holds are real.
  - `a_click_presses_and_lets_go`: `[Press("b"), Release("b")]`.
  - `a_hold_goes_to_the_list_and_never_presses`: down, 0.7 s, up gives nothing sent and `View::List`.
  - `a_toggle_goes_by_its_light`: `Press` when off, `ToggleOff` when on, `Press` when its device is away.
  - `a_held_button_is_down_while_the_click_is`: down for 5 s gives one `Press`, then `Release` on up, with no list and no exit; with `repeat_ms: Some(200)`, a `Press` at 0, 200, 400 ms and so on.
  - `three_seconds_leaves`: from the list, setup, waiting, reconnecting and a page of taps, `quit()` is true at 3,000 ms and false at 2,900.
  - `opens_where_it_was_left`: `page: Some("nest_b")` opens it; an ID that is gone opens the first page.
  - `an_edit_keeps_the_page`: new `Pages` with the current ID moved from first to second keeps its title; with the control in focus gone, the stop is one that exists and a click sends nothing to the old ID.
  - `follows_the_server_to_a_page_it_shows`: `Go("nest_b")` moves, `Go("main")` does not.
  - `the_first_touch_only_wakes`: with the screen off, a click sends nothing and `lit()` is true after.
  - `hides_controls_as_state_says`: when the control in focus is hidden, focus moves to the nearest one shown.
- [ ] **Step 2: Run** `cargo test -p openavc --test app`. Expected: FAIL.
- [ ] **Step 3: Implement.** Lists and stops move through `ListGear`. A lost connection keeps the page and the stop, for when it returns. `Reconnecting` shows 2,000 ms after `Lost`.
- [ ] **Step 4: Run** it again. Expected: PASS. **Step 5: Commit** `openavc: move through pages and press buttons`.

### Task 6: levels, choices and the volume knob

**Files:** Create `src/app/edit.rs`; modify `src/app.rs`; test `tests/edit.rs`.

**Interfaces:** Consumes `Scale`, `Sender`, `App`. Produces `App::open(&self) -> Option<&Edit>`, where `pub enum Edit { Level { control: usize, value: f64 }, Choice { control: usize, at: usize } }`, and `App::level(&self, control: usize) -> Option<f64>`, the hand's value within 800 ms of a turn, else the reading.

- [ ] **Step 1: Write the failing tests.**
  - `the_volume_knob_turns_at_once`: from 50, a turn of 1 sends `Change("f", 51.0)`.
  - `the_first_turn_unmutes_and_no_more`: muted, a turn sends `[ToggleOff("btn_mute"), Release("btn_mute")]` and no `Change`.
  - `an_echo_does_not_pull_the_level_back`: turned to 55, a reading of 51 at 300 ms leaves `level` at 55; with no more turns it is 51 at 800 ms.
  - `an_unknown_level_does_not_turn`: no `Change`, and `Sound::End`.
  - `a_fast_spin_lands_on_the_last_value`: 60 turns over 500 ms send at most 11 values from a fader, the last equal to `level`, and none more than 50 ms after the final turn.
  - `a_choice_is_sent_by_a_click_only`: turning sends nothing; a click sends `Change(id, value)` for a select and `Select(id, value)` for a list; 5 s without input closes it with nothing sent.
  - `a_read_only_list_does_not_open`.
  - `a_refusal_puts_it_back`: after `Refused { control: Some("f"), .. }`, `level` is the reading, `message()` is the text until 3 s, and `Sound::End` plays.
  - `nothing_is_sent_after_a_lost_connection`: `Lost` with a level open, a value held back and a held button down closes and drops all three; after `Connected`, letting go sends nothing.
- [ ] **Step 2: Run** `cargo test -p openavc --test edit`. Expected: FAIL. **Step 3: Implement.** **Step 4: Run** it again. Expected: PASS.
- [ ] **Step 5: Commit** `openavc: set levels, choices and the volume knob`.

### Task 7: the check-in and the saved server

**Files:** Create `src/http.rs` (from `apps/sonos/src/http.rs`), `src/saved.rs`, `src/checkin.rs`; test `tests/checkin.rs`.

**Interfaces:** Produces

```rust
// http.rs: Response gains `pub cookies: Vec<String>`, every Set-Cookie line's name=value part.
// saved.rs
pub struct Server { pub address: String, pub cookie: Option<String> }
pub fn load_server(dir: &Path) -> Option<Server>;
pub fn save_server(dir: &Path, s: &Server) -> io::Result<()>;   // mode 600, written whole
pub fn load_page(dir: &Path) -> Option<String>;
pub fn save_page(dir: &Path, page: &str) -> io::Result<()>;
// checkin.rs
pub enum Answer { Open, Pending { code: String, space: String }, Denied, Full, NeedsHttps }
pub enum Failed { Unreachable, NotOpenAvc }
pub fn parse_address(text: &str) -> Option<String>;            // "host:port", 8080 when none
/// The answer, and a new cookie to keep when one was set.
pub fn check_in(server: &Server) -> Result<(Answer, Option<String>), Failed>;
```

- [ ] **Step 1: Write the failing tests** against a `TcpListener` that answers with fixed bytes.
  - `reads_each_answer`: the bodies in `check_in.json` give their `Answer`; `{"access": "open"}` gives `Open`; a 307 to `https://x/` gives `NeedsHttps`.
  - `keeps_only_the_panel_cookie`: of `other=1` and `openavc_panel_ab12=id.secret; Path=/; HttpOnly`, the second is returned without its attributes, and goes out in the next request's `Cookie` line.
  - `says_when_it_is_not_openavc`: an HTML page, `[]`, a 404, and a 65 KiB body give `NotOpenAvc`; a closed port gives `Unreachable`.
  - `parses_addresses`: `192.168.1.5` → `192.168.1.5:8080`; `http://av.local:9000/panel` → `av.local:9000`; ``, `a b`, `x:0`, `x:99999` and `https://x` → `None`.
  - `saves_the_cookie_for_no_one_else` (unix): the file's mode is `0o600`, and a cut-off or unreadable file loads as `None`.
- [ ] **Step 2: Run** `cargo test -p openavc --test checkin`. Expected: FAIL. **Step 3: Implement**; saving follows `apps/spotify/src/credentials.rs`. **Step 4: Run** it again. Expected: PASS.
- [ ] **Step 5: Commit** `openavc: check in with the server and keep its cookie`.

### Task 8: the network thread and a made-up server

**Files:** Create `src/worker.rs`, `src/fake.rs`; test `tests/worker.rs`.

**Interfaces:** Consumes `check_in`, `FromServer`, `ToServer`, `pages`. Produces

```rust
pub struct Worker;  // dropping it ends the thread
impl Worker {
    pub fn spawn(server: Server, dir: PathBuf) -> Worker;   // saves a new cookie itself
    pub fn send(&self, m: ToServer);
    pub fn received(&self) -> Vec<FromServer>;
}
pub struct Fake;    // the project from tools/project.avc, with one task per connection
impl Fake {
    pub fn start(approval: bool) -> io::Result<Fake>;
    pub fn address(&self) -> String;
    pub fn approve(&self); pub fn revoke(&self); pub fn drop_connections(&self);
    pub fn set(&self, key: &str, value: Value);
    pub fn heard(&self) -> Vec<Value>;                      // frames from the panel
}
```

- [ ] **Step 1: Write the failing tests**, each waiting at most 10 s.
  - `waits_for_approval_then_connects`: `Waiting` with the fake's code; after `approve()`, `Connected`, `Snapshot`, `Pages`; the saved cookie is the approved one.
  - `passes_changes_and_presses`: `set` arrives as `Changed`; `send(Press("b"))` is heard as `{"type": "ui.press", "element_id": "b"}`; `{"type": "ping"}` gets a `pong`.
  - `comes_back_after_a_drop`: `Lost`, then `Connected` within 5 s, and a message sent between the two is never heard.
  - `goes_back_to_waiting_when_revoked`: close code 4010 gives `Waiting`, with no `Connected` in between.
  - `survives_rubbish`: frames `not json`, `[]`, `{"type": "state.update", "changes": 5}` and an unknown type, then a good change, which arrives.
  - `refuses_a_huge_message`: a frame over 4 MiB gives `Lost`, then a reconnect.
- [ ] **Step 2: Run** `cargo test -p openavc --test worker`. Expected: FAIL.
- [ ] **Step 3: Implement.** One thread: connect with a 5 s limit, do the handshake, then set a 20 ms read timeout and alternate reading and sending; `WouldBlock` and `TimedOut` are not errors. Set `max_message_size` and `max_frame_size`. Send no `Origin` header: OpenAVC refuses another page's. Past 50,000 keys, new ones are dropped. Log each change of connection once, never a retry.
- [ ] **Step 4: Run** it again. Expected: PASS. **Step 5: Commit** `openavc: follow a server over its websocket`.

### Task 9: setting up from a phone

**Files:** Create `src/qr.rs` (from `apps/spotify/src/qr.rs`), `src/setup.rs`; test `tests/setup.rs`.

**Interfaces:** Consumes `parse_address`, `check_in`, `save_server`. Produces `SetupServer::start(Config) -> io::Result<SetupServer>`, with `url() -> String` and `done() -> Option<Server>`; `pub struct Config { pub bind: String, pub address: Ipv4Addr, pub dir: PathBuf, pub server: Option<String>, pub read_timeout: Duration }`; `pub const PORT: u16 = 8480`.

- [ ] **Step 1: Start from** the Music Assistant app's `src/setup.rs` and `tests/setup.rs` (on `main` once PR #48 merges, else `git show origin/claude/keen-fermi-10ggga:apps/musicassistant/src/setup.rs`). Take out the token field. Its limits, one-time key, escaping and headers stay.
- [ ] **Step 2: Change the tests first:** a good address saves and sets `done()`; a wrong or missing key is 403 and saves nothing; `NotOpenAvc` shows "That answered, but it isn't OpenAVC."; `Unreachable` shows "Couldn't reach OpenAVC at that address."; `NeedsHttps` shows "This server needs HTTPS, which this app does not have."; an address of `"><script>` comes back escaped. Checking in here makes a pending panel, so its cookie is saved with the server and the code is the same afterwards.
- [ ] **Step 3: Run** `cargo test -p openavc --test setup`. Expected: FAIL. **Step 4: Implement.** **Step 5: Run** it again. Expected: PASS.
- [ ] **Step 6: Commit** `openavc: take the server's address from a phone`.

### Task 10: the screens

**Files:** Create `src/draw.rs`, `examples/shots.rs`; test `tests/draw.rs`.

**Interfaces:** Consumes `App`, `read`, `Qr`. Produces `pub struct Drawer`, `Drawer::new()`, and `pub fn frame(&mut self, app: &App, setup_url: Option<&str>, canvas: &mut Canvas, now_ms: u64) -> bool`, true when it drew something new.

- [ ] **Step 1: Write the failing tests:** `draws_only_when_something_changed` (a second call with nothing new is false; after a state change that shows, true; after one that does not, false), and `draws_every_view` (each `View` and `Kind`, with a 200-character label, no choices, and an unknown value, without a panic).
- [ ] **Step 2: Run** `cargo test -p openavc --test draw`. Expected: FAIL.
- [ ] **Step 3: Implement** after `apps/qsys/src/render.rs`: `look::drum_ends` for lists and choices, `look::edge` for levels and meters, `look::dots` for the stops, `look::status` for messages, `look::exit_arc` with "Hold to exit" from the ordinary hold on. A volume knob shows its percent of travel, red when muted; other levels show `Scale::text`. The six digits are in two groups of three.
- [ ] **Step 4: Run** the tests again. Expected: PASS.
- [ ] **Step 5: Run** `cargo run -p openavc --example shots -- OUT_DIR`, which saves a PNG of every screen, and look at each: nothing outside the circle, nothing overlapping, long names cut with an ellipsis.
- [ ] **Step 6: Commit** `openavc: draw the pages, controls and setup`.

### Task 11: the app, in a browser and on the unit

**Files:** Create `src/main.rs`, `package/app.json`, `package/icon.png`, `README.md`. Modify the root `README.md`.

**Interfaces:** Consumes everything above. `cargo run -p openavc` runs against `Fake`, `-- --setup` starts with no server, and `-- HOST[:PORT]` uses a real one.

- [ ] **Step 1: Write `main.rs`** after the Music Assistant app's: `Front`, `Place`, `Runner`, `simulate` and `unit`. Loop every 8 ms while the click is down or a level is open, else every 30 ms.
- [ ] **Step 2: Write `package/app.json`:** `{ "id": "openavc", "name": "AV Panel", "version": "0.1.0", "exec": "bin/openavc", "devices": ["diamond3"], "summary": "A panel for OpenAVC: the pages made for the Nest, worked with the ring" }`. Draw the icon: 256x256, transparent, a ring with three sliders, not OpenAVC's logo.
- [ ] **Step 3: Try the simulator** at `http://127.0.0.1:8480` with Playwright: approve, go through every control, hold to the list, exit. Then run it against the real server from Task 1, and check each control's effect in OpenAVC. Write down what was seen.
- [ ] **Step 4: Write `README.md`:** what it is, making a `nest_` page, which controls work, setting up, the simulator. In the root README add the status row ("Built and tested on a computer, against a real OpenAVC server. Not yet tried on a unit."), take OpenAVC off "Planned apps", and add OpenAVC LLC and its trademark to "Disclaimers".
- [ ] **Step 5: Build for the unit:** `sh crates/launcher/publish-apps.sh --build-only build/apps openavc`. Expected: `build/apps/openavc/openavc`, a static ARM program that passed the script's start and stop check. Note its size.
- [ ] **Step 6: Run all the gates. Commit** `openavc: run in a browser and on the unit`, and push.

### Task 12: on the unit

Needs the user, their spare unit and an OpenAVC server on its network. Nothing here can be done from a cloud session without their computer attached.

- [ ] **Step 1: Ask which unit is the spare** and whether an app is open. Install with `nest-app install`.
- [ ] **Step 2: Go through DESIGN.md's behavior:** setup from a phone, approval, each control, the volume knob, a server restart, a revoke.
- [ ] **Step 3: Go through `APPS.md`, "Before calling an app done",** every line, and record each as passed, failed or not tried.
- [ ] **Step 4: Fix what shows up**, each with a test where it is cheaper than checking by hand. Update both READMEs. Commit `openavc: record what a unit showed`.

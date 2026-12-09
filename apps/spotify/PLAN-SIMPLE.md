# Spotify simple controls: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A menu setting that switches the Spotify app's playing screen between the full layout and a simple one (click toggles play/pause, ring is always volume, 340 px art).

**Architecture:** `App` gains a `controls` setting and a `Screen::Simple`; Simple's input and overlay timing live in `src/app/simple.rs` and its drawing in `src/draw/simple.rs`, both beside the full layout, sharing polling, art, volume sending and sign-in. The choice is saved to `settings.json` in the app's folder.

**Tech Stack:** Rust 2021, the `nest-ui` canvas, the existing `spotify` crate (no new dependencies).

**Spec:** the "Simple controls" section of `apps/spotify/DESIGN.md`.

## Global Constraints

- Commits: `subsys: lowercase imperative summary`, at most 72 columns, prefixes `nest-ui:` and `spotify:`; every commit builds and passes `cargo test --workspace --locked` on its own. End each commit message with the two attribution lines (`Co-Authored-By: ...`, `Claude-Session: ...`) from the session's system reminder. Stage explicit paths, never `git add -A`.
- Work on branch `ccr-7747e3e4-crvden`. No pull request unless the user asks.
- A change to shared code (`crates/nest-ui`) comes with the changes every app needs: Task 1 only adds a method, so no app changes.
- Comments explain current behaviour and lasting constraints, not history. Four-space indentation.
- Face is 480 px; Spotify green is `layout::GREEN` (`0x1ed760`).
- Art 340 px across (radius 170); artist 22 px `DIM`, track 28 px bold `FG`; gradient from clear to 85% black; overlay holds 600 ms then fades over 400 ms; art dims to 15% (`VOLUME_FADE`).
- Verification gates (CI): `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --all-files`.

## Review Focus

- A `settings.json` that is missing, not JSON or says something unknown: the app starts in Full. (Task 2)
- Switching to Simple while the full layout is in volume mode: no stuck volume mode afterwards. (Task 4)
- A poll reply arriving just after the ring turned: the user's level stands, not Spotify's older one. (Task 4)
- A device without volume support: the ring sends nothing, makes no sound and shows no level. (Task 4)
- A very long artist or track name: both rows stay inside the circle. (Task 5)

## File Structure

- `crates/nest-ui/src/canvas.rs`: `Canvas::scrim` (Task 1).
- `apps/spotify/src/settings.rs` (new): `Controls`, `load`, `save` (Task 2).
- `apps/spotify/src/art.rs`: `ART_PX` becomes 340 (Task 2).
- `apps/spotify/src/app.rs`: the `controls` field, menu row, `Screen::Simple`, two small extractions (Tasks 3, 4).
- `apps/spotify/src/app/simple.rs` (new): Simple's turn, click and overlay (Task 4).
- `apps/spotify/src/draw.rs`, `src/draw/simple.rs` (new), `src/layout.rs`: drawing and positions (Task 5).
- `apps/spotify/src/main.rs`, `package/app.json`, `README.md`, `DESIGN.md`: wiring, version, docs (Task 6).

### Task 1: a gradient scrim on the canvas

**Files:**

- Modify: `crates/nest-ui/src/canvas.rs` (add beside `disc`; test in its `tests` module)

**Interfaces:**

- Produces: `pub fn scrim(&mut self, cx: f32, cy: f32, r: f32, y_from: f32, y_to: f32, rgb: u32, alpha_to: f32)`: inside the disc at (cx, cy) radius r, blends `rgb` at alpha 0 on row `y_from` rising linearly to `alpha_to` at `y_to`, and `alpha_to` below it; the disc's edge anti-aliased like `disc`.

- [ ] **Step 1: Write the failing test** `scrim_darkens_downward_and_only_inside_the_disc` on a 100 px canvas cleared to `0xffffff`: `scrim(50.0, 50.0, 40.0, 50.0, 90.0, 0x000000, 0.8)`; assert `get(50, 40)` and `get(2, 70)` are still `0xffffff` (above `y_from`; outside the disc) and that `get(50, 60)` is brighter than `get(50, 85)`.
- [ ] **Step 2: Run** `cargo test -p nest-ui scrim` — expect FAIL (no method).
- [ ] **Step 3: Implement `scrim`** with `shade_ring(cx, cy, r, 0.0, rgb, ..)`, the shape being `cover(dist - r) * alpha_to * t` with `t = ((cy + dy - y_from) / (y_to - y_from)).clamp(0.0, 1.0)`.
- [ ] **Step 4: Run** `cargo test -p nest-ui` — expect PASS.
- [ ] **Step 5: Commit** `nest-ui: add a gradient scrim to the canvas`.

### Task 2: the setting's file, and art at 340 px

**Files:**

- Create: `apps/spotify/src/settings.rs`; add `pub mod settings;` to `src/lib.rs`
- Modify: `apps/spotify/src/art.rs:8` (`ART_PX`)

**Interfaces:**

- Produces: `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum Controls { #[default] Full, Simple }`; `pub const FILE: &str = "settings.json"`; `pub fn load(dir: &Path) -> Controls`; `pub fn save(dir: &Path, controls: Controls) -> std::io::Result<()>`. File content `{ "controls": "full" | "simple" }`.

- [ ] **Step 1: Write the failing tests** in `settings.rs`: `save_then_load_round_trips` (both values, in a `tempfile::tempdir()`); `a_missing_file_means_full`; `unreadable_or_unknown_content_means_full` (cases: `not json`, `{}`, `{"controls": 3}`, `{"controls": "huge"}`); `save_leaves_no_temp_file` (directory holds only `settings.json`).
- [ ] **Step 2: Run** `cargo test -p spotify settings` — expect FAIL.
- [ ] **Step 3: Implement** `load` and `save`; `save` writes a temp file then renames over `FILE`, as `credentials::save` does (mode need not be 0600).
- [ ] **Step 4: Set `ART_PX` to 340**, and fix the doc comment that says 212. The full layout still draws the art 212 across, scaled down by `image_round`.
- [ ] **Step 5: Run** `cargo test -p spotify` — expect PASS (existing art tests use `ART_PX`).
- [ ] **Step 6: Commit** `spotify: add a settings file and decode art at 340 px`.

### Task 3: the Controls row in the menu

**Files:**

- Modify: `apps/spotify/src/app.rs` (`MenuItem`, `App`, `click`, tests), `apps/spotify/src/draw.rs` (menu rows, `Shown`)

**Interfaces:**

- Consumes: `settings::Controls` (Task 2).
- Produces: `MenuItem::{SignInAgain, Controls, Back}` with `App::MENU: [MenuItem; 3]` in that order; `MenuItem::label(self, controls: Controls) -> &'static str` (`"Controls: Full"` / `"Controls: Simple"` for the middle row); `App::with_controls(self, controls: Controls) -> App`; `App::controls(&self) -> Controls`; `App::menu_rows(&self) -> Vec<String>`; `App::take_controls_to_save(&mut self) -> Option<Controls>` (Some once after each toggle, then None). `Shown` gains `controls: Controls`.

- [ ] **Step 1: Update the two tests the new row breaks** (`menu_sign_in_again_goes_to_setup`: Back is now the third row; `hold_released_opens_the_menu_and_long_hold_quits` should still pass) and write `menu_controls_row_toggles_and_asks_to_save`: hold, turn to the middle row, click: `screen()` is still `Menu { at: 1 }`, `controls()` is `Simple`, `menu_rows()[1] == "Controls: Simple"`, `take_controls_to_save()` is `Some(Simple)` then `None`; click again flips back.
- [ ] **Step 2: Run** `cargo test -p spotify app::` — expect FAIL.
- [ ] **Step 3: Implement** the row: clicking it flips `controls`, records it for `take_controls_to_save`, and leaves the menu open. If `mode` is `Mode::Volume`, set it to `Mode::Controls`, `focus` to `PlayPause` and `throttle.clear()`. In `draw.rs` build the drum rows from `app.menu_rows()`, and add `controls` to `Shown` so the label redraws.
- [ ] **Step 4: Run** `cargo test -p spotify` — expect PASS.
- [ ] **Step 5: Commit** `spotify: add a controls row to the menu`.

### Task 4: Simple's input and overlay

**Files:**

- Create: `apps/spotify/src/app/simple.rs` (`mod simple;` in `app.rs`)
- Modify: `apps/spotify/src/app.rs` (`Screen`, `screen`, `turn`, `click`, `reply`, two extractions), `apps/spotify/src/draw.rs` (a temporary `Screen::Simple` arm that calls `playing(app, canvas, now_ms, None, false)` so the commit builds)

**Interfaces:**

- Produces: `Screen::Simple` (returned when signed in, `Status::Playing`, `controls == Simple`, ahead of the volume arm); `pub enum OverlayKind { Paused, Playing, Volume }`; `pub struct Overlay { pub kind: OverlayKind, pub strength: f32 }`; `pub const OVERLAY_HOLD_MS: u64 = 600; pub const OVERLAY_FADE_MS: u64 = 400`; `App::overlay(&self, now_ms: u64) -> Option<Overlay>`: strength 1.0 until `OVERLAY_HOLD_MS` after the last click or turn, then linearly to 0, then `None`.
- Extract from existing code, behaviour unchanged: `fn set_volume(&mut self, detents: i32, now_ms: u64)` (the body of the `Screen::Volume` arm of `turn`) and `fn toggle_play(&mut self, now_ms: u64)` (the `Control::PlayPause` arm of `click`). Add `fn adjusting_volume(&self, now_ms: u64) -> bool` (`mode == Volume` or a Volume overlay still showing) and use it in `reply` where it now tests `self.mode == Mode::Volume`.

- [ ] **Step 1: Write the failing tests** in `simple.rs` (own helpers; build with `playing().with_controls(Controls::Simple)`, reuse `tests::{playing, poll_answer, track_playback, drop_art}` through `super::super::tests`, making any private one `pub(super)`):
  - `click_toggles_play_pause_at_once_and_sends`: after a click, `playback().is_playing` is false, `Request::Pause` is sent, overlay is `Paused` at strength 1.0; a second click gives `Request::Play` and `Playing`.
  - `click_while_rate_limited_sends_nothing_and_sounds_end`.
  - `the_overlay_holds_fades_and_goes`: clicked at t: 1.0 at t+600, 0.5 at t+800, `None` at t+1000.
  - `the_ring_sets_volume_and_shows_the_level`: 5 detents from 40 sends `Request::Volume(45)`, overlay `Volume`, a `Sound::Tick`.
  - `the_ring_does_nothing_without_volume_support` (Review Focus): `supports_volume` false: no request, no sounds, overlay `None`.
  - `a_poll_just_after_a_turn_keeps_the_users_volume` (Review Focus): turn to 45, a poll answered with 40 within the overlay: `volume_percent` still 45.
  - `switching_to_simple_from_volume_mode_leaves_volume_mode` (Review Focus): enter volume mode in Full, hold to the menu, toggle, close the menu: `screen()` is `Screen::Simple`, a click toggles play/pause, a turn sets volume.
- [ ] **Step 2: Run** `cargo test -p spotify simple` — expect FAIL.
- [ ] **Step 3: Implement** `Screen::Simple`, the two extractions, `simple_turn` (ignores the turn if the device lacks volume support; otherwise `set_volume` and record a Volume overlay), `simple_click` (End sound if the poller holds; otherwise `toggle_play` and record a Paused or Playing overlay for the new state), and `overlay`. Wire `Screen::Simple` into `turn` and `click`.
- [ ] **Step 4: Run** `cargo test -p spotify` — expect PASS, including every existing full-layout test.
- [ ] **Step 5: Commit** `spotify: add the simple controls' input and overlay`.

### Task 5: Simple's face

**Files:**

- Create: `apps/spotify/src/draw/simple.rs` (`mod simple;` in `draw.rs`)
- Modify: `apps/spotify/src/draw.rs` (the `Screen::Simple` arm, `Shown`, extract `level_label`, make test helpers `pub(super)`), `apps/spotify/src/layout.rs`

**Interfaces:**

- Consumes: `App::overlay`, `Overlay`, `OverlayKind` (Task 4); `Canvas::scrim` (Task 1).
- Produces: in `layout.rs`: `SIMPLE_ART_R = 170.0`, `SIMPLE_RING_R = 171.0` (width `RING_W`, so 6 px peek past the art), `SIMPLE_ARTIST_Y = 346.0` and `SIMPLE_TRACK_Y = 378.0` (starting values, tuned in the simulator), `SCRIM_FROM = 290.0`, `SCRIM_TO = 410.0`, `SCRIM_ALPHA = 0.85`. In `draw.rs`: `fn level_label(canvas: &mut Canvas, level: u8, strength: f32)`, the "40 %" drawing now inside `playing`, used by both layouts. `Shown` gains `overlay: Option<(OverlayKind, u8)>` (strength in twentieths) so the fade redraws.
- Draw order in `simple::draw`: progress ring (at the art's fade), art (disc placeholder until it comes), scrim over the art's lower part (alpha times the fade), artist and track rows via `fit_row`, then the overlay: `Paused` two bars (20 x 68 px, centred 18 px either side of the centre), `Playing` a right-pointing triangle of the same height, `Volume` the `look::edge` ring in `mix(BG, GREEN, strength)` plus `level_label`. Art fade = `1.0 - (1.0 - VOLUME_FADE) * strength`; icons drawn in `mix(BG, FG, strength)`. The text stays at full brightness.

- [ ] **Step 1: Write the failing tests** in `simple.rs`, using the white test art and `render`:
  - `art_is_340_across_with_the_ring_peeking`: at 10% progress the pixel at radius 173, 18° clockwise from 12 o'clock is green and the one at 180° is `BG`; the art's pixel at (240, 100) is white.
  - `the_text_sits_on_a_dark_gradient`: brightness at (200, 300) is more than three times that at (200, 395).
  - `a_click_shows_the_icon_and_dims_the_art`: right after a click, (222, 240) (a bar) is bright and (240, 150) is below 30% of white; at click time + 1,100 ms, (240, 150) is white again.
  - `turning_the_ring_shows_the_level_and_the_edge`: the edge ring pixel the existing `volume_mode_fades_the_art_and_rings_the_edge` checks is green.
  - `long_names_stay_inside_the_circle` (Review Focus): an 80-character artist and track, the fitted rows' widths are at most `chord(y, ROW_MARGIN)` at their y.
- [ ] **Step 2: Run** `cargo test -p spotify draw::simple` — expect FAIL.
- [ ] **Step 3: Implement** `simple::draw`, replace the temporary arm, extract `level_label`.
- [ ] **Step 4: Run** `cargo test -p spotify` — expect PASS.
- [ ] **Step 5: Commit** `spotify: draw the simple controls layout`.

### Task 6: wiring, version and notes

**Files:**

- Modify: `apps/spotify/src/main.rs` (`unit`, `simulate`, `main`), `apps/spotify/package/app.json`, `apps/spotify/README.md`, `apps/spotify/DESIGN.md`

- [ ] **Step 1: In `unit`,** build the app with `.with_controls(settings::load(&dir))`, and after each `pump` save `run.front.app.take_controls_to_save()` with `settings::save(&dir, ..)`, logging a failure to stderr rather than stopping.
- [ ] **Step 2: In the simulator,** accept `--simple` to start in Simple; a toggle in the menu lasts the session (nothing is saved in a browser).
- [ ] **Step 3: Raise `version`** in `package/app.json` to `0.2.0`.
- [ ] **Step 4: Docs:** README gets a short "Simple controls" section (menu row, what it does, `--simple`) and the unit check added to its status list; DESIGN.md "(proposed, ...)" becomes "(built, ...)" and its art note says 340 px.
- [ ] **Step 5: Verify:** `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --all-files`; then `cargo run -p spotify -- --simple`, open `http://127.0.0.1:8480` and check each state (resting, click, ring, menu toggle back and forth, hold to exit), tuning the text rows and icon fade, and screenshot the result for the user. Report this as simulator verification only; the unit check is still to do.
- [ ] **Step 6: Commit** `spotify: wire up the simple controls setting`, then push the branch.

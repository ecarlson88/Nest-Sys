# Spotify M2: Drawing, Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The app's real screens: the playing screen with round album art, the progress ring, the controls and volume mode, the logo, problem and menu screens, drawn in the simulator from a made-up track with art.

**Architecture:** `nest-ui` gains three additive drawing pieces (an image from raw pixels, an image clipped to a circle, a filled triangle). The app decodes JPEG art into a small square `Image` (`art.rs`), asks for art through the same request/reply messages as everything else (`net.rs`, `app.rs`), lays out the face in pure functions (`layout.rs`), and paints it (`draw.rs`). The simulator answers art requests with a test JPEG made for this repository.

**Tech Stack:** Rust 2021; `nest-ui`; `zune-jpeg` 0.5 (new, the app's own dependency; MIT, Apache-2.0 or Zlib); `serde_json`, `tempfile` as before.

**Spec:** `apps/spotify/DESIGN.md` (with "Decided since" and the M1 calls) and the approved mockup `spotify-mockups-v3` (layout below); `tools/launcher/APPS.md`. M1's `apps/spotify/PLAN.md` for the state machine this builds on.

## Global Constraints

- One pull request: `crates/nest-ui` (additive only: no existing signature or drawing changes, so no other app changes), `apps/spotify/`, `Cargo.toml`, `Cargo.lock`. Commits `nest-ui: ...` for the shared part, `spotify: ...` for the rest.
- Face 480×480, centre (240, 240). Colours from `nest_ui::look` (`BG`, `FG`, `DIM`, `DIM2`, `TRACK`, `RED`) plus the app's own `GREEN: u32 = 0x1ed760`. `look::ACCENT` is not used.
- Layout (the approved mockup, in face pixels):
  - Artist row: centre y 88, 24 px, Regular, `DIM`. Track row: centre y 126, 30 px, Bold, `FG`. Each fitted with `Fonts::fit` to the circle's chord at its y, less 40 px margin.
  - Art: centre (240, 252), radius 92, clipped round. No art: a `TRACK` disc of the same size.
  - Progress ring: radius 93, 10 px wide, `GREEN`, from 12 o'clock clockwise, drawn before the art (about 6 px shows). No track.
  - Controls, icons 28 px tall in `FG`: Previous (162, 392), Play/Pause (240, 410), Next (318, 392), Volume (82, 252). Selected: a `GREEN` ring, radius 30, 3 px, over a `GREEN` disc at 25%. Volume without `supports_volume`: drawn in `DIM2`.
  - Volume mode: art and progress ring at 15%; the level over the art, 64 px Bold `FG` number and 32 px `DIM` "%"; `look::edge(canvas, level / 100, GREEN, false)`; the Volume control a filled `GREEN` disc, radius 30, with its icon in `BG`.
- Logo screens (Starting, Idle, Problem, SignInExpired): the logo `logo.png` from the app's folder, 160 px across, centre (240, 200), or the word "Spotify" (40 px Bold `FG`) when it is missing or unreadable; a message under it, wrapped as `look::status` does, in `DIM`. Never a logo in the repository.
- Exit: `look::exit_arc(canvas, look::exit_progress(held, now), "Hold to exit")` over every screen while `held_ms` is set.
- Art limits: at most 512 KiB of JPEG, at most 1024 px a side before decoding; cropped to the centre square and scaled once to 184×184 (`ART_PX`). Decoding happens off the ring's loop (on the network thread in M3; in the simulator's canned answerer here).
- Draw only when something shown changes (M1's rule); progress changes once a second at most.
- Style: rustfmt; `cargo clippy --workspace --locked --all-targets -- -D warnings`.

## Review Focus

1. **Art that is not what it says.** A truncated JPEG, a PNG sent as art, a 10 000 × 10 px image, 600 KiB of bytes: no panic, no art, the placeholder disc. Tests in Task 2.
2. **Art for the wrong track.** Art arriving after the track changed must not be shown with the new track. Test `late_art_for_an_old_track_is_dropped` in Task 3.
3. **A failed art download.** It must not be asked for again every poll for the same track. Test `failed_art_is_not_asked_again_for_the_same_url` in Task 3.
4. **Very long or empty names.** A 200-character track name, an empty artist, names in other scripts: cut short with "…" inside the circle, never drawn past the edge. Test `long_names_stay_inside_the_circle` in Task 4.
5. **Every screen with a hold.** The exit arc and "Hold to exit" over every screen, Setup and Menu included. Test `every_screen_draws_the_exit_arc` in Task 5.

---

### Task 1: Images from pixels, round images and triangles (`nest-ui`)

**Files:** Modify `crates/nest-ui/src/canvas.rs` (tests in its `tests` module).

**Interfaces:**

- Produces:

```rust
impl Image {
    /// An image from rows of RGBA bytes, at most IMAGE_MAX a side; Err if
    /// rgba.len() != w * h * 4 or a side is 0 or too large.
    pub fn from_rgba(w: usize, h: usize, rgba: Vec<u8>) -> Result<Image, String>;
    pub fn width(&self) -> usize;
    pub fn height(&self) -> usize;
}
impl Canvas {
    /// `image` centred on (cx, cy), its longer side `diameter` across, clipped
    /// to the circle of that diameter with an anti-aliased edge, at `opacity`.
    pub fn image_round(&mut self, image: &Image, cx: f32, cy: f32, diameter: f32, opacity: f32);
    /// A filled, anti-aliased triangle.
    pub fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), rgb: u32);
}
```

- [ ] **Step 1: Failing tests:**
  - `from_rgba_checks_its_size`: `from_rgba(2, 2, vec![0; 16])` is Ok with width 2; `vec![0; 15]`, `w = 0`, and `w = 513` are Err.
  - `image_round_clips_the_corners`: a 100×100 opaque red image, `image_round(.., 240.0, 240.0, 100.0, 1.0)` on black → `get(240, 240) == 0xff0000`, `get(193, 193) == 0x000000` (a corner, outside the circle), and `get(240, 191)` is red (inside, near the top).
  - `image_round_fades_with_opacity`: opacity 0.15 on black → the centre's red channel is 38 ± 2.
  - `triangle_fills_inside_only`: `triangle((200,200),(280,240),(200,280), FG)` → `get(220, 240) == FG`, `get(270, 210) == BG`, and a pixel on an edge is between.
- [ ] **Step 2:** `cargo test -p nest-ui canvas` fails (not defined).
- [ ] **Step 3:** Implement. `image_round` samples as `image` does and multiplies by the circle's coverage (`cover`); `triangle` uses the signed distance to the three edges for coverage, over the bounding box only.
- [ ] **Step 4:** `cargo test -p nest-ui` passes, and `cargo test --workspace --locked` too (nothing else changes).
- [ ] **Step 5:** Commit: `nest-ui: add round images, triangles and images from pixels`.

### Task 2: Album art from JPEG (`art.rs`)

**Files:** Create `apps/spotify/src/art.rs`, `apps/spotify/tests/data/art.jpg`, `apps/spotify/tests/data/wide.jpg`; modify `apps/spotify/Cargo.toml`, `Cargo.lock`, `lib.rs`.

**Interfaces:**

- Consumes: `Image::from_rgba` (Task 1).
- Produces:

```rust
pub const ART_PX: usize = 184;
pub const ART_MAX_BYTES: usize = 512 * 1024;
pub const ART_MAX_SIDE: usize = 1024;
/// JPEG bytes to a square ART_PX image: the centre square, scaled down once.
pub fn decode(jpeg: &[u8]) -> Result<Image, String>;
```

The test images are made for this repository, never real album art: `art.jpg` 300×300, a diagonal gradient (red top-left to blue bottom-right), quality 85; `wide.jpg` 2000×10, grey. Make them once with any image tool and commit them (each a few KB).

- [ ] **Step 1:** Add `zune-jpeg = "0.5"` to the app's dependencies (`default-features = false` if it builds so, for size). Check its licence in `cargo tree`/its `Cargo.toml`: one of MIT, Apache-2.0, Zlib.
- [ ] **Step 2: Failing tests:**
  - `decodes_the_test_art_to_a_square`: `decode(include_bytes!("../tests/data/art.jpg"))` → 184×184; the top-left pixel is reddish (r > b), the bottom-right bluish (b > r).
  - `refuses_too_many_bytes`: 600 KiB of `art.jpg` followed by zeros → Err.
  - `refuses_a_side_over_1024`: `wide.jpg` → Err, before decoding the pixels (read the header first).
  - `refuses_what_is_not_jpeg`: a PNG's bytes, an empty slice, and `art.jpg` cut to half its length → Err, no panic.
- [ ] **Step 3:** Run; fails. **Step 4:** Implement: read the header for the size, check the limits, decode to RGB, crop the centre square, scale to `ART_PX` by averaging the source pixels under each target pixel, alpha 255. **Step 5:** Run; passes.
- [ ] **Step 6:** Commit: `spotify: decode album art from jpeg`.

### Task 3: Asking for art (`net.rs`, `app.rs`)

**Files:** Modify `apps/spotify/src/net.rs`, `apps/spotify/src/app.rs`.

**Interfaces:**

- Consumes: M1's `App`, `Request`, `Outcome`; `Image`.
- Produces: `Request::Art(String)` (the URL); `Outcome::Art(Option<Image>)` (None when the download or decoding failed); `App::art(&self) -> Option<&Image>`, the art for the track on screen.

Rules: on `tick`, when `art_wanted(now)` is a URL that is neither the art held nor the one asked for last, send `Art(url)` (never more than one in flight). An `Art` reply is kept only if its URL is still the one wanted; `None` remembers the URL as failed, so it is not asked for again until the track's art URL changes. Art requests are not commands: they do not change `command_id` and are not held back by the stale-poll rule, but they are held back by a 429 like everything else. `Request` and `Outcome` lose `Copy`/`Eq` derives as needed for `String` and `Image`.

- [ ] **Step 1: Failing tests:**
  - `art_is_asked_for_once_per_track`: playing with art URL A → one `Art(A)` sent; further ticks and polls with the same track send no more.
  - `art_reply_is_shown`: reply `Art(Some(img))` → `art() == Some(&img)`.
  - `late_art_for_an_old_track_is_dropped`: `Art(A)` in flight, a poll brings URL B → the reply for A is not shown, and `Art(B)` is asked for.
  - `failed_art_is_not_asked_again_for_the_same_url`: reply `Art(None)` → 60 s of ticks and polls send no `Art`.
  - `no_art_is_asked_for_while_the_screen_is_off`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes, and M1's tests still pass.
- [ ] **Step 5:** Commit: `spotify: ask for the album art of the track on screen`.

### Task 4: Where things go (`layout.rs`)

**Files:** Create `apps/spotify/src/layout.rs`; modify `lib.rs`.

**Interfaces:**

- Produces: the Global Constraints' positions as constants (`ARTIST_Y`, `TRACK_Y`, `ART_CENTRE`, `ART_R`, `RING_R`, `RING_W`, `GREEN`), and:

```rust
/// The circle's chord at height y, less `margin` on each side (0 outside).
pub fn chord(y: f32, margin: f32) -> f32;
/// Where a control's icon is centred.
pub fn control_at(c: Control) -> (f32, f32);
/// A row's text as it fits its chord.
pub fn fit_row(fonts: &Fonts, text: &str, y: f32, size: f32, w: Weight) -> String;
```

- [ ] **Step 1: Failing tests:**
  - `chord_is_widest_in_the_middle`: `chord(240.0, 0.0) == 480.0`; `chord(88.0, 20.0)` ≈ `2·sqrt(240² − 152²) − 40`; `chord(-5.0, 0.0) == 0.0`.
  - `controls_sit_where_the_mockup_has_them`: the four positions from Global Constraints.
  - `long_names_stay_inside_the_circle`: a 200-character name at `TRACK_Y`, 30 px Bold → ends with "…" and `fonts.width(..) <= chord(TRACK_Y, 20.0)`; "" stays ""; "東京事変" fits whole.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: lay out the face`.

### Task 5: The screens (`draw.rs`)

**Files:** Modify `apps/spotify/src/draw.rs` (replace M1's placeholder drawing; keep `words` only if `main.rs` still needs it for redraw checks, else remove it with its tests).

**Interfaces:**

- Consumes: Tasks 1, 3, 4; `App::{screen, playback, progress, art, held_ms}`.
- Produces: `pub fn draw(app: &App, logo: Option<&Image>, canvas: &mut Canvas, now_ms: u64)`, and `pub fn shown(app: &App, now_ms: u64) -> Shown` where `Shown: PartialEq` holds what changes the picture (screen, track id, playing, volume, art present, progress in whole seconds, held), for `main.rs` to draw only on a change.

Draw each screen as Global Constraints says: Playing; Volume; Starting, Idle, Problem and SignInExpired as logo screens with their messages (Starting and Idle with no message); Setup as a logo screen with "Set up on your phone" (the QR comes in M4); Menu with `look::drum` over `App::MENU` labels, `GREEN` pill at 25%. Icons from `Canvas::triangle`, `line` and `disc`: Previous a bar and a left-pointing triangle, Next mirrored, Play a right-pointing triangle, Pause two bars, Volume a speaker (a small rectangle and a triangle) with one arc.

- [ ] **Step 1: Failing tests** (render to a `Canvas::new(FACE)` and read pixels):
  - `progress_ring_shows_green_at_its_fraction`: progress 25 % → the pixel on radius 96 at 45° clockwise from 12 o'clock (around the art's centre) is `GREEN`; at 135° it is `BG`.
  - `art_is_drawn_round`: with art → the art's centre pixel is not `BG` or `TRACK`; the pixel at (ART_CENTRE.x + 80, ART_CENTRE.y + 80) (a corner of its square, outside its circle) is `BG`.
  - `no_art_draws_the_placeholder`: centre pixel `TRACK`.
  - `the_selected_control_is_ringed_in_green`: focus Next → the pixel 30 px right of Next's centre is `GREEN`; 30 px right of Previous's is not.
  - `volume_mode_fades_the_art_and_rings_the_edge`: art pixel brightness ≤ 20 % of the playing screen's at the same point; the edge at `EDGE_START` is `GREEN`.
  - `greyed_volume_is_dim`: `supports_volume` false → the Volume icon's brightest pixel is `DIM2`.
  - `missing_logo_draws_the_word`: logo None → some pixel in the band y 185–215 is `FG`.
  - `every_screen_draws_the_exit_arc`: for every `Screen`, with a hold of 1.5 s → the pixel at (240, 240 − EDGE_R − 8) is `RED`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: draw the screens`.

### Task 6: The simulator with art, and checking it by eye (`main.rs`)

**Files:** Modify `apps/spotify/src/main.rs`, `apps/spotify/README.md`, `apps/spotify/DESIGN.md`.

**Interfaces:**

- Consumes: everything above.

Changes: `Canned` answers `Art(url)` with `art::decode(include_bytes!("../tests/data/art.jpg"))` and gives its track an art URL (`"canned:art"`); the `Runner` draws with `draw::draw` and redraws on `draw::shown` changes; on the unit, `logo.png` is read once from `NEST_APP_DIR` (`Image::from_png`, None on any error); in the simulator, from `--logo PATH` if given. Art decoding stays out of the ring loop on the unit (there is no art on the unit until M3).

- [ ] **Step 1:** Make the changes; `cargo test -p spotify` passes (M1's front-end tests included).
- [ ] **Step 2:** Run the simulator and screenshot, in headless Chromium, the playing screen, Next selected, volume mode, and a hold. Compare with `spotify-mockups-v3`; fix what differs from Global Constraints.
- [ ] **Step 3:** Update the README's status ("M2: the screens are drawn; nothing talks to Spotify yet") and how to put a logo on the unit (`logo.png` in `/media/data/apps/spotify/`, not in this repository). Add the layout under DESIGN.md's decided sections.
- [ ] **Step 4:** Full checks: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run` on the files changed, and the armv7 `thermostat` build; note the binary's size against M1's 880 KB.
- [ ] **Step 5:** Commit: `spotify: show the screens and art in the simulator`.

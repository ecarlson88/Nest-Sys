# Spotify M4: Setup Page and Sign-in, Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A user with no `credentials.json` scans the QR code on the unit, types their Client ID on their phone, signs in at Spotify, and the unit saves the tokens and starts playing: no SSH, no restart. The same page serves "Sign in to Spotify again".

**Architecture:** Pure sign-in rules first (`qr.rs`, `signin.rs`: PKCE, `state`, the one-time key, one attempt at a time), then the one new call (`Client::exchange_code`), then `http.rs`, a small plain-HTTP server on its own thread that runs only while a setup screen is up, then the app and drawing (`setup_wanted`, `signed_in_now`, the QR on screen), then `main.rs` which starts and stops the server and swaps in a new network thread when sign-in finishes.

**Tech Stack:** Rust 2021; `qrcodegen` 1 (new to the workspace; MIT); `sha2` 0.11 and `base64` 0.22 (already in the workspace, new to this crate); `serde_json`, `ureq`, `tempfile` as before.

**Spec:** issue #1 ("Sign-in: QR code and a relay page", "Entering the Client ID", and its work plan's "M4"); `apps/spotify/DESIGN.md`; the relay page's rules in `docs/spotify/callback/relay.js` and its shared table `docs/spotify/callback/cases.json`; M3's `apps/spotify/PLAN-M3.md` for the client, credentials and worker this builds on; `tools/launcher/APPS.md`.

## Global Constraints

- The pull request touches only `apps/spotify/`, `Cargo.lock`, and the app's row in the root `README.md`. Nothing in `crates/` or `docs/` changes. Commits `spotify: ...`, lowercase, 72 columns (AGENTS.md). Run `npx prettier@3.10.1 --write` on every Markdown file written, before committing (CI's pre-commit runs it).
- Redirect URI, exactly: `https://ecarlson88.github.io/Nest-Sys/spotify/callback/`. Scopes, exactly: `user-read-playback-state user-modify-playback-state`. Authorize endpoint: `<accounts>/authorize`. PKCE `S256`, no client secret.
- Port: a fixed **8480**, carried in `state` as `<nonce>.<a.b.c.d>:8480` (nonce 32 lowercase hex), base64url without padding, as the relay expects. The app and the relay agree through `cases.json`: every case in it must hold for the app's `state` code too.
- The server runs only while the Setup or Sign-in-expired screen is the app's mode, and its port is closed otherwise. It refuses `/setup` and `/start` without the one-time key `k`; `/callback` is accepted only with the `state` of the attempt in progress, once, within 10 minutes.
- Limits: a request's head at most 8 KiB and its body at most 2 KiB; 5 s for a connection to send its request; one connection at a time; `Connection: close`; no cookies. Every page is sent with `Referrer-Policy: no-referrer` and a `Content-Security-Policy` of `default-src 'none'; style-src 'unsafe-inline'; form-action 'self' https://accounts.spotify.com`.
- The authorization code, PKCE verifier, refresh token and one-time key never reach a log, an error text, a `Debug` print or a page. Anything from the phone shown on a page is HTML-escaped; the Client ID is accepted only as exactly 32 hexadecimal digits (my call: Spotify's are; trimmed and lower-cased first).
- Randomness from `/dev/urandom` (`std::fs::File`), read in one small function that tests replace. Time from a `now_ms` passed in; the server thread's own `Instant` only to read the clock at the edge.
- The only file the setup server writes is `credentials.json`, through `credentials::save`.
- Style: rustfmt; `cargo clippy --workspace --locked --all-targets -- -D warnings`; `cargo test --workspace --locked`.

## Calls made in this plan (check these)

- **The QR is an `Image`** (black and white, whole pixels per module, a 4-module quiet zone), drawn with `Canvas::image` at its own size. This needs no change to `nest-ui`.
- **The one-time key `k`** is 24 hex digits (96 bits), made when the setup screen opens. With the Client ID form's URL (`http://<ip>:8480/setup?k=...`) that is at most 72 bytes, which fits a version 4 QR code at low error correction.
- **One attempt at a time.** Submitting the form again replaces the attempt in progress; the old `state` stops working.
- **After success** the server closes at once and the phone is shown "Done. You can close this page."
- **Wi-Fi down or port taken:** the screen shows a message, "Connect to Wi-Fi to set up" or "Can't start setup. Port 8480 is in use.", and no QR. It tries again when the screen is entered next.
- **The unit's address** comes from the launcher's own trick: a UDP socket "connected" to `192.0.2.1:9` (nothing is sent), read with `local_addr()`. An address that is not private IPv4 gives the Wi-Fi message.
- **A signed-in user who picks "Sign in again" and then changes their mind** has no way back but exiting (the app's existing M1 behavior); not changed here.
- **The simulator** gets `--setup` (starts unsigned, serving on port 8481 at 127.0.0.1) so the screens and the form can be looked at; the Spotify round trip cannot complete there, since the relay forwards only to private addresses.

## Review Focus

1. **A stranger on the Wi-Fi.** `/setup` or `/start` without `k` or with a wrong one; `/callback` with a guessed, reused, expired or other attempt's `state`: refused, nothing saved, no token request made. Tests in Tasks 2 and 4.
2. **A phone that stalls or sends too much.** A connection sending nothing, a 1 MiB header, a body of 1 MiB: dropped within the limits, and the real phone behind it is served after at most 5 s. Test in Task 4.
3. **Odd Client IDs.** Empty, 31 or 33 digits, upper case, spaces around, `"><script>`: refused with the form shown again, the input escaped, no attempt started. Tests in Tasks 2 and 4.
4. **The phone arriving twice, or Spotify saying no.** The page reloaded after success, a second tab, `error=access_denied` from a user who pressed Cancel: a plain message, no second token request, an existing `credentials.json` kept. Tests in Task 4.
5. **No network, a taken port, a failed save.** No address, port 8480 already bound, a folder that cannot be written: no panic; a message on the unit or the phone; the app stays on its setup screen. Tests in Tasks 4 and 6.

---

### Task 1: The QR code (`qr.rs`)

**Files:** Create `apps/spotify/src/qr.rs`; modify `apps/spotify/Cargo.toml` (`qrcodegen = "1"`), `Cargo.lock`, `lib.rs`.

**Interfaces:**

- Produces:

```rust
pub struct Qr { /* modules, side */ }
impl Qr {
    /// None when `text` does not fit version 4 at low error correction (78 bytes).
    pub fn new(text: &str) -> Option<Qr>;
    /// Modules on a side (21 + 4 per version step), without the quiet zone.
    pub fn side(&self) -> usize;
    pub fn dark(&self, x: usize, y: usize) -> bool;
    /// Black on white, `module_px` pixels a module, with a quiet zone of 4 modules.
    pub fn image(&self, module_px: usize) -> nest_ui::canvas::Image;
}
```

- [ ] **Step 1: Failing tests** in `qr.rs`:
  - `a_setup_url_fits`: `Qr::new("http://192.168.100.100:8480/setup?k=0123456789abcdef01234567")` is `Some`, with `side()` between 21 and 33 and odd.
  - `a_long_text_does_not_fit`: 200 characters → `None`.
  - `the_finder_patterns_are_where_they_belong`: `dark(0,0)`, `dark(6,0)`, `dark(0,6)` and `dark(side-1,0)` true; `dark(1,1)` false (the finder's inner ring is light) and `dark(3,3)` true.
  - `the_image_has_a_quiet_zone_and_whole_pixels`: with `module_px = 5` the image is `(side + 8) * 5` square; its corner pixel is white; the pixel at `(4*5 + 2, 4*5 + 2)` (inside module (0,0)) is black; every pixel is exactly `0x000000` or `0xffffff` with full alpha.
- [ ] **Step 2:** `cargo test -p spotify qr` fails.
- [ ] **Step 3:** Implement with `qrcodegen::QrCode::encode_text` at `QrCodeEcc::Low` and `Version::new(1)..=Version::new(4)`; `image` uses `Image::from_rgba`.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: make a qr code for the setup page`.

### Task 2: The sign-in rules (`signin.rs`)

**Files:** Create `apps/spotify/src/signin.rs`; modify `Cargo.toml` (`sha2 = "0.11"`, `base64 = "0.22"`), `lib.rs`. No network and no clock here.

**Interfaces:**

- Consumes: nothing from earlier tasks.
- Produces:

```rust
pub const PORT: u16 = 8480;
pub const REDIRECT_URI: &str = "https://ecarlson88.github.io/Nest-Sys/spotify/callback/";
pub const SCOPES: &str = "user-read-playback-state user-modify-playback-state";
pub const ATTEMPT_MS: u64 = 600_000;

/// Fresh random bytes; the real one reads /dev/urandom, tests give fixed ones.
pub type Random = dyn FnMut(&mut [u8]);

pub fn client_id_ok(input: &str) -> Option<String>;            // trimmed, lower-cased, 32 hex digits
pub fn state_for(nonce: &[u8; 16], address: Ipv4Addr) -> String; // base64url "<nonce hex>.<ip>:8480"
pub fn address_in(state: &str) -> Option<SocketAddrV4>;         // the relay's rules, private IPv4 only
pub fn pkce_challenge(verifier: &str) -> String;                // base64url(sha256(verifier)), no padding
pub fn authorize_url(accounts: &str, client_id: &str, challenge: &str, state: &str) -> String;

pub struct SignIn { /* key, address, attempt */ }
pub enum Refusal { BadKey, BadClientId, NoAttempt, WrongState, Used, Expired, Declined }
pub struct Granted { pub client_id: String, pub code: String, pub verifier: String }
impl SignIn {
    pub fn new(address: Ipv4Addr, random: &mut Random) -> SignIn;
    /// The page the QR code opens.
    pub fn setup_url(&self) -> String;                          // http://<ip>:8480/setup?k=<24 hex>
    pub fn key_ok(&self, k: &str) -> bool;                      // constant-time compare
    /// The form was sent: starts an attempt and gives Spotify's authorize URL.
    pub fn start(&mut self, k: &str, client_id: &str, accounts: &str, now_ms: u64, random: &mut Random) -> Result<String, Refusal>;
    /// Spotify's answer came back through the relay.
    pub fn callback(&mut self, code: Option<&str>, error: Option<&str>, state: &str, now_ms: u64) -> Result<Granted, Refusal>;
}
```

- [ ] **Step 1: Failing tests** in `signin.rs`:
  - `pkce_matches_rfc_7636`: verifier `dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk` gives challenge `E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM`.
  - `states_agree_with_the_relays_cases`: read `docs/spotify/callback/cases.json` with `include_str!("../../../docs/spotify/callback/cases.json")` and `serde_json`. For every `accepted` pair, `address_in(<state built from the nonce and that address text>)` is the expected address; for every `refused_addresses` entry and every `refused_texts` entry, the same construction (base64url of the text) gives `None`; and `state_for(nonce, ip)` for a private address is accepted by `address_in`. Read the file's other keys too (the file may list more groups, e.g. refused states) and test each group the same way.
  - `a_state_is_the_one_spelling_the_app_writes`: stray base64 bits, padding, upper-case nonce, 129 bytes: `None`.
  - `client_ids`: `" 0123456789ABCDEF0123456789abcdef "` → `Some("0123456789abcdef0123456789abcdef")`; empty, 31 digits, 33 digits, `g` in it, `"><script>` → `None`.
  - `the_setup_url_carries_a_24_digit_key`: with a fixed random source, `setup_url()` is `http://192.168.0.3:8480/setup?k=<24 lowercase hex>`; `key_ok` is true for it, false for another, an empty string, a prefix of it, and a longer one.
  - `a_form_starts_an_attempt`: `start` with the right key and a good id returns a URL beginning `https://accounts.spotify.com/authorize?` with `client_id`, `response_type=code`, `redirect_uri` (percent-encoded `REDIRECT_URI`), `scope` (encoded), `code_challenge_method=S256`, `code_challenge` and `state`, in that order, and nothing else.
  - `a_form_is_refused_without_the_key_or_with_a_bad_id`: `BadKey`, `BadClientId`; no attempt exists afterwards (`callback` gives `NoAttempt`).
  - `the_callback_gives_back_what_the_attempt_made`: `callback(Some("CODE"), None, <state>, 1_000)` → `Granted` with the client id, `CODE` and the verifier whose `pkce_challenge` is the challenge sent.
  - `the_callback_is_refused_when_wrong`: another state → `WrongState`; no attempt yet → `NoAttempt`; a second call with the right state after success → `Used` (the verifier is gone); at `started + ATTEMPT_MS` → `Expired` and just before it, granted; `error=access_denied` with the right state → `Declined`; both or neither of `code` and `error` → `WrongState`; a `code` over 2048 characters or with a character outside `[A-Za-z0-9._~-]` → `WrongState`.
  - `a_second_start_replaces_the_first`: the first attempt's state is `WrongState` afterwards.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement; the verifier is 32 random bytes base64url-encoded (43 characters). Compare `state` and `k` with a comparison that does not stop at the first difference. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: add the sign-in rules`.

### Task 3: Trading the code for tokens (`client.rs`)

**Files:** Modify `apps/spotify/src/client.rs`, `apps/spotify/tests/client.rs`.

**Interfaces:**

- Consumes: `Client`, `Token`, `api::parse_token`, `api::refresh_failure` (M3).
- Produces: `impl Client { pub fn exchange_code(&self, client_id: &str, code: &str, verifier: &str) -> Result<Token, Outcome>; }`. `POST <accounts>/api/token`, form `grant_type=authorization_code`, `code`, `redirect_uri` (`signin::REDIRECT_URI`), `client_id`, `code_verifier`; no `Authorization` header. A 200 without a `refresh_token` is `Err(Failed(Server))` (there would be nothing to save).

- [ ] **Step 1: Failing tests** (mock server):
  - `a_code_is_traded_with_the_verifier_and_no_secret`: the recorded body has `grant_type=authorization_code`, `code=CODE`, the encoded redirect URI, `client_id`, `code_verifier`, and no `client_secret`; no `Authorization` header; the token and its refresh token come back.
  - `a_trade_without_a_refresh_token_is_a_server_problem`.
  - `a_refused_code_is_not_a_server_problem`: 400 `{"error":"invalid_grant"}` → `Err(SignInExpired)`: keep M3's mapping (the caller tells the phone it was refused).
  - `a_trade_with_no_network_is_offline`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement beside `refresh`, sharing its reading and limits. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: trade the sign-in code for tokens`.

### Task 4: The setup server (`http.rs`)

**Files:** Create `apps/spotify/src/http.rs`, `apps/spotify/tests/setup_server.rs`; modify `lib.rs`.

**Interfaces:**

- Consumes: `SignIn`, `Refusal`, `Granted` (Task 2), `Client::exchange_code` (Task 3), `credentials::{save, Credentials}` (M3).
- Produces:

```rust
pub struct SetupServer { /* thread, listener closed on drop */ }
pub struct Config {
    pub bind: String,              // "0.0.0.0:8480"; tests use "127.0.0.1:0"
    pub address: Ipv4Addr,         // the unit's address, for the QR and `state`
    pub client: Client,
    pub dir: PathBuf,              // where credentials.json goes
    pub saved_client_id: Option<String>,   // filled into the form
    pub read_timeout: Duration,    // 5 s
}
impl SetupServer {
    pub fn start(config: Config) -> std::io::Result<SetupServer>;   // Err when the port is taken
    /// The URL the QR code shows (uses the bound port).
    pub fn url(&self) -> String;
    /// Set once, when a sign-in finished and was saved.
    pub fn done(&self) -> Option<Credentials>;
}
```

Routes: `GET /setup?k=` (the form; the Client ID prefilled and escaped; the redirect URI shown to copy, with one line on registering it in Spotify's dashboard), `POST /start` (fields `k`, `client_id`; a good one answers `303` to Spotify's authorize URL), `GET /callback?code|error&state` (exchange, save, answer a page), anything else `404`. The listener is polled (non-blocking accept, a short sleep), so dropping the server ends its thread and frees the port within 100 ms.

- [ ] **Step 1: Failing tests** (`tests/setup_server.rs`, plain `TcpStream` clients, the `tests/mock` server standing for Spotify's accounts host):
  - `the_form_needs_the_key`: `/setup` with no `k`, a wrong `k` → `403` and no form; the right `k` → `200` with a form, `Referrer-Policy: no-referrer` and the Content-Security-Policy.
  - `the_form_shows_the_saved_client_id_escaped`: a saved id of `"><b>` (as `saved_client_id`) appears escaped, never raw.
  - `a_good_form_redirects_to_spotify`: `POST /start` → `303` with `Location` starting with the mock's `/authorize?`, the right `client_id`, `redirect_uri`, `code_challenge_method=S256`, and a `state` that `signin::address_in` accepts.
  - `a_bad_form_shows_the_form_again`: wrong `k` → `403`; bad Client ID (`""`, 31 digits, `"><script>`) → `200` with an error line, the input escaped, and no `Location`.
  - `a_whole_sign_in_saves_the_credentials`: start, then `GET /callback?code=CODE&state=<that state>` → the mock saw one `POST /api/token` with the verifier matching the challenge sent earlier; `200` "Done"; `credentials::load(dir)` is `Some` with the id and refresh token; `done()` returns them.
  - `a_wrong_reused_or_stale_state_is_refused`: wrong state → `400` and no token request; a second `/callback` after success → refused and one token request in total; a callback before any form → refused.
  - `a_declined_sign_in_says_so`: `error=access_denied` → a page saying Spotify was not allowed; no token request; an existing `credentials.json` is unchanged.
  - `a_refused_code_is_told_to_the_phone`: the mock answers 400 `invalid_grant` → a page saying to start again; no file written; the attempt is spent.
  - `a_failed_save_is_told_to_the_phone`: `dir` holds a folder named `credentials.json.tmp` (as in M3's test); the page says it could not be saved; `done()` is `None`.
  - `too_much_is_refused`: a 1 MiB header → `431` or the connection dropped; a body of 1 MiB → `413` or dropped; the server answers the next request.
  - `a_stalled_connection_does_not_block_for_long`: connect and send nothing, with `read_timeout` of 300 ms; a second client's request is answered within 1 s.
  - `unknown_paths_and_methods`: `/`, `/x`, `DELETE /setup` → `404` or `405`.
  - `a_taken_port_is_an_error`: binding a port already bound returns `Err`.
  - `dropping_the_server_frees_the_port`: bind again on the same port within 500 ms.
  - `no_secret_is_in_any_page`: every response body from the tests above contains neither the refresh token, the code verifier nor the access token.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement with `std::net` only (no new dependency): one thread, accept, read the head up to the blank line within the limits, parse the request line, `Content-Length` and the form body (percent-decoding by a small helper written here and tested through the routes). Pages are small hand-written HTML strings built by one `page(title, body_html)` function that sets the headers once.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: serve the setup page`.

### Task 5: The setup screens (`app.rs`, `draw.rs`)

**Files:** Modify `apps/spotify/src/app.rs`, `apps/spotify/src/draw.rs`.

**Interfaces:**

- Consumes: `Qr` (Task 1).
- Produces:

```rust
impl App {
    /// True while the Setup or Sign-in-expired screen is the app's mode (also with the screen dark).
    pub fn setup_wanted(&self) -> bool;
    /// Sign-in finished: the app leaves setup, forgets an expired sign-in, and polls at once.
    pub fn signed_in_now(&mut self, now_ms: u64);
}
pub enum SetupView { Qr(Qr), Message(&'static str) }   // in draw.rs
pub fn draw(app: &App, logo: Option<&Image>, setup: Option<&SetupView>, canvas: &mut Canvas, now_ms: u64);   // was draw(app, logo, canvas, now_ms)
pub fn shown(app: &App, setup: Option<&SetupView>, now_ms: u64) -> Shown;
```

Layout of the setup screens (Setup and SignInExpired alike): the logo or "Spotify" small at the top (centre y 62); the QR on a white card, centred at (240, 215), the card at most 230 px a side and wholly inside the circle; the message under it at y 360: "Scan with your phone" (Setup), "Sign in to Spotify again" (SignInExpired). With `SetupView::Message(m)`: the old logo-screen layout with `m` as its message. With `None`: the same as `Message("")`.

- [ ] **Step 1: Failing tests:**
  - in `app.rs`: `setup_is_wanted_on_setup_and_after_sign_in_expired`: true for `new(false,..)`, true after a `SignInExpired` reply, false on Playing, Idle, Problem, and false for a Menu opened over Playing; true when "Sign in again" was chosen; `setup_wanted` stays true with the screen dark.
  - `signing_in_leaves_setup`: from `new(false, ..)`, `signed_in_now(0)`, then `tick(0)` → `screen() == Screen::Starting`, `out == [Sent { id: 1, request: Poll }]`.
  - `signing_in_again_clears_an_expired_sign_in`: after `SignInExpired`, `signed_in_now(10_000)`, then ticks send a poll again (they sent nothing before).
  - in `draw.rs`: `setup_draws_a_white_card_with_the_qr`: with `SetupView::Qr`, the canvas has white pixels at the card's corners and the finder pattern's black at the right place, every white pixel inside the round face; `setup_without_a_qr_shows_its_message`; `sign_in_expired_draws_its_message_and_the_qr`; `every_screen_draws_the_exit_arc` still passes with the new signature; `shown` differs between `None` and `Some(Qr)`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. Update every caller of `draw`/`shown` (the tests in `draw.rs` and `main.rs`). **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: show the setup qr code`.

### Task 6: Starting and stopping setup on the unit (`main.rs`, docs)

**Files:** Modify `apps/spotify/src/main.rs`, `apps/spotify/README.md`, `apps/spotify/DESIGN.md`, root `README.md` (the app's status row).

**Interfaces:**

- Consumes: everything above; `Worker::spawn` (M3).
- Produces: in `main.rs`, a `Setup` helper owning the optional `SetupServer`, with one pure-ish step testable with fakes:

```rust
trait Launcher { fn address(&self) -> Option<Ipv4Addr>; fn start(&self, address: Ipv4Addr) -> std::io::Result<SetupServer>; }
struct Setup { server: Option<SetupServer>, view: Option<SetupView> }
impl Setup {
    /// One round: starts the server when the app wants setup and none runs,
    /// stops it when not wanted, and returns the credentials when a sign-in finished.
    fn step(&mut self, app: &App, launcher: &impl Launcher) -> Option<Credentials>;
}
```

The unit loop: after each round, `setup.step(..)`; on `Some(credentials)` call `app.signed_in_now(now)`, drop the server, and replace the backend with `Worker::spawn(Client::new(Endpoints::spotify()), credentials, dir.clone())` (the old worker, if any, is dropped). The QR's text is the server's `url()`; the `SetupView` is `Qr(..)` when it fits, else `Message("Can't start setup. Port 8480 is in use.")` for a bind error, `Message("Connect to Wi-Fi to set up")` for no private address. In the simulator, `--setup` starts `App::new(false, ..)` and a launcher giving `127.0.0.1` on port 8481 (view only).

- [ ] **Step 1: Failing tests** in `main.rs`:
  - `setup_starts_with_the_screen_and_stops_without_it`: a fake `Launcher` counting starts; with an unsigned app, `step` starts once (not on every round) and gives a `Qr` view; after `app.signed_in_now`, `step` drops the server (its port is free again).
  - `no_wifi_gives_a_message_and_no_server`: `address()` is `None` → `Message("Connect to Wi-Fi to set up")`, nothing started, and a later round with an address starts it.
  - `a_taken_port_gives_a_message`: `start` returns `Err` → `Message("Can't start setup. Port 8480 is in use.")`; no panic.
  - `a_finished_sign_in_signs_the_app_in`: a real `SetupServer` on `127.0.0.1:0` with a mock accounts host; drive a whole sign-in with a plain client; `step` returns the credentials and `app.screen()` is then `Starting`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement, including `address()` as the launcher's UDP trick and `/dev/urandom` for `SignIn::new`. **Step 4:** Run; passes.
- [ ] **Step 5:** Docs: `README.md` "Status: M4, you can sign in from your phone", how setup works for a user (create the Spotify app in the dashboard, add the redirect URI, scan, type the Client ID) and what each screen means; remove the hand-made `credentials.json` instructions, keeping the file's shape for reference; `DESIGN.md` gets a short "Sign-in as built (M4)" with the calls above; the root README's status row. Run `npx prettier@3.10.1 --write` on the Markdown.
- [ ] **Step 6:** Full checks: `cargo test --workspace --locked`; `cargo clippy --workspace --locked --all-targets -- -D warnings`; `cargo fmt --all -- --check`; the unit cross-build (M3's clang command in `README.md`) and its size.
- [ ] **Step 7:** Commit: `spotify: sign in from the phone on the unit`.

### Not done by this plan (hardware, report separately)

Nothing here talks to Spotify itself or runs on a unit. Still to try, by hand, in M5: a real sign-in from Android Chrome and iOS Safari (the relay's iOS path and Spotify arriving at the relay are untested), the QR's size and scan distance on the real display, and what a phone does with a plain `http://` address on the LAN.

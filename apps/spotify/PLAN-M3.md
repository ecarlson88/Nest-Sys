# Spotify M3: Web API Client, Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the unit, the app talks to Spotify: a network thread answers every `Sent` the state machine produces with one `Reply`, from real Web API calls over HTTPS, with tokens refreshed and saved. No sign-in flow and no QR (M4): the unit's credentials file is put there by hand for now.

**Architecture:** Pure pieces first (`api.rs`: JSON and status codes to `Outcome`; `credentials.rs`: the saved Client ID and refresh token), then `client.rs` (the HTTPS calls, over `ureq` 3 with rustls, `ring` and bundled roots, base URLs injectable so tests use a local mock server), then `worker.rs` (the thread: requests in id order, one reply each, refresh on 401, art downloaded and decoded). `main.rs` swaps the unit's "everything is offline" stand-in for the worker. The simulator keeps its canned answers.

**Tech Stack:** Rust 2021; `ureq` 3 (new to the workspace; `rustls` with `ring` and `webpki-roots`, no `aws-lc-rs`, no native TLS); `serde_json`, `zune-jpeg`, `tempfile` as before.

**Spec:** `apps/spotify/DESIGN.md` and issue #1's work plan, "M3: Web API client", plus `net.rs`'s module doc (the thread's promises); `tools/launcher/APPS.md` for the rules every app keeps.

## Global Constraints

- The pull request touches only `apps/spotify/`, `Cargo.lock` and, for the dependency, nothing else in `Cargo.toml` beyond the app's own. Nothing in `crates/` changes. Commits `spotify: ...`, lowercase, 72 columns (AGENTS.md).
- ureq's `default-features = false, features = ["rustls"]`, and `cargo tree -p spotify --target armv7-unknown-linux-musleabihf` shows no `aws-lc-rs`, `openssl` or `native-tls`. The unit's system certificates are old: the roots are `webpki-roots`, never the system's.
- Hosts: `https://accounts.spotify.com/api/token` and `https://api.spotify.com/v1/me/player`; art only from `https://` URLs.
- The thread answers **every** `Sent` with exactly **one** `Reply` of the same id, one request at a time, in id order, within time limits (`net.rs`). Whatever goes wrong, a reply is sent: never a panic, never silence.
- Limits on every call: 10 s for the whole request (connect, send, receive); JSON bodies at most 64 KiB; art at most `art::ART_MAX_BYTES`, checked while reading, not after. At most 0 redirects followed for the API, and none for art.
- Tokens: the refresh token never reaches a log, a message or a panic text. The credentials file is written atomically (a temp file in the same folder, mode 0600, then rename) whenever a new refresh token comes back, and Spotify's old one is kept if the write fails.
- Token expiry is tracked from a monotonic clock (`Instant`), never the wall clock; the access token is refreshed 60 s before it runs out.
- Error mapping, exactly (the app's messages are in `net.rs`):

  | What happened                                                                         | Outcome                                                                                                                                                   |
  | ------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
  | poll 200                                                                              | `Player(Some(..))` (a body with no `item` gives a `Playback` with `track: None`)                                                                          |
  | poll 204                                                                              | `Player(None)`                                                                                                                                            |
  | command 2xx                                                                           | `Done`                                                                                                                                                    |
  | command 404 (no active device) or 403 other than Premium (a restriction, e.g. volume) | `Done`; the poll that follows shows the truth                                                                                                             |
  | 403 with reason `PREMIUM_REQUIRED`                                                    | `Failed(Premium)`                                                                                                                                         |
  | 401                                                                                   | refresh the token once and send the request again; a second 401 is `Failed(Server)`                                                                       |
  | 429                                                                                   | `RateLimited { retry_after_ms }` (`Retry-After` in whole seconds ×1000; missing or not a whole number is 0, which the poller turns into one regular wait) |
  | 5xx, a body too big, or one that is not the JSON expected                             | `Failed(Server)`                                                                                                                                          |
  | no network, DNS, TLS or timeout error                                                 | `Failed(Offline)`                                                                                                                                         |
  | refresh answered 400 with `invalid_grant` or `invalid_client`                         | `SignInExpired`                                                                                                                                           |
  | refresh answered 5xx or 429                                                           | `Failed(Server)` or `RateLimited` as above                                                                                                                |
  | art: any failure                                                                      | `Art(None)`, except a 429, which is `RateLimited`                                                                                                         |

- Style: rustfmt; `cargo clippy --workspace --locked --all-targets -- -D warnings`; `cargo test --workspace --locked`.

## Calls made in this plan (check these)

- **The credentials file** is `/media/data/apps/spotify/credentials.json`: `{"client_id": "...", "refresh_token": "..."}`. M3 reads and rotates it; M4's setup page writes the first one. The unit starts signed in when the file reads, and shows Setup when it does not (as now).
- **`invalid_client`** (a wrong Client ID) is treated like `invalid_grant`: the user is asked to sign in again, which is where the Client ID is entered.
- **A second 401** after a fresh token is a Spotify problem (`Server`), not a sign-out.
- **Podcast episodes** (`additional_types=episode`) show the episode's name as the track and its show as the artist, so the screen is not blank on one.
- **Art over a redirect** is refused: Spotify's image host answers directly.
- **No new request while one is out:** the worker is one thread; a stuck request ends at its 10 s limit.

## Review Focus

1. **Replies that are not what they should be.** An empty body, `{}`, a number, 1 MiB of JSON, truncated JSON, a track with no artists or a null `duration_ms`: always one reply, `Failed(Server)` or a `Playback` with the gaps filled, never a panic. Tests in Tasks 2 and 4.
2. **A token write that fails, or a power cut mid-write.** The old file must stay readable and the new access token still used. Tests in Task 3.
3. **A 401 loop.** A server that answers 401 to everything must cost one refresh and one retry per request, then `Server`. Test `a_second_401_is_a_server_problem` in Task 5.
4. **Art from a hostile or broken URL.** `http://`, a redirect, a body bigger than the limit with no `Content-Length`, a PNG, a stalled body: `Art(None)`, within the time limit, nothing larger than the limit held in memory. Tests in Task 4.
5. **`Retry-After` and refresh tokens in the wrong places.** `Retry-After: Wed, 21 Oct 2015 07:28:00 GMT`, `-5`, `99999999999999999999`; and no test, log or error text anywhere contains the refresh token. Tests in Tasks 2 and 5.

---

### Task 1: The dependency, and what it costs

**Files:** Modify `apps/spotify/Cargo.toml`, `Cargo.lock`, `apps/spotify/README.md`.

**Interfaces:**

- Produces: `ureq = { version = "3", default-features = false, features = ["rustls"] }` in the app's dependencies, so later tasks can `use ureq`.

- [ ] **Step 1:** Record the baseline: `sh crates/launcher/build-unit.sh` builds the launcher only, so build the app the way `APPS.md` says (`cargo zigbuild --profile thermostat --target armv7-unknown-linux-musleabihf -p spotify`, or its rust-lld form) and note the binary's size in bytes.
- [ ] **Step 2:** Add the dependency and run `cargo check -p spotify` to update `Cargo.lock`. Check ureq's features: if `rustls` pulls `aws-lc-rs` or a platform verifier instead of `ring` and `webpki-roots`, choose the feature set that gives `ring` and `webpki-roots`, and say which in the commit body.
- [ ] **Step 3:** `cargo tree -p spotify --target armv7-unknown-linux-musleabihf | grep -E "aws-lc|openssl|native-tls"` prints nothing; `cargo build -p spotify --locked` passes.
- [ ] **Step 4:** Build for the unit again; note the new size. The app must stay well inside the 20 MB all apps share; if it grows by more than 3 MB, stop and say so before going on.
- [ ] **Step 5:** Commit: `spotify: add ureq with rustls for the web api`, with both sizes in the body (at most three lines).

### Task 2: Spotify's words as the app's types (`api.rs`)

**Files:** Create `apps/spotify/src/api.rs`; modify `lib.rs`.

**Interfaces:**

- Consumes: `Playback`, `Track`, `Device` (`player.rs`), `Outcome`, `Problem` (`net.rs`).
- Produces (all pure, no network):

```rust
/// A `GET /v1/me/player` 200 body. Err on anything that is not the expected JSON.
pub fn parse_player(body: &[u8]) -> Result<Playback, String>;
/// The reason in an error body, e.g. "PREMIUM_REQUIRED" (None when absent or not JSON).
pub fn error_reason(body: &[u8]) -> Option<String>;
/// `Retry-After` in whole seconds as milliseconds; anything else is 0.
pub fn retry_after_ms(header: Option<&str>) -> u64;
/// The outcome of a command's status; `reason` from `error_reason`.
pub fn command_outcome(status: u16, retry_after_ms: u64, reason: Option<&str>) -> Outcome;
/// The same for a poll's status, 200 excluded (the caller parses that).
pub fn poll_outcome(status: u16, retry_after_ms: u64) -> Outcome;
/// A token endpoint 200 body: (access_token, expires_in_s, optional new refresh_token).
pub fn parse_token(body: &[u8]) -> Result<(String, u64, Option<String>), String>;
/// The outcome of a token request's failure status and body (`error` field).
pub fn refresh_failure(status: u16, retry_after_ms: u64, body: &[u8]) -> Outcome;
```

- [ ] **Step 1: Failing tests** in `api.rs` (JSON written inline in the tests, as small as Spotify's real shape allows):
  - `a_playing_track_is_read`: name, artists joined with ", ", the first image of `album.images` with width ≥ 300 else the largest, `duration_ms`, `progress_ms`, `is_playing`, `device.supports_volume`, `device.volume_percent`.
  - `an_episode_shows_its_show_as_artist`: `item.type == "episode"`, `item.show.name`.
  - `gaps_are_filled`: no artists → `""`; no images → `art_url None`; `duration_ms` null → 0; `volume_percent` null → None; `item` null → `track None`.
  - `volume_percent_is_clamped_to_100`.
  - `not_json_and_wrong_shapes_are_errors`: `""`, `"[]"`, `"3"`, `"{"`, a body of 1 MiB of `[`.
  - `retry_after_is_seconds_or_zero`: `Some("20") == 20_000`; `None`, `Some("Wed, 21 Oct 2015 07:28:00 GMT")`, `Some("-5")`, `Some("1.5")`, `Some("")` are 0; `Some("99999999999999999999")` does not overflow (saturates).
  - `commands_map_as_the_table_says`: 204 and 200 → `Done`; 404 → `Done`; 403 with `Some("PREMIUM_REQUIRED")` → `Failed(Premium)`; 403 with `Some("UNKNOWN")` and with `None` → `Done`; 429 with 7 000 → `RateLimited { retry_after_ms: 7_000 }`; 502 → `Failed(Server)`; 400 → `Failed(Server)`.
  - `polls_map_as_the_table_says`: 204 → `Player(None)`; 429, 5xx as above; 403 Premium is not decided here (a poll 403 → `Failed(Premium)`); 404 → `Player(None)`.
  - `tokens_are_read`: with and without `refresh_token`; missing `access_token` is an error; `expires_in` missing is an error.
  - `refresh_failures_map`: 400 `{"error":"invalid_grant"}` and `invalid_client` → `SignInExpired`; 400 with anything else → `Failed(Server)`; 500 → `Failed(Server)`; 429 → `RateLimited`.
- [ ] **Step 2:** `cargo test -p spotify api` fails (not defined).
- [ ] **Step 3:** Implement with `serde_json::Value`, no `serde` derive (the crate has none). Every field is read with `.get(..).and_then(..)`; nothing indexes.
- [ ] **Step 4:** `cargo test -p spotify api` passes.
- [ ] **Step 5:** Commit: `spotify: read spotify's replies into the app's types`.

### Task 3: The saved sign-in (`credentials.rs`)

**Files:** Create `apps/spotify/src/credentials.rs`; modify `lib.rs`.

**Interfaces:**

- Produces:

```rust
#[derive(Clone, PartialEq)]   // no derived Debug: a manual one prints no token
pub struct Credentials { pub client_id: String, pub refresh_token: String }
pub const FILE: &str = "credentials.json";
/// None when the file is missing, unreadable, not JSON, or a field is missing or empty.
pub fn load(dir: &Path) -> Option<Credentials>;
/// Atomically: temp file in `dir` (mode 0600), flush, rename over `FILE`.
pub fn save(dir: &Path, credentials: &Credentials) -> std::io::Result<()>;
```

- [ ] **Step 1: Failing tests** (`tempfile`):
  - `saved_credentials_load_back`.
  - `a_missing_garbled_or_incomplete_file_is_none`: missing; `"{not json"`; `{"client_id": "x"}`; `{"client_id": "", "refresh_token": "t"}`; a half-written `{"client_id": "x", "refresh_tok`.
  - `the_file_is_private` (unix): mode `0o600`.
  - `a_failed_save_keeps_the_old_file`: make `dir` read-only (or the rename fail by making `FILE` a directory), `save` returns Err, and `load` still gives the first credentials; no temp file is left behind.
  - `debug_shows_no_token`: `format!("{:?}", creds)` does not contain the refresh token.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: keep the sign-in in the app's folder`.

### Task 4: The HTTPS calls (`client.rs`)

**Files:** Create `apps/spotify/src/client.rs`, `apps/spotify/tests/mock/mod.rs` (a local HTTP server for tests), `apps/spotify/tests/client.rs`; modify `lib.rs`.

**Interfaces:**

- Consumes: Task 2's functions, `art::decode`, `Request`, `Outcome`.
- Produces:

```rust
pub struct Endpoints { pub api: String, pub accounts: String, pub require_https: bool }
impl Endpoints { pub fn spotify() -> Endpoints; }   // the two real hosts, require_https true
pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const JSON_MAX_BYTES: usize = 64 * 1024;

pub struct Client { .. }
impl Client {
    pub fn new(endpoints: Endpoints) -> Client;     // one ureq Agent, redirects 0, TIMEOUT on all
    pub fn with_timeout(endpoints: Endpoints, timeout: Duration) -> Client;   // for tests
    /// `POST <accounts>/api/token`, grant_type=refresh_token with client_id (no secret).
    pub fn refresh(&self, client_id: &str, refresh_token: &str) -> Result<Token, Outcome>;
    /// Poll, a command, or art, with the access token. The status for a 401 is returned
    /// as `Err(Unauthorized)`, so the worker refreshes; everything else is an `Outcome`.
    pub fn send(&self, access_token: &str, request: &Request) -> Result<Outcome, Unauthorized>;
}
pub struct Token { pub access: String, pub expires_in_s: u64, pub refresh: Option<String> }
pub struct Unauthorized;
```

Calls: `GET /v1/me/player?additional_types=episode`; `PUT /v1/me/player/play`, `.../pause`; `POST .../next`, `.../previous`; `PUT .../volume?volume_percent=N`; art is `GET <url>`. Commands send an empty body with `Content-Length: 0`. The mock server (`tests/mock/mod.rs`) listens on `127.0.0.1:0`, takes a script of responses (status, headers, body, optional delay and "send the body forever"), and records each request's method, path and headers.

- [ ] **Step 1: Failing tests** in `tests/client.rs` against the mock, base URLs injected, `require_https: false` only in the tests:
  - `poll_sends_the_bearer_token_and_reads_the_player`: the recorded request is `GET /v1/me/player?additional_types=episode` with `Authorization: Bearer abc`; the outcome is `Player(Some(..))`.
  - `each_command_is_its_own_request`: Play `PUT /v1/me/player/play`, Pause, Next `POST .../next`, Previous, `Volume(35)` `PUT /v1/me/player/volume?volume_percent=35`; each answers `Done` on 204.
  - `a_204_poll_is_nothing_playing`.
  - `status_codes_map_through_the_table`: 429 with `Retry-After: 12`, 403 `{"error":{"reason":"PREMIUM_REQUIRED"}}`, 500, 404.
  - `a_401_is_unauthorized`.
  - `a_refresh_sends_client_id_and_no_secret`: body `grant_type=refresh_token&refresh_token=..&client_id=..` form-encoded (special characters escaped), no `Authorization` header; returns the token and a rotated refresh token when sent.
  - `invalid_grant_is_sign_in_expired`.
  - `a_dead_port_is_offline` (nothing listening) and `a_stalled_server_times_out_as_offline` (the mock sends nothing; the test passes a short timeout through `Client::with_timeout` for the test only and asserts it returns within 2× that).
  - `a_json_body_over_the_limit_is_a_server_problem`: 1 MiB and an endless body without `Content-Length`; the read stops after at most `JSON_MAX_BYTES + 1` bytes.
  - `art_is_downloaded_and_decoded`: the mock serves `tests/data/art.jpg`; `Art(Some(img))`, 184×184.
  - `bad_art_is_no_art`: a PNG body, a truncated JPEG, an endless body, 404, a 302 to another path of the mock (not followed), and `Art(None)` for each.
  - `art_over_http_is_refused_when_https_is_required`: `require_https: true`, URL `http://127.0.0.1:port/a.jpg`: `Art(None)` and the mock saw no request.
  - `a_429_on_art_is_a_429`.
- [ ] **Step 2:** `cargo test -p spotify --test client` fails.
- [ ] **Step 3:** Implement. `ureq`'s `Agent` built once with `max_redirects(0)`, `http_status_as_error(false)` (statuses are read, not errors), `timeout_global(Some(TIMEOUT))`, `https_only` from `Endpoints`. Bodies are read with `take(limit + 1)` and refused when the limit is passed. A transport error is `Failed(Offline)`.
- [ ] **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: call the spotify web api over https`.

### Task 5: The thread (`worker.rs`)

**Files:** Create `apps/spotify/src/worker.rs`, `apps/spotify/tests/worker.rs`; modify `lib.rs`.

**Interfaces:**

- Consumes: `Client`, `Credentials` (`load`, `save`), `Sent`, `Reply`.
- Produces:

```rust
pub struct Worker { .. }
impl Worker {
    /// Starts the thread. `dir` is the app's folder (the credentials file).
    pub fn spawn(client: Client, credentials: Credentials, dir: PathBuf) -> Worker;
    /// Queues a request; never blocks the ring.
    pub fn send(&self, sent: Sent);
    /// Replies that have arrived, oldest first; never blocks.
    pub fn replies(&self) -> Vec<Reply>;
}
// Dropping the Worker ends the thread after the request in flight (at most TIMEOUT).
```

The thread: take requests in order; if there is no access token, or it is within 60 s of expiring (an `Instant`), refresh first; send; on `Unauthorized`, refresh and send once more, a second `Unauthorized` is `Failed(Server)`; when a refresh returns a refresh token, `credentials::save` it (a failed save is printed without the token, and the new one is still used in memory). A refresh that fails answers the request with its outcome; after `SignInExpired` every later request is answered `SignInExpired` at once, without calling out. A panic in a request is caught and answered `Failed(Server)`.

- [ ] **Step 1: Failing tests** (`tests/worker.rs`, against the mock; a test helper waits for a reply with a 5 s limit):
  - `every_request_gets_one_reply_in_order`: ids 1 to 6 (poll, pause, volume, poll, art, poll), replies arrive 1..6, one each.
  - `the_first_request_refreshes_first`: the mock saw the token request, then the poll with the new access token.
  - `a_token_near_expiry_is_refreshed_before_use`: `expires_in` 30 → the second request refreshes again.
  - `a_401_refreshes_and_retries_once`: the mock answers 401 then 200: one `Player` reply, two polls and two refreshes seen.
  - `a_second_401_is_a_server_problem`: a mock that always answers 401: `Failed(Server)`, and the mock saw exactly 2 refreshes and 2 polls.
  - `a_rotated_refresh_token_is_saved`: the file now holds the new token and the same client id.
  - `a_failed_save_does_not_stop_the_app`: read-only folder; the reply is still the poll's, and later requests use the new token in memory.
  - `sign_in_expired_stops_calling_out`: after `invalid_grant`, three more requests are answered `SignInExpired` and the mock saw nothing more.
  - `a_rate_limit_is_passed_on`: `RateLimited { retry_after_ms: 7_000 }`.
  - `no_network_is_offline_for_every_request`: base URLs on a dead port; each of 3 requests gets `Failed(Offline)`.
  - `the_refresh_token_is_in_no_reply_or_output`: assert on `format!("{:?}", reply)` for every reply of the tests above.
  - `dropping_the_worker_ends_the_thread` within `TIMEOUT` plus a second.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement with `std::thread` and `std::sync::mpsc` (no async runtime). **Step 4:** Run; passes.
- [ ] **Step 5:** Commit: `spotify: answer every request from a network thread`.

### Task 6: On the unit (`main.rs`, `README.md`)

**Files:** Modify `apps/spotify/src/main.rs`, `apps/spotify/README.md`, root `README.md` (the app's status row).

**Interfaces:**

- Consumes: `Worker::{spawn, send, replies}`, `credentials::load`, `Endpoints::spotify`.

Changes: on the unit, `credentials::load(&dir)` decides `App::new(signed_in, ..)`; when signed in, a `Worker` is spawned and each `Sent` from `app.out` goes to `worker.send`, and `worker.replies()` feeds the next round, replacing the "everything offline" stand-in. When not signed in the app shows Setup, as now, and no thread starts. The simulator is unchanged. The worker is dropped before the program exits, and the exit does not wait for a request longer than the launcher's 3 s: the thread is detached, never joined on exit.

- [ ] **Step 1: Failing test** in `main.rs`'s tests: `a_worker_reply_reaches_the_screen`: a `Runner` fed replies from a stand-in with the same `send`/`replies` shape reaches Playing, i.e. the loop's wiring is one function (`pump(&mut Runner, &mut impl Backend, ..)`) used by both the simulator's `Canned` and the worker; a trait `Backend { fn send(&mut self, Sent); fn replies(&mut self, now_ms: u64) -> Vec<Reply>; }` is implemented for `Canned` and for `Worker`.
- [ ] **Step 2:** Run; fails. **Step 3:** Implement. **Step 4:** Run; passes.
- [ ] **Step 5:** Update `README.md`: status "M3, the network thread; sign-in is by hand until M4", the credentials file's name and shape, how to get a first refresh token for trying it (Spotify's authorization-code-with-PKCE flow, once, by hand: link to Spotify's documentation, no tokens in the repository), and how to cross-build. Update the root README's status row.
- [ ] **Step 6:** Full checks: `cargo test --workspace --locked`; `cargo clippy --workspace --locked --all-targets -- -D warnings`; `pre-commit run --files` on every changed file; the unit cross-build (Task 1's command) and its size noted in the pull request.
- [ ] **Step 7:** Commit: `spotify: use the network thread on the unit`.

### Not done by this plan (hardware, report separately)

Nothing here runs on a unit or against Spotify's real servers; the tests use a local mock. Trying it on a unit needs a Premium account, a Client ID and a hand-made `credentials.json`; that, with measuring the 5 s poll and the memory the art takes, is M5's.

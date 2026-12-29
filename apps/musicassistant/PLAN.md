# Music Assistant Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A launcher app that browses Music Assistant's favorites, playlists, radio, library, recent items and search on the unit, plays the choice on the chosen player, and controls it from a Sonos-style playing screen.

**Architecture:** A new crate `apps/musicassistant` (package and binary `musicassistant`), laid out like `apps/sonos`: a pure state machine (`app.rs`, `browse.rs`) that takes events and replies and puts requests in an outbox; one network thread (`worker.rs`) that answers every request with exactly one reply; `api.rs` turning Music Assistant's JSON into the app's types; `draw.rs` drawing whatever the state says. Code is copied from Sonos (HTTP client, poller, volume throttle, art, sweep, worker shape, playing screen), Spotify (setup server, QR, credentials) and the Wi-Fi branch (ring keyboard), and adapted. No shared crate changes.

**Tech Stack:** Rust 2021; `nest-ui`; `serde_json` 1, `png` 0.17, `zune-jpeg` 0.5 and `qrcodegen` 1 at the versions Sonos and Spotify already lock, so `Cargo.lock` gains no new crate versions; `tempfile` 3 for tests. Plain HTTP only, no TLS.

**Spec:** [`apps/musicassistant/DESIGN.md`](DESIGN.md). Issue #3.

## Global Constraints

- One pull request, `musicassistant: add a jukebox for music assistant`, touching only `apps/musicassistant/`, the root `Cargo.toml` (member), `Cargo.lock`, and the root `README.md` (status row; "the Music Assistant project" in Disclaimers). Commit subjects `musicassistant: ...`, lowercase.
- Every commit: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --all-files` clean.
- Server: port `8095` by default; every command `POST /api` with body `{"message_id": "<n>", "command": "<cmd>", "args": {...}}` and header `Authorization: Bearer <token>`. `GET /info` needs no token.
- HTTP 401 → signed out (setup screen again). HTTP 503 → "Music Assistant isn't set up yet."
- Limits: 2.5 s per request, 8 s for `music/search`; answers 2 MiB (`http::BODY_MAX`); art 1 MiB and 2048 px a side (`art.rs` as in Sonos). Nothing from the network may panic the app.
- Polling: `POLL_MS = 2_000` screen on, `POLL_OFF_MS = 15_000` off, at once after a command, at a track's end (Sonos's `Poller`). Players list again every `PLAYERS_EVERY_MS = 30_000` while shown. Two failed polls (`GONE_AFTER = 2`) → "Can't reach Music Assistant", then a new Find with the last address first.
- Volume throttled to one call per `VOLUME_EVERY_MS = 250`; a volume behind another in the worker's queue is dropped (as Sonos).
- Lists load in pages of `PAGE = 50`. Search asks `limit: 10` per kind.
- A hold only exits: `Event::LongHold` (3 s) leaves the app from every screen; `Event::Hold` does nothing. Back is always a `‹ Back` row or key, turned to and clicked.
- The token is in `credentials.json` (mode 600), written only by the setup page; `Debug` of anything holding it prints `<hidden>`; it is never logged.
- No art in lists. No queueing, no transfer, no grouping, no remote mode (issue #47).
- No other company's logo committed: `package/icon.png` is a plain music note in the launcher's accent, drawn for this app.

## Review Focus

1. **A server whose JSON differs from what was read in the source** (a missing field, `null` where a string was expected, an unknown `media_type`, extra fields): the item is shown with what is there or skipped, never a panic or an empty screen. Test `api::tests::odd_items_are_skipped_or_shown_plainly` in Task 2.
2. **A player that disappears or groups while chosen** (unplugged, or joined to another as `synced_to`): the player list opens with the remaining players instead of a frozen playing screen. Test `a_chosen_player_that_is_gone_opens_the_player_list` in Task 6.
3. **Answers arriving after the user moved on** (a slow page or search lands after Back): a reply for a list no longer shown is dropped, never drawn over the current screen. Test `browse::tests::a_page_for_a_list_left_is_ignored` in Task 5.
4. **A token that stops working mid-use** (revoked, or a year passed): the next 401 shows the setup screen with the saved address filled in, without a crash or a "can't reach" loop. Test `a_revoked_token_goes_back_to_setup` in Task 6.
5. **Text the server sends that the face cannot fit** (very long titles, names in other scripts, empty names): rows are cut with an ellipsis and an empty name shows as "Unknown"; nothing is drawn outside the face. Test `draw::tests::long_and_empty_names_fit` in Task 7.

---

### Task 1: The crate, its settings and credentials

**Files:**

- Create: `apps/musicassistant/Cargo.toml`, `src/lib.rs`, `src/settings.rs`, `src/credentials.rs`
- Modify: `Cargo.toml` (add `"apps/musicassistant"` to `members`), `Cargo.lock`

**Interfaces:**

- Produces:
  - `settings::FILE = "settings.json"`; `struct Settings { server: Option<String>, player: Option<String> }` (server as `host:port`, player as `player_id`); `settings::load(dir: &Path) -> Settings` (default on any problem); `settings::save(dir: &Path, s: &Settings) -> io::Result<()>` (write to `.tmp`, rename).
  - `credentials::FILE = "credentials.json"`; `struct Credentials { server: String, token: String }` with a hand-written `Debug` that prints `token: "<hidden>"`; `credentials::load(dir: &Path) -> Option<Credentials>` (None if missing, not JSON, or either field empty); `credentials::save(dir: &Path, c: &Credentials) -> io::Result<()>` (mode 600, `.tmp` then rename).

- [ ] **Step 1: Write the failing tests** in `src/settings.rs` and `src/credentials.rs`:
  - `settings_round_trip_and_rubbish_is_default`: save then load gives the same; a file holding `not json` loads as `Settings::default()`.
  - `credentials_round_trip_with_mode_600`: save then load is equal; `metadata.permissions().mode() & 0o777 == 0o600`.
  - `credentials_missing_or_empty_is_none`: no file, `{}`, `{"server":"a:8095","token":""}` all load as `None`.
  - `the_token_is_never_in_debug`: `format!("{:?}", c)` does not contain the token and contains `<hidden>`.
- [ ] **Step 2: Run** `cargo test -p musicassistant` — fails to compile.
- [ ] **Step 3: Implement** the two modules (Sonos's `settings.rs` and Spotify's `credentials.rs` as the starting points), `lib.rs` declaring them, `Cargo.toml` like Sonos's with `description = "A jukebox for Music Assistant on the Nest launcher: browse favorites, playlists, radio and the library, play on any player, and control it"`, and a `src/main.rs` with an empty `fn main() {}` so the binary target builds.
- [ ] **Step 4: Run** `cargo test -p musicassistant` — 4 passed. `cargo build --workspace --locked` — `Cargo.lock` gains only the `musicassistant` package.
- [ ] **Step 5: Commit** `musicassistant: add the crate with its settings and credentials`.

### Task 2: The API: HTTP, requests and what the answers mean

**Files:**

- Create: `src/http.rs` (copied from `apps/sonos/src/http.rs` unchanged but for its doc comment), `src/api.rs`

**Interfaces:**

- Produces:
  - `http::request(addr, method, path, headers, body, timeout, max) -> Result<http::Response, http::Error>` as Sonos's.
  - `api::DEFAULT_PORT: u16 = 8095`; `api::TIMEOUT = 2.5 s`; `api::SEARCH_TIMEOUT = 8 s`.
  - `enum api::Error { Net, SignedOut, NotSetUp, Refused(String), Bad }` (`Net`: no answer; `SignedOut`: 401; `NotSetUp`: 503; `Refused`: an error answer's message; `Bad`: not the JSON expected).
  - `api::body(message_id: u64, command: &str, args: serde_json::Value) -> Vec<u8>`.
  - `api::call(addr: SocketAddr, token: &str, command: &str, args: Value, timeout: Duration) -> Result<Value, api::Error>`.
  - `api::is_server(addr: SocketAddr) -> bool` (`GET /info` answers JSON with a `server_id` string).
  - `struct Player { id: String, name: String, state: PlayState, volume: Option<u8>, group: usize, media: Option<Media>, elapsed_ms: Option<u64>, elapsed_at: Option<f64> }` — `group` is the number of other members (`group_members` less itself); `volume` is `group_volume` when `group > 0`, else `volume_level`.
  - `enum PlayState { Playing, Paused, Idle }`; `struct Media { title: String, artist: String, album: String, image_url: Option<String>, duration_ms: Option<u64> }`.
  - `api::players(v: &Value) -> Vec<Player>`: keeps those with `available`, `enabled`, not `hide_in_ui`, and no `synced_to`.
  - `api::player(v: &Value) -> Option<Player>`.
  - `enum Kind { Artist, Album, Track, Playlist, Radio }` with `Kind::api_base(self) -> &'static str` (`"artists"`, `"albums"`, `"tracks"`, `"playlists"`, `"radios"`) and `Kind::from_media_type(&str) -> Option<Kind>`.
  - `struct Item { kind: Kind, name: String, detail: String, uri: String, item_id: String, provider: String }` — `detail` is the artist for albums and tracks, empty otherwise.
  - `api::items(v: &Value) -> Vec<Item>` (a list answer); `api::search(v: &Value) -> Vec<(Kind, Vec<Item>)>` (`SearchResults`: keys `artists`, `albums`, `tracks`, `playlists`, `radio`, in that order, empty kinds left out); `api::letters(v: &Value) -> Vec<(char, usize)>` (`letter_index`: `letter` and `offset`).

- [ ] **Step 1: Write the failing tests** in `src/api.rs`, with JSON written in the test to the shapes in DESIGN.md "The server's API":
  - `a_command_body_has_id_command_and_args`: `body(7, "players/all", json!({}))` parses to `{"message_id":"7","command":"players/all","args":{}}`.
  - `players_leave_out_hidden_disabled_unavailable_and_synced`: of five players, only the one plain player and the group leader remain; the leader's `group == 2` and `volume == group_volume`.
  - `a_playing_player_has_its_media`: `state == Playing`, title, artist, `duration_ms == Some(215_000)` from `duration: 215.0`.
  - `search_results_are_in_order_with_empty_kinds_left_out`: `artists` empty, `tracks` and `radio` filled → `[(Track, ..), (Radio, ..)]`.
  - `odd_items_are_skipped_or_shown_plainly` (Review Focus 1): an item without `uri` is skipped; `name: null` shows as `"Unknown"`; an unknown `media_type` is skipped; extra fields are ignored; none panics.
  - `call_maps_statuses_to_errors`: against a one-shot `TcpListener` in the test answering 401, 503, and 200 with `{"error_code": 5, "details": "No such player"}`, `call` gives `SignedOut`, `NotSetUp`, `Refused("No such player")`; a 200 with `{"result": [1]}` gives `Ok(json!([1]))`.
- [ ] **Step 2: Run** `cargo test -p musicassistant api` — fails to compile.
- [ ] **Step 3: Implement** `http.rs` (copy) and `api.rs`. An answer is the command's result under `"result"`, or an error under `"error_code"`/`"details"`; parse with `serde_json::Value` and `get`/`as_str`, never `unwrap` on network data.
- [ ] **Step 4: Run** `cargo test -p musicassistant api` — 6 passed.
- [ ] **Step 5: Commit** `musicassistant: read music assistant's api`.

### Task 3: A made-up server and the network thread

**Files:**

- Create: `src/fake.rs`, `src/net.rs`, `src/worker.rs`, `src/discover.rs`, `src/art.rs`, `src/poll.rs`, `src/volume.rs`
- Test: `tests/worker.rs`, `tests/data/art.jpg` (copy Sonos's)

**Interfaces:**

- Consumes: `api::*` (Task 2).
- Produces:
  - `discover::own_address()`, `discover::sweep(own, port) -> Vec<SocketAddr>` copied from Sonos; the worker keeps only sweep hits where `api::is_server` is true. No SSDP.
  - `art.rs`, `poll.rs` (`Poller`, `POLL_MS`, `POLL_OFF_MS`), `volume.rs` (`Throttle`, `VOLUME_EVERY_MS`): copied from Sonos unchanged but for comments.
  - `enum net::Command { PlayPause, Next, Previous, Volume { percent: u8, group: bool }, Play { media: String, start_item: Option<String>, shuffle: bool } }`.
  - `enum net::List { Library { kind: Kind, favorite: bool }, AlbumTracks(Item), PlaylistTracks(Item), ArtistAlbums(Item), Recent, Search(String) }`.
  - `enum net::Request { Find(Option<String>), Players, Poll(String), Command { player: String, command: Command }, Page { list: List, offset: usize }, Letters(List), Art(String) }` — `Find` takes the saved `host:port` to try first; `Poll` and `Command` take a `player_id`. All but `Find` and `Art` carry the token through the worker's `Config`.
  - `struct net::Sent { id: u64, request: Request }`; `struct net::Reply { id: u64, outcome: Outcome }`.
  - `enum net::Outcome { Found(String), Players(Vec<Player>), Player(Option<Player>), Done, Page(Vec<Item>), Grouped(Vec<(Kind, Vec<Item>)>), Letters(Vec<(char, usize)>), Art(Option<Image>), Failed(net::Problem) }`.
  - `enum net::Problem { NoWifi, NotFound, Gone, SignedOut, NotSetUp, Refused }` with `message(self) -> &'static str`: `"Waiting for Wi-Fi."`, `"No Music Assistant found on this Wi-Fi. Trying again."`, `"Can't reach Music Assistant. Trying again."`, `"Signed out."`, `"Music Assistant isn't set up yet."`, `"Music Assistant wouldn't do that."`.
  - `struct worker::Config { port: u16, sweep: bool, token: String }` (`Debug` hides the token); `Worker::spawn(Config) -> Worker`, `send(&self, Sent)`, `replies(&self) -> Vec<Reply>`, `set_token(&self, String)` — as Sonos's worker, including dropping a volume with another volume behind it and turning a panic into `Failed(Gone)`.
  - Commands sent: `PlayPause` → `players/cmd/play_pause {player_id}`; `Next`/`Previous` likewise; `Volume` → `players/cmd/group_volume {player_id, volume_level}` when `group`, else `players/cmd/volume_set {player_id, volume_level}`; `Play` → `player_queues/play_media {queue_id: player, media, start_item, option: "replace", shuffle}`. Pages: `music/<base>/library_items {favorite, limit: 50, offset, order_by: "sort_name"}`; `music/albums/album_tracks {item_id, provider_instance_id_or_domain}`; `music/playlists/playlist_tracks {item_id, provider_instance_id_or_domain, offset, limit: 50}`; `music/artists/artist_albums {item_id, provider_instance_id_or_domain}`; `music/recently_played_items {limit: 50}`; `music/search {search_query, media_types: ["artist","album","track","playlist","radio"], limit: 10}` with `SEARCH_TIMEOUT`. `Letters(List::Library{kind, favorite})` → `music/<base>/letter_index {favorite}`, only for artists, albums, tracks.
  - `fake::Server::start(token: &str) -> io::Result<Arc<fake::Server>>` on `127.0.0.1:0`, with `addr()`, `players()` (mutable access), `calls() -> Vec<String>` (commands received, in order), `set_token(&str)`, `set_slow(Duration)`. It answers `/info`, and `/api` for every command above against: players Kitchen (playing), Office (idle), Living room (leader of a group with Dining room), Bathroom (`hide_in_ui`); 120 artists named `Artist 000`…`Artist 119` in three letters; 3 albums of 10 tracks; 2 playlists; 3 radio stations; recent items; and search results for `"blue"`. `/imageproxy/<id>` serves `tests/data/art.jpg`.

- [ ] **Step 1: Write the failing tests** in `tests/worker.rs`, each starting a `fake::Server` and a `Worker` with `Config { port: server.addr().port(), sweep: false, token }`:
  - `find_takes_the_saved_address_first`: `Find(Some(addr))` → `Found(addr)`.
  - `players_are_listed_without_hidden_or_synced`: `Players` → names `Kitchen`, `Office`, `Living room` (group 1).
  - `play_sends_play_media_with_replace`: `Command{Play{media: album uri, start_item: Some(track uri), shuffle: false}}` → `Done`; `calls()` ends with `player_queues/play_media`, and the fake's Kitchen now plays that track.
  - `a_group_volume_goes_to_group_volume`: `Volume{percent: 30, group: true}` on Living room → `calls()` has `players/cmd/group_volume`.
  - `a_volume_behind_a_volume_is_dropped`: three volumes sent at once → one `players/cmd/volume_set` call, with the last percent.
  - `pages_come_fifty_at_a_time`: `Page{Library{Artist, false}, 0}` → 50 items; offset 100 → 20.
  - `search_is_grouped`: `Page{Search("blue"), 0}` → `Grouped` with tracks and radio.
  - `a_wrong_token_is_signed_out`: config token `"nope"` → `Failed(SignedOut)`.
  - `a_slow_server_is_gone_within_the_limit`: `set_slow(5 s)` → `Poll` answers `Failed(Gone)` in under 3 s.
  - `art_is_decoded`: `Art(<fake>/imageproxy/x?size=200)` → `Art(Some(_))`.
- [ ] **Step 2: Run** `cargo test -p musicassistant --test worker` — fails to compile.
- [ ] **Step 3: Implement** the modules. `Grouped` is the outcome of a `Search` page; every other page is `Page`.
- [ ] **Step 4: Run** `cargo test -p musicassistant` — all pass.
- [ ] **Step 5: Commit** `musicassistant: add the network thread and a made-up server`.

### Task 4: Setup from a phone

**Files:**

- Create: `src/setup.rs` (from Spotify's `src/http.rs` setup server), `src/qr.rs` (Spotify's, unchanged)
- Test: `tests/setup.rs`

**Interfaces:**

- Consumes: `credentials::{Credentials, save}`, `api::{call, TIMEOUT}`.
- Produces:
  - `setup::PORT: u16 = 8480`.
  - `struct setup::Config { bind: String, address: Ipv4Addr, dir: PathBuf, server: Option<String>, read_timeout: Duration }` — `server` pre-fills the address field (found by a sweep, or saved).
  - `SetupServer::start(Config) -> io::Result<SetupServer>`, `port()`, `url()` (`http://<address>:<port>/`), `done() -> Option<Credentials>`; dropping it stops it.
  - The page: `GET /` a form with **Music Assistant address** (`host` or `host:port`; no port means 8095) and **Token**, and the line "In Music Assistant: Profile → Security → Long-lived access tokens → create one named Nest, then paste it here." `POST /` checks the token with `api::call(addr, token, "players/all", {}, TIMEOUT)`: `Ok` saves `credentials.json` and answers "Saved. You can close this page."; `SignedOut` answers the form again with "That token wasn't accepted."; `Net` with "Couldn't reach Music Assistant at that address."; the form keeps what was typed but the token field.

- [ ] **Step 1: Write the failing tests** in `tests/setup.rs`, with a `fake::Server` (token `"good"`) and the setup server on `127.0.0.1:0`:
  - `the_form_has_the_found_address`: `GET /` contains the fake's address and the Profile → Security line.
  - `a_good_token_is_saved`: `POST` address and `good` → "Saved"; `done()` is `Some`; `credentials::load(dir)` equals it.
  - `a_bad_token_is_refused_and_not_saved`: `POST` `nope` → "wasn't accepted"; no `credentials.json`.
  - `an_address_without_a_port_uses_8095`: the parsed address of `"192.168.1.5"` is `192.168.1.5:8095` (unit test of `setup::parse_server(&str) -> Option<String>`).
  - `rubbish_requests_do_not_stop_it`: 4 KiB of garbage, then a good `GET /` still answers.
- [ ] **Step 2: Run** `cargo test -p musicassistant --test setup` — fails to compile.
- [ ] **Step 3: Implement** by adapting Spotify's server: drop PKCE, `state`, the relay and the random nonce; keep the one-connection-at-a-time loop, limits, CSP (`form-action 'self'`) and drop-to-stop.
- [ ] **Step 4: Run** `cargo test -p musicassistant` — all pass.
- [ ] **Step 5: Commit** `musicassistant: sign in from a phone with a token`.

### Task 5: Browsing as state

**Files:**

- Create: `src/browse.rs`, `src/keyboard.rs`

**Interfaces:**

- Consumes: `api::{Item, Kind}`, `net::List`.
- Produces:
  - `keyboard.rs`: copied from `crates/launcher/src/keyboard.rs` on branch `ccr-d7dff9da-b93u6y` (`git show origin/ccr-d7dff9da-b93u6y:crates/launcher/src/keyboard.rs`), cut down: one set, `a`–`z`, `0`–`9`, space, then `Delete`, `Done`, `Back`; `Keyboard::new() -> Keyboard`, `turn(i32)`, `key() -> Key`, `click() -> Typed` (`Typed::Back` added; `Done` refused while the text is empty or only spaces); `MAX_TEXT = 40`; `Debug` shows the text.
  - `enum browse::Row { Back, Open(Node), Play { media: String, start_item: Option<String>, shuffle: bool, label: String }, Heading(String) }` with `label(&self) -> String` (`"‹ Back"`, `"▶ Play"`, `"Shuffle"`, item names).
  - `enum browse::Node { Menu, Favorites, Library, List(List) }`.
  - `struct browse::Level { node: Node, rows: Vec<Row>, at: usize, more: bool, waiting: Option<u64>, letters: Vec<(char, usize)> }` — `waiting` is the id of the page request it waits for.
  - `struct browse::Browse { stack: Vec<Level> }` with:
    - `Browse::new() -> Browse` (the menu: `‹ Back`, Favorites, Playlists, Radio, Library, Recent, Search…; `at` on Favorites).
    - `turn(&mut self, detents: i32, fast: bool) -> Option<Need>`, `click(&mut self) -> Clicked`, `page(&mut self, id: u64, items: Vec<Item>)`, `grouped(&mut self, id: u64, groups: Vec<(Kind, Vec<Item>)>)`, `letters(&mut self, list: &List, letters: Vec<(char, usize)>)`, `top(&self) -> &Level`.
    - `enum Need { Page { list: List, offset: usize }, Letters(List) }`; `enum Clicked { Nothing, Need(Need), Back, Search, Play { media: String, start_item: Option<String>, shuffle: bool } }` — `Back` from the menu means "to the playing screen"; `Search` opens the keyboard (owned by `app.rs`).
  - Rules: a list opens with `‹ Back` first and `at` on the first real row. An album or playlist's rows are `‹ Back`, `▶ Play`, `Shuffle`, then tracks, each track a `Play` of the album or playlist with `start_item` = the track's uri. An artist's are `‹ Back`, `▶ Play` (the artist's uri), then albums. A station or a track from a library or search list plays its own uri. Favorites opens Artists, Albums, Tracks, Playlists, Radio (`favorite: true`); Library opens Artists, Albums, Tracks. Turning within 10 rows of the end of a list with `more` asks for the next page. A `fast` turn on Artists, Albums or Tracks moves `at` to the next or previous letter's offset (asking `Letters` the first time), and asks for the page at that offset if not loaded.

- [ ] **Step 1: Write the failing tests** in `src/browse.rs` and `src/keyboard.rs`:
  - `the_menu_opens_on_favorites_with_back_above`.
  - `opening_an_album_offers_play_shuffle_then_tracks`: rows labels `["‹ Back", "▶ Play", "Shuffle", "Track 1", ...]`, `at == 3`.
  - `a_track_in_an_album_plays_the_album_from_it`: `Clicked::Play { media: album uri, start_item: Some(track uri), shuffle: false }`.
  - `back_pops_a_level_and_from_the_menu_goes_to_playing`.
  - `nearing_the_end_asks_for_the_next_page`: 50 artists loaded with `more`, turning to row 41 gives `Need::Page { offset: 50 }`; to row 30 gives `None`.
  - `a_fast_turn_jumps_by_letter`: with letters `[('A',0),('B',40),('C',80)]`, a fast turn of +1 from row 5 puts `at` on offset 40 (row 41 counting Back).
  - `a_page_for_a_list_left_is_ignored` (Review Focus 3): open Artists (request id 4), Back, then `page(4, items)` → the menu's rows are unchanged.
  - `search_results_have_headings_and_back`: `grouped` gives `‹ Back`, `Heading("Tracks")`, tracks, `Heading("Radio")`, stations; a turn skips headings.
  - `keyboard_types_deletes_and_backs_out`: type `b`,`l`, `Delete`, `Done` gives text `"b"`; `Back` gives `Typed::Back`; `Done` on `"  "` is `Refused`.
- [ ] **Step 2: Run** `cargo test -p musicassistant browse keyboard` — fails to compile.
- [ ] **Step 3: Implement** `browse.rs` and the cut-down `keyboard.rs`.
- [ ] **Step 4: Run** `cargo test -p musicassistant` — all pass.
- [ ] **Step 5: Commit** `musicassistant: browse the library as state`.

### Task 6: The app's screens and what drives them

**Files:**

- Create: `src/app.rs`
- Test: `tests/session.rs` (the Sonos session harness: a `fake::Server`, a `Worker`, a fake clock, `click()`, `turn(n)`, `until(secs, what, done)`)

**Interfaces:**

- Consumes: everything above.
- Produces:
  - `enum app::Screen { Setup, Finding, Problem(Problem), Menu, Search, Playing, Volume, Players }`.
  - `enum app::Control { Volume, Previous, PlayPause, Next, Menu, Players }`, in that order along the ring's path.
  - `struct App` with `new(settings: Settings, credentials: Option<Credentials>, screen_off_ms: Option<u64>, now_ms: u64) -> App`, `handle(ev: Event, now_ms)`, `reply(r: Reply, now_ms)`, `tick(now_ms)`, `take_sent() -> Vec<Sent>`, `take_settings_to_save() -> Option<Settings>`, `signed_in(c: Credentials)`, `screen() -> Screen`, `browse() -> &Browse`, `keyboard() -> Option<&Keyboard>`, `player() -> Option<&Player>`, `players() -> &[Player]`, `selected() -> Control`, `art() -> Option<&Image>`, `progress(now_ms) -> Option<(u64, u64)>`, `quit() -> bool`, `wants_setup_server() -> bool`, `found_server() -> Option<&str>`.
  - Flow: no credentials → `Setup` (`wants_setup_server` true), and a `Find(settings.server)` whose `Found` is kept as `found_server()` to fill in the setup page. Credentials → `Finding` (`Find(Some(server))`) → `Found` → poll the saved player; it playing → `Playing`, otherwise `Menu`; no saved player → `Players`. In `Players`, rows are `‹ Back` then players (`Kitchen + 2` for a group); click chooses and saves it and shows `Playing`. On `Playing`, the ring moves along `Control`; click: Volume → `Volume` (ring sets volume through `Throttle`, click returns), Previous/PlayPause/Next → command then poll at once, Menu → `Menu`, Players → `Players`. In `Menu` and lists, `browse::Clicked::Play` sends `Command{Play}` and shows `Playing`; `Clicked::Search` → `Search`; keyboard `Done` → `Page{Search(text)}` shown as a list; keyboard `Back` → `Menu`. `LongHold` anywhere → `quit()` true. A fast turn is 4 or more detents within 150 ms.
  - `Failed(SignedOut)` anywhere → `Setup` with the saved server. `Failed(Gone)` twice in a row on polls → `Problem(Gone)`, a new `Find` after `FIND_RETRY_MS = 5_000`. `Failed(Refused)` → End sound and poll. A saved player not in `players` → `Players`. When the shown media's `image_url` changes, send `Art(url)`, a relative `/imageproxy/...` made absolute with the server's address and `size=200` added; no `image_url` → no art.

- [ ] **Step 1: Write the failing tests** in `tests/session.rs`:
  - `with_no_token_it_asks_for_setup`: `Setup`, and `found_server()` is the fake's address.
  - `finds_the_server_and_opens_the_saved_player_playing`: settings player Kitchen → `Playing`, title from the fake, and the art arrives (`art()` is `Some`).
  - `an_idle_player_opens_the_menu`: player Office → `Menu`.
  - `browsing_to_an_album_track_plays_it_on_the_player`: Menu → Library → Albums → album → track 3 → `Playing`; fake's Office plays track 3 of that album.
  - `the_menu_control_and_back_go_round`: `Playing` → turn to `Menu`, click → `Menu`; turn to `‹ Back`, click → `Playing`.
  - `the_players_control_switches_player_without_moving_music`: from Kitchen playing, choose Office → `Playing` shows Office; fake's Kitchen still playing; settings saved with Office.
  - `searching_types_and_plays_a_result`: Search…, type `blue`, Done → results; click the first track → playing.
  - `a_hold_does_nothing_and_a_long_hold_quits`: `Hold` on `Playing` leaves the screen as it was; `LongHold` → `quit()`.
  - `a_chosen_player_that_is_gone_opens_the_player_list` (Review Focus 2): remove Kitchen from the fake (or set `synced_to`) → within 35 s, `Players` without Kitchen.
  - `a_revoked_token_goes_back_to_setup` (Review Focus 4): `fake.set_token("other")` → next poll → `Setup`; `wants_setup_server()`.
  - `a_server_that_stops_answering_is_a_problem_and_comes_back`.
- [ ] **Step 2: Run** `cargo test -p musicassistant --test session` — fails to compile.
- [ ] **Step 3: Implement** `app.rs`, starting from Sonos's `app.rs` with remote mode, gestures and seeking removed.
- [ ] **Step 4: Run** `cargo test -p musicassistant` — all pass.
- [ ] **Step 5: Commit** `musicassistant: add the app's screens`.

### Task 7: Drawing, the program and the simulator

**Files:**

- Create: `src/draw.rs`, `examples/shots.rs`
- Modify: `src/main.rs`

**Interfaces:**

- Consumes: `App` and its getters (Task 6), `qr::Qr`, `setup::SetupServer`.
- Produces:
  - `draw::draw(app: &App, canvas: &mut Canvas, setup_url: Option<&str>, now_ms: u64)`; `draw::shown(app, now_ms) -> Shown` (what changed, as Sonos, to skip redraws); `draw::row_text(fonts: &Fonts, text: &str, width: f32) -> String` (cut with `…`; empty → `"Unknown"`).
  - Playing: Sonos's constants (`ART_CENTRE (240, 250)`, `ART_R 96`, rows at y 52/82/114), Volume at Sonos's left spot, Previous `(148, 396)`, PlayPause `(240, 422)`, Next `(332, 396)`, Menu `(400, 330)`, Players at Sonos's right spot `(418, 250)`; the selected control circled. No art → a note mark.
  - Lists and menu: `look::drum_ends` with `‹ Back` drawn as the Get apps pill (copy `pill_button` from `crates/launcher/src/render.rs`), headings in grey and not selectable, a large letter for 600 ms after a fast jump.
  - Setup: the QR of `setup_url` (`Qr::image`, 4 px a module) with "Scan to sign in to Music Assistant" above; `look::status` for Finding and Problems.
  - Keyboard: the keys on an arc as in the Wi-Fi page's `ring_keyboard` (branch `ccr-d7dff9da-b93u6y`, `crates/launcher/src/render.rs`), the text above.
  - `main.rs`: Sonos's `Front`/`Runner`, plus the setup server started while `wants_setup_server()` (its `server` from `found_server()`) and stopped after `done()`, then `app.signed_in(c)` and `worker.set_token(c.token)`. `cargo run -p musicassistant` runs in the browser simulator against a `fake::Server` with a saved token; `-- --setup` starts with no credentials; `-- --real` uses the network.
  - `examples/shots.rs`: PNGs of Setup, Menu, a list, an album, Search with results, Playing, Volume, Players.

- [ ] **Step 1: Write the failing test** `draw::tests::long_and_empty_names_fit` (Review Focus 5): a 200-character title gives a string ending `…` whose width is at most the width given; `""` gives `"Unknown"`; drawing a Playing screen with them leaves every pixel outside the 240 px face circle black.
- [ ] **Step 2: Run** `cargo test -p musicassistant draw` — fails.
- [ ] **Step 3: Implement** `draw.rs`, `main.rs`, `examples/shots.rs`.
- [ ] **Step 4: Run** `cargo test -p musicassistant`, then `cargo run -p musicassistant --example shots -- .work/ma-shots` and look at every PNG: nothing clipped, Back on every list, the six controls on Playing.
- [ ] **Step 5: Commit** `musicassistant: draw the screens and run in the simulator`.

### Task 8: Package, docs and the build for the unit

**Files:**

- Create: `apps/musicassistant/package/app.json`, `package/icon.png`, `apps/musicassistant/README.md`
- Modify: root `README.md`

**Interfaces:**

- Produces: `app.json` `{"id": "musicassistant", "name": "Music Assistant", "version": "0.1.0", "exec": "bin/musicassistant", "devices": ["diamond3"], "summary": "Browse and play your Music Assistant library on any player"}`.

- [ ] **Step 1: Make** `icon.png` in the size and style of `apps/sonos/package/icon.png` (a plain music note in the launcher's accent; no Music Assistant logo).
- [ ] **Step 2: Write** `README.md` in Sonos's shape: state ("Built and tested on a computer against a made-up server. Not yet tried on a unit."), using it (setup with the token, menu, lists and Back, playing screen and its six controls, players), build and install commands, and limits (one-year token, plain HTTP on the LAN, no queueing, remote mode in #47). Root `README.md`: a status row `| Music Assistant app | Built and tested on a computer. Not yet tried on a unit. |`, and "the Music Assistant project" among those Nest-Sys is not affiliated with.
- [ ] **Step 3: Run** `sh crates/launcher/build-unit.sh musicassistant musicassistant` — builds a static ARMv7 binary; then `cargo run -p launcher --bin nest-app -- pack apps/musicassistant/package --program .work/surface-target/armv7-unknown-linux-musleabihf/thermostat/musicassistant` — makes `musicassistant-0.1.0.nestapp`. Note the binary's size in the README.
- [ ] **Step 4: Run** the full CI set: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, `pre-commit run --all-files`, `dash crates/launcher/tests/boot/host.sh` — all pass.
- [ ] **Step 5: Commit** `musicassistant: package the app and describe it`.

## On a unit (Erik, later)

Not part of this plan's tasks: setup with a real token, browsing Erik's library, playing on a real player, the player list, memory over an hour, and `tools/launcher/APPS.md`'s "Before calling an app done". The open items in DESIGN.md's last section are answered there.

# Wi-Fi in Settings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Wi-Fi row in the launcher's Settings opens a page that lists nearby networks, joins one with a password typed on the ring, keeps several networks saved, and never loses a saved network to a failed join.

**Architecture:** A new `crates/launcher/src/wifi.rs` holds the saved-network file (`/var/lib/connman/nest-sys.config`), the network types, a `Backend` trait for connman and a `Worker` thread that scans, joins and forgets through it, like Get apps' `Worker` in `getapps.rs`. `keyboard.rs` is the ring keyboard as pure state. `home.rs` gains the Wi-Fi modes and hands work out as `Action::Wifi`; `render.rs` draws them. The simulator runs the worker over a `Fake` backend; the unit over a D-Bus backend (Task 7).

**Tech Stack:** Rust 2021, std only for Tasks 1–6 (`std::sync::mpsc`, `std::fs`, `std::os::unix::fs::PermissionsExt`); one pure-Rust D-Bus crate added in Task 7.

**Spec:** [`tools/launcher/WIFI.md`](WIFI.md). Issue #5 (first part).

## Global Constraints

- Task 0 runs first, on the spare unit, from Erik's PC (a cloud session cannot reach the unit). If its results contradict `WIFI.md`, update `WIFI.md` and this plan before Task 1.
- One pull request, `launcher: add a wi-fi page to settings`, changing `crates/launcher`, `tools/launcher`, `Cargo.toml`, `Cargo.lock` only. Task 0's findings may go first as their own PR, `launcher: record how connman joins wi-fi on the unit`.
- Our file: `/var/lib/connman/nest-sys.config`, mode 600, written to `nest-sys.config.tmp` in the same folder and renamed over it. `nest.config` is read, never written.
- Section keys: `Type = wifi`, `SSID = <lower-case hex>`, `Security = psk|none` (`sae` only if Task 0 shows connman takes it), `Passphrase = ...` (absent for `none`). Section name `[service_ns_<hex SSID>]`.
- Allowed networks: open, WPA/WPA2 personal (`psk`), WPA3 (`sae`) only if Task 0 shows support. Hidden, enterprise (`ieee8021x`) and WEP are left out of every list.
- Password: printable ASCII (0x20–0x7E), 8 to 63 characters for `psk`/`sae`.
- Join timeout 30 s (`JOIN_TIMEOUT_MS = 30_000`) unless Task 0 shows failures take longer.
- A network whose join fails or is cancelled is never left in our file; a section that was there before the join is restored exactly.
- Passwords are never printed (`println!`, `Debug` of a type holding one redacts it).
- The screen stays on while a scan or join runs; the ring stays live throughout.
- Static `armv7-unknown-linux-musleabihf`; the only new crate is Task 7's D-Bus crate, pure Rust.
- Every commit: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, pre-commit clean. Subjects `launcher: ...`, lowercase.

## Review Focus

1. **Passwords with characters a config file cares about** (`=`, `#`, `;`, `[`, leading and trailing spaces, `"`): saved and read back byte for byte, or connman joins with the wrong password. Test `passphrases_survive_any_printable_ascii` in Task 1.
2. **A file edited by hand or by an older launcher** (unknown keys, a `[global]` section, a section with no `SSID`, a missing file): read without failing; what we cannot read is written back unchanged. Test `sections_it_cannot_read_are_kept` in Task 1.
3. **The same network seen more than once** (two access points, 2.4 and 5 GHz, or one open and one secured with the same name): listed once per name and security, at its strongest. Test `nearby_lists_each_network_once_strongest_first` in Task 1.
4. **A saved network whose password changed** (the venue's guest password changed since last visit): a wrong-password failure on a saved network offers Try again; a new password replaces the old one only once it joins. Test `a_new_password_replaces_the_saved_one_only_on_success` in Task 5.
5. **connman missing, restarting or erroring mid-join**: the join ends with "Could not join", the file is restored, the page still answers. Test `backend_errors_end_the_join_and_restore_the_file` in Task 5.

---

### Task 0: Test connman on the unit

Run from Erik's PC, with the spare unit, a phone hotspot as the second
network and `ssh` to the unit. Follow `APPS.md`, "Working on one unit with
others". Keep copies of anything changed and restore them at the end.

**Files:**

- Modify: `tools/launcher/HARDWARE.md` (a "Wi-Fi from a file" entry, replacing "joining Wi-Fi from a file" under "Still open")
- Modify: `tools/launcher/WIFI.md`, this plan (only where results differ)

- [ ] **Step 1: D-Bus and tools.** `ls -l /var/run/dbus/system_bus_socket; which dbus-send connmanctl gdbus busctl`. If `dbus-send` exists: `dbus-send --system --print-reply --dest=net.connman / net.connman.Manager.GetServices`. Record: bus present, connman on it, which tools exist, the properties a wifi service shows (`Name`, `Type`, `Security`, `Strength`, `State`, `Error`, `Immutable`, `IPv4`) and the security names used.
- [ ] **Step 2: Where saved Wi-Fi lives.** `ls -la /var/lib/connman; mount; readlink -f /var/lib/connman`. Record whether it survives a reboot and what is in it (file names only; never commit contents). `grep -rl connman /etc/init.d /nestlabs/etc 2>/dev/null` for anything that rewrites it.
- [ ] **Step 3: Join from a file.** If the phone allows, give the hotspot a password with a space and a backslash in it (it checks the escaping in Task 1). With the unit on home Wi-Fi, write `/var/lib/connman/nest-sys.config` with one section for the hotspot (`Type`, hex `SSID`, `Security = psk`, `Passphrase`). Record: does a service for it appear on D-Bus, is it `Immutable`, does connman join it by itself, only on `net.connman.Service.Connect`, or only when home is gone.
- [ ] **Step 4: Wrong password.** Rewrite the section with a wrong passphrase and `Connect` it. Record the `State` and `Error` values seen and their timing, and whether the unit returns to home by itself.
- [ ] **Step 5: Forget.** Delete the section (rewrite the file without it). Record whether the service goes and the unit leaves the hotspot.
- [ ] **Step 6: Reboot.** Both networks saved, hotspot off: reboot; back on home? Then, with the hotspot on and home out of reach (carry the unit away, or switch the home access point off; never edit `nest.config`): does it join the hotspot by itself?
- [ ] **Step 7: Scan.** `net.connman.Technology.Scan` on `/net/connman/technology/wifi` while connected: works? How long?
- [ ] **Step 8: Restore and record.** Remove `nest-sys.config`, confirm the unit is on home Wi-Fi as before. Write the findings in `HARDWARE.md` ([verified], date, no names, addresses or passwords). If Step 1 shows no D-Bus, or Steps 3–5 fail, stop and bring the results to Erik: the design changes (approach B in `WIFI.md`) before any code.
- [ ] **Step 9: Commit.**

```bash
git add tools/launcher/HARDWARE.md tools/launcher/WIFI.md tools/launcher/WIFI_PLAN.md
git commit -m "launcher: record how connman joins wi-fi on the unit"
```

### Task 1: The saved-network file and network types

**Files:**

- Create: `crates/launcher/src/wifi.rs`
- Modify: `crates/launcher/src/lib.rs` (`pub mod wifi;`)
- Test: in `wifi.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**

- Produces:
  - `pub enum Security { Open, Psk, Sae }` with `fn from_connman(s: &str) -> Option<Security>` (`"none"`, `"psk"`, `"sae"`; anything else `None`, i.e. not allowed) and `fn as_connman(self) -> &'static str`; `fn min_password(self) -> usize` (0, 8, 8).
  - `pub struct Saved { pub ssid: Vec<u8>, pub security: Security, pub passphrase: Option<String>, pub from_nest: bool }`, `Debug` redacting the passphrase.
  - `pub struct SavedFile { sections: Vec<Section> }` (private `enum Section { Ours(Saved), Other(String) }`) with `pub fn parse(text: &str) -> SavedFile`, `pub fn render(&self) -> String`, `pub fn networks(&self) -> Vec<Saved>`, `pub fn put(&mut self, s: Saved)` (replaces the section with the same `ssid`, else appends), `pub fn remove(&mut self, ssid: &[u8]) -> Option<Saved>`.
  - `pub fn read_saved(dir: &Path) -> (SavedFile, Vec<Saved>)`: our file (missing = empty) and the networks in `nest.config` (`from_nest: true`).
  - `pub fn write_saved(dir: &Path, file: &SavedFile) -> std::io::Result<()>`: tmp, mode 600, rename.
  - `pub struct Network { pub ssid: Vec<u8>, pub name: String, pub security: Security, pub strength: u8, pub saved: bool, pub connected: bool }` (`name` is `String::from_utf8_lossy(&ssid)`).
  - `pub fn nearby(found: Vec<Network>, saved: &[Saved]) -> Vec<Network>`: one per `(ssid, security)`, the strongest, `saved` set from `saved`, sorted connected first then by strength descending, hidden (empty `ssid`) left out.
  - `pub const CONNMAN_DIR: &str = "/var/lib/connman"; pub const OUR_FILE: &str = "nest-sys.config"; pub const NEST_FILE: &str = "nest.config";`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_saved_network_round_trips() {
    let mut f = SavedFile::parse("");
    f.put(Saved { ssid: b"Venue".to_vec(), security: Security::Psk, passphrase: Some("c0ffee12".into()), from_nest: false });
    let text = f.render();
    assert!(text.contains("[service_ns_56656e7565]"));
    assert!(text.contains("SSID = 56656e7565"));
    assert!(text.contains("Security = psk"));
    assert_eq!(SavedFile::parse(&text).networks()[0].passphrase.as_deref(), Some("c0ffee12"));
}

#[test]
fn passphrases_survive_any_printable_ascii() {
    for p in ["a=b#c;d[e]", "  spaced  ", "\"quoted\"", "~`!@$%^&*()_+{}|:<>?"] {
        let mut f = SavedFile::parse("");
        f.put(Saved { ssid: b"x".to_vec(), security: Security::Psk, passphrase: Some(p.into()), from_nest: false });
        assert_eq!(SavedFile::parse(&f.render()).networks()[0].passphrase.as_deref(), Some(p));
    }
}

#[test]
fn sections_it_cannot_read_are_kept() {
    let text = "[global]\nName = x\n\n[service_odd]\nType = ethernet\n";
    let mut f = SavedFile::parse(text);
    assert!(f.networks().is_empty());
    f.put(Saved { ssid: b"a".to_vec(), security: Security::Open, passphrase: None, from_nest: false });
    let out = f.render();
    assert!(out.starts_with(text.trim_end()));
    assert!(out.contains("Security = none") && !out.contains("Passphrase"));
}

#[test]
fn put_replaces_and_remove_forgets() { /* put "a" psk "11111111", put "a" psk "22222222": one network, "22222222"; remove(b"a") returns it, networks() empty */ }

#[test]
fn non_utf8_names_are_kept_as_bytes() { /* ssid [0xff, 0x41]: render has SSID = ff41, parse gives the same bytes */ }

#[test]
fn nearby_lists_each_network_once_strongest_first() {
    let n = |s: &str, sec, st| Network { ssid: s.into(), name: s.into(), security: sec, strength: st, saved: false, connected: false };
    let list = nearby(vec![n("A", Security::Psk, 40), n("B", Security::Open, 70), n("A", Security::Psk, 80), n("A", Security::Open, 30), n("", Security::Psk, 99)], &[]);
    let got: Vec<(&str, u8)> = list.iter().map(|x| (x.name.as_str(), x.strength)).collect();
    assert_eq!(got, [("A", 80), ("B", 70), ("A", 30)]);
}

#[test]
fn write_saved_is_private_and_whole() { /* tempfile dir: write_saved, mode & 0o777 == 0o600, no .tmp left, read_saved gives it back; a nest.config there shows up with from_nest */ }
```

Fill in the bodies marked `/* */` as described, in the style of the others.

- [ ] **Step 2: Run** `cargo test -p launcher --locked wifi::` — FAIL (module missing).
- [ ] **Step 3: Implement** the interfaces above in `wifi.rs`. The parser splits on lines starting `[`; a section is `Ours` only if it is `[service_*]` with `Type = wifi`, a hex `SSID` and an allowed `Security`; keys split at the first `=`, the spaces around it trimmed. connman reads the file with GLib's key-file parser, which drops spaces at either end of a value and decodes escapes, so values are written escaped as it expects: `\\` for a backslash, `\s` for each space at the start or end, `\n`, `\t`, `\r`; and read back by decoding the same. `Other` keeps the section's raw text.
- [ ] **Step 4: Run** `cargo test -p launcher --locked wifi::` — PASS; clippy clean.
- [ ] **Step 5: Commit** `git add crates/launcher/src/wifi.rs crates/launcher/src/lib.rs && git commit -m "launcher: read and write saved wi-fi networks"`

### Task 2: The ring keyboard

**Files:**

- Create: `crates/launcher/src/keyboard.rs`; Modify: `crates/launcher/src/lib.rs`
- Test: in `keyboard.rs`

**Interfaces:**

- Produces:
  - `pub enum Key { Char(char), Delete, Done, NextSet }`
  - `pub const SETS: [&[Key]; 4]`, each followed by `Delete, Done, NextSet`: lower case `a`–`z`; upper case `A`–`Z`; digits `0`–`9`, space and `. - _ @ ! # $ % & * + = ?`; the other 19 symbols (`"` `'` `(` `)` `,` `/` `:` `;` `<` `>` `[` `\` `]` `^` `` ` `` `{` `|` `}` `~`). Four sets, not the design's three, so that each fits in half a turn (_call_).
  - `pub struct Keyboard { pub set: usize, pub at: usize, pub text: String, pub min: usize }` with `pub fn new(min: usize, text: String) -> Keyboard`, `pub fn turn(&mut self, detents: i32)` (moves `at` by `detents`, wrapping round the set, _call_: the keys sit round the ring), `pub fn key(&self) -> Key`, `pub fn click(&mut self) -> Typed` where `pub enum Typed { Typed, Deleted, NextSet, Done, Refused }`, `pub fn done_ready(&self) -> bool` (`text.len() >= min`).
  - `pub const MAX_PASSWORD: usize = 63;`

- [ ] **Step 1: Write the failing tests:** `every_printable_ascii_character_is_in_one_set` (the four sets' `Char`s together are exactly 0x20..=0x7E, once each); `a_click_types_and_delete_removes`; `turning_wraps_round_the_set`; `next_set_keeps_the_text_and_starts_at_the_first_key`; `done_is_refused_until_min_and_typing_stops_at_63` (`Keyboard::new(8, "1234567".into())`: on `Done` click → `Refused`; one more char → `Done`; with 63 chars a `Char` click → `Refused`, text unchanged); `each_set_fits_in_half_a_turn` (`SETS[i].len() <= 30`: 60 detents a turn).
- [ ] **Step 2: Run** `cargo test -p launcher --locked keyboard::` — FAIL.
- [ ] **Step 3: Implement** `keyboard.rs` per the interfaces.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `launcher: add a ring keyboard`

### Task 3: The Wi-Fi page as state

**Files:**

- Modify: `crates/launcher/src/home.rs` (row, modes, handling, `tick`), `crates/launcher/src/lib.rs` (`Launcher::wifi_report`)
- Test: in `home.rs`

**Interfaces:**

- Consumes: Task 1's `Network`, `Saved`, `Security`; Task 2's `Keyboard`, `Typed`.
- Produces (in `wifi.rs`, so Task 5 shares them):
  - `pub enum Command { Scan, Join { network: Saved, new: bool }, Cancel, Forget(Vec<u8>) }`
  - `pub enum Report { Nearby(Vec<Network>), Saved(Vec<Saved>), Current(Option<Current>), Joined(Result<Current, JoinError>) }`
  - `pub struct Current { pub ssid: Vec<u8>, pub name: String, pub address: Option<String> }`
  - `pub enum JoinError { WrongPassword, OutOfRange, Cancelled, Other(String) }` with `fn text(&self) -> &str`: "Wrong password", "Out of range", "Cancelled", "Could not join".
- Produces (in `home.rs`):
  - `Row::Wifi`, placed before `Row::Back`; `ROWS: [Row; 7]`.
  - `Action::Wifi(wifi::Command)`.
  - `pub struct WifiView { pub current: Option<Current>, pub nearby: Vec<Network>, pub saved: Vec<Saved>, pub scanning: bool, pub joining: bool }`, `Home.wifi: WifiView`.
  - Modes: `Mode::Wifi { row: usize }` (rows: nearby…, "Saved networks…", "Back"); `Mode::SavedList { row: usize, confirm: bool }` (saved…, "Back"); `Mode::Keyboard { network: Network, keyboard: Keyboard }`; `Mode::Joining { network: Network, password: Option<String> }`; `Mode::Joined { network: Network, result: Result<Current, JoinError>, password: Option<String>, again: bool }` (`again`: Try again chosen rather than Back).
  - `pub fn wifi_report(&mut self, r: wifi::Report)` on `Home`, and `Launcher::wifi_report` passing through.

Behaviour (each a test, names below):

- Settings' Wi-Fi row: click → `Mode::Wifi { row: 0 }` and `Action::Wifi(Command::Scan)`; `scanning = true` until `Report::Nearby`.
- Click a nearby network: saved or `Open` → `Mode::Joining` and `Action::Wifi(Join { network, new: !saved })`; else → `Mode::Keyboard` with `Keyboard::new(security.min_password(), String::new())`.
- In the keyboard, `Typed::Done` → `Mode::Joining` and `Join { new: true, passphrase: Some(text) }`; hold → back to `Mode::Wifi` on that network's row.
- `Report::Joined(Ok)` → `Mode::Joined`, a click → `Mode::Wifi`. `Err(e)` → `Mode::Joined` with Try again focused; Try again → `Mode::Keyboard` with the typed password kept (for a network saved in our file: an empty keyboard, `Join { new: true }` on Done; for one Nest saved, only Back is offered, since our file must not hold a second section for it).
- Hold in `Joining` → `Action::Wifi(Cancel)`; the mode stays until `Report::Joined(Err(Cancelled))`.
- `SavedList`: `from_nest` rows show but a click does nothing; a click on another → `confirm`; for the current network a second click is needed (`confirm` then click → `Forget`); turning clears `confirm`.
- `tick`: the screen stays on while `scanning || joining`.
- Leaving `Mode::Wifi` by hold → `Mode::Settings` on the Wi-Fi row.

- [ ] **Step 1: Write the failing tests:** `wifi_row_opens_the_page_and_scans`, `an_open_or_saved_network_joins_at_once`, `a_locked_network_opens_the_keyboard`, `done_joins_with_the_typed_password`, `a_failed_join_offers_try_again_with_the_password_kept`, `a_hold_while_joining_cancels`, `forgetting_the_current_network_asks_twice`, `nest_saved_networks_cannot_be_forgotten`, `the_screen_stays_on_while_joining`, `a_hold_leaves_the_page_for_settings`. Use the existing test helpers in `home.rs` (`app(...)`, `Home::new`) and feed events with `h.handle(...)`.
- [ ] **Step 2: Run** `cargo test -p launcher --locked home::` — FAIL.
- [ ] **Step 3: Implement** in `home.rs`, following `on_settings`/`on_get_apps`: one `on_wifi`, `on_saved_list`, `on_keyboard`, `on_joining`, `on_joined`. The keyboard takes raw `Event::Turn(detents)` (not `self.gear`): one detent per key. Sounds: `Tick` per key moved, `Click` per click, `End` for `Typed::Refused`. Update the existing Settings tests that count rows (`row: 5` for Back becomes `row: 6`).
- [ ] **Step 4: Run** `cargo test -p launcher --locked` — PASS; clippy clean.
- [ ] **Step 5: Commit** `launcher: add the wi-fi page's state`

### Task 4: Drawing the Wi-Fi page

**Files:**

- Modify: `crates/launcher/src/render.rs`

**Interfaces:**

- Consumes: Task 3's modes and `WifiView`.

- [ ] **Step 1: Implement** in `render.rs`, in the style of `settings` and `get_apps` (`drum_ends`, `hint`, `status`, `nest_ui::look` colours only):
  - The Settings row text for `Row::Wifi`: "Wi-Fi" and the current network's name, or "Not connected".
  - `Mode::Wifi`: title "Wi-Fi"; a top line with the current name and address; the rows as a drum: name, a lock for `Psk`/`Sae`, 1–3 bars for strength (`< 35`, `< 70`, else), "Saved" mark; "Scanning…" hint while `scanning` and no rows yet.
  - `Mode::SavedList`: names, "Nest" on `from_nest`, hint "Click again to forget" while `confirm`.
  - `Mode::Keyboard`: the current set's keys on an arc along the edge, the key at the top large in `ACCENT`, the text in the middle in plain text with a cursor, `Done` dimmed (`DIM2`) while `!done_ready()`.
  - `Mode::Joining`: `status(canvas, "Connecting…", name)`, hint "Hold to cancel".
  - `Mode::Joined`: "Connected" and the address, or `JoinError::text()` in `RED` with "Try again" / "Back".
- [ ] **Step 2: Check** `cargo test --workspace --locked` and clippy pass (render has no tests of its own; Task 6 checks it in the simulator).
- [ ] **Step 3: Commit** `launcher: draw the wi-fi page and keyboard`

### Task 5: The Wi-Fi worker

**Files:**

- Modify: `crates/launcher/src/wifi.rs`
- Test: in `wifi.rs`

**Interfaces:**

- Consumes: Task 1's file functions, Task 3's `Command`, `Report`, `Current`, `JoinError`.
- Produces:
  - `pub enum Link { Idle, Connecting, Ready(Option<String>), Failed(JoinError) }`
  - `pub trait Backend { fn scan(&mut self) -> Result<Vec<Network>, String>; fn current(&mut self) -> Option<Current>; fn connect(&mut self, ssid: &[u8], security: Security) -> Result<(), String>; fn link(&mut self, ssid: &[u8], security: Security) -> Link; fn disconnect(&mut self, ssid: &[u8]); }`
  - `pub struct Worker` with `pub fn spawn(backend: Box<dyn Backend + Send>, dir: PathBuf, clock: fn() -> u64) -> Worker`, `pub fn send(&self, c: Command)`, `pub fn try_recv(&self) -> Option<Report>`, as `getapps::Worker`.
  - `pub struct Fake { pub networks: Vec<(Network, Option<String>)>, ... }` implementing `Backend` (a network joins when the passphrase in our file matches its `Option<String>`; `None` = open; a name in `networks` with strength 0 is out of range), for tests and the simulator.
  - `pub const JOIN_TIMEOUT_MS: u64 = 30_000; pub const POLL_MS: u64 = 500;`

Join, in the worker: if `new`, remember the section our file had for that `ssid` (or none), `put` the new one and `write_saved`; `connect`; poll `link` every `POLL_MS` while checking the inbox for `Cancel`, until `Ready`, `Failed`, `Cancel` or `JOIN_TIMEOUT_MS`. On anything but `Ready`: if `new`, put back the remembered section (or remove it) and `write_saved`. Report `Joined`, then `Saved` and `Current`. `Forget`: `remove`, `write_saved`, `disconnect` if current, report `Saved`. `Scan`: report `Nearby(nearby(scan, saved))` and `Current`.

- [ ] **Step 1: Write the failing tests** (with `Fake`, a `tempfile` dir and a clock that advances): `a_join_saves_the_network_and_reports_the_address`; `a_wrong_password_is_not_saved`; `a_new_password_replaces_the_saved_one_only_on_success` (saved "old12345", join with "bad12345" fails: the file still holds "old12345"; join with "new12345" succeeds: it holds "new12345"); `a_cancel_ends_the_join_and_restores_the_file`; `a_join_that_never_finishes_times_out`; `backend_errors_end_the_join_and_restore_the_file` (`connect` returns `Err`: `Joined(Err(Other(_)))`, file as before); `forget_removes_and_leaves_nest_config_alone`.
- [ ] **Step 2: Run** `cargo test -p launcher --locked wifi::` — FAIL.
- [ ] **Step 3: Implement** the worker and `Fake`.
- [ ] **Step 4: Run** — PASS; clippy clean.
- [ ] **Step 5: Commit** `launcher: add the wi-fi worker`

### Task 6: The page in the simulator

**Files:**

- Modify: `crates/launcher/src/bin/launcher-sim.rs`

- [ ] **Step 1: Implement:** spawn `wifi::Worker` over a `Fake` with four networks (an open "Cafe", a `Psk` "Venue" with password "letmein123", a `Psk` "Neighbour" out of range, and the current "Home"), its `dir` a folder under the simulator's apps folder (`.wifi/`); pass `Action::Wifi` commands to it and its reports to `Launcher::wifi_report`, the same way the loop does Get apps' `Action::Work`.
- [ ] **Step 2: Check by hand:** `cargo run -p launcher --bin launcher-sim`, open `http://127.0.0.1:8480`: Settings → Wi-Fi lists the networks; "Venue" with a wrong password shows "Wrong password" and Try again keeps the text; with "letmein123" it connects and shows under Saved networks; forgetting "Home" asks twice; hold leaves each page. Take a screenshot of the page and of the keyboard for the PR.
- [ ] **Step 3: Commit** `launcher: try the wi-fi page in the simulator`

### Task 7: connman over D-Bus on the unit

**Files:**

- Create: `crates/launcher/src/wifi/connman.rs` (make `wifi.rs` into `wifi/mod.rs` if that is tidier), `#[cfg(target_os = "linux")]`
- Modify: `crates/launcher/Cargo.toml`, `Cargo.lock`, `crates/launcher/src/bin/nest-launcher.rs`

**Interfaces:**

- Consumes: Task 5's `Backend`, `Worker`, `Link`; Task 0's findings (property and error names, timings).
- Produces: `pub struct Connman` implementing `Backend`; `pub fn Connman::open() -> Result<Connman, String>`.

- [ ] **Step 1: Pick the D-Bus crate:** `zbus` (blocking API, default features off where possible) or `rustbus`, whichever builds with `sh crates/launcher/build-unit.sh` and adds least to `build/nest-launcher-armv7`. Record the size before and after in the commit body.
- [ ] **Step 2: Implement `Connman`** with what Task 0 found: `scan` = `Technology.Scan` on `/net/connman/technology/wifi` then `Manager.GetServices`, keeping `Type = wifi` services with an allowed `Security` (`Strength` → `strength`, `State` `ready`/`online` → `connected`); `connect` = `Service.Connect` on the service whose `Name`/SSID and security match (wait up to a few seconds for it to appear after our file is written); `link` from the service's `State` and `Error` (`invalid-key` → `WrongPassword`, service gone → `OutOfRange`, other `failure` → `Other`); `current` from the connected service and its `IPv4.Address`; `disconnect` = `Service.Disconnect`.
- [ ] **Step 3: Wire it** in `nest-launcher.rs`: `Worker::spawn(Box::new(Connman::open()?), CONNMAN_DIR.into(), ...)`; if `open` fails, log once and use a backend whose every call fails, so the page shows "Could not join" rather than the launcher stopping. Log joins as `nest-launcher: wi-fi: joined <name>` / `failed <name>: <error>`, never a password.
- [ ] **Step 4: Check:** `cargo test --workspace --locked`, clippy, `sh crates/launcher/build-unit.sh` succeeds.
- [ ] **Step 5: Commit** `launcher: join wi-fi through connman on the unit`

### Task 8: On the unit, and the notes

**Files:**

- Modify: `tools/launcher/WIFI.md` (status: built, and "As built" where it changed), `tools/launcher/PLAN.md` (the Later line and "Wi-Fi is set over SSH for now"), `tools/launcher/HARDWARE.md`

- [ ] **Step 1: On the spare,** from Erik's PC, with `install-unit.sh` and the hotspot, go through `WIFI.md`, "Before calling it done": join with a typed password; a wrong password (home kept); forget the hotspot; reboot with both saved; home out of reach. The ring answers throughout; `/var/lib/connman/nest-sys.config` is mode 600; no password in `logread`.
- [ ] **Step 2: Record** the results in `HARDWARE.md`, separately from host tests; update `WIFI.md` and `PLAN.md`.
- [ ] **Step 3: Commit** `launcher: note the wi-fi page as tried on a unit`
- [ ] **Step 4: Comment on issue #5:** first part done (link the PR), the setup app still open.

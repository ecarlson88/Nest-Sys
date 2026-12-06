# Local Time for Apps Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The launcher finds the unit's time zone (manual, unit, network, UTC), shows it in Settings, and hands `TZ`, `NEST_TZ_NAME` and `NEST_SCREEN_OFF` to every app it starts; `nest-ui` gives apps local time from them.

**Architecture:** `nest-ui` gains `clock.rs` (POSIX TZ rules, UTC to local, 12-hour formatting) and `env.rs` (reading the variables). The launcher gains a generated zone table (`zones.tsv` + `zones.rs`), `time.rs` (where the zone comes from: `/etc/localtime`, the IP lookup over a hand-written HTTP/1.0 GET), new fields in `state.rs`, a Time zone row in `home.rs`/`render.rs`, and passes the variables in `run.rs`. The lookup runs on its own thread in `nest-launcher.rs`.

**Tech Stack:** Rust 2021, std only for the new code (`TcpStream`, `std::sync::mpsc`); `serde_json` (already a dependency) for the reply and `state.json`. A dash script for the table.

**Spec:** [`tools/launcher/TIME.md`](TIME.md); the app that needs it, [`apps/timer/DESIGN.md`](../../apps/timer/DESIGN.md).

## Global Constraints

- One pull request, `launcher: ...`, changing `crates/launcher`, `crates/nest-ui`, `tools/launcher` only. No app changes; every app keeps building and passing.
- Source order: manual, then unit, then network, then UTC (`TZ=UTC0`, Settings "Not set").
- Lookup: `GET /json?fields=timezone` to `ip-api.com:80`, plain HTTP; connect and read limit 5 s each; reply capped at 4096 bytes; the name used only if in the table; retry every 5 min until one success per boot.
- `state.json` new keys: `"tz"` (manual zone name, absent when automatic), `"tz_found"` (`{ "name": ..., "rule": ..., "from": "unit" | "network" }`). Unknown or malformed values are ignored.
- Variables: `TZ` (POSIX rule, or `UTC0`), `NEST_TZ_NAME` (zone name, unset when none), `NEST_SCREEN_OFF` (seconds, or `never`).
- Clock "set" means at or after 2025-01-01T00:00:00Z (`1_735_689_600`).
- Static `armv7-unknown-linux-musleabihf`; no new crates.
- Every commit: `cargo test --workspace --locked`, `cargo clippy --workspace --locked --all-targets -- -D warnings`, pre-commit (rustfmt, prettier, markdownlint) clean. Subjects `launcher: ...` or `nest-ui: ...`, lowercase.

## Review Focus

1. **Rules with quoted names and odd offsets** (`<+0530>-5:30`, `<-03>3`, `IST-5:30`): offsets must come out right, not fail. Test `parses_quoted_names_and_minutes` in Task 1.
2. **Southern-hemisphere daylight saving** (`AEST-10AEDT,M10.1.0,M4.1.0/3`): summer spans the new year. Test `southern_summer_wraps_the_year` in Task 1.
3. **A hostile or broken lookup reply** (HTTP 500, no body, 1 MB body, a name not in the table, `../etc`): ignored, launcher unaffected. Test `lookup_reply_rejects_bad_answers` in Task 3.
4. **A `state.json` from an older launcher, or edited by hand** (no `tz`, `"tz": 5`, `"tz_found": {"name": "Mars/Base"}`): loads, falls through to the next source. Test `unknown_zones_in_state_are_ignored` in Task 4.
5. **No network at boot, for ever**: the boot app starts at once with the cached or UTC zone; nothing waits on the lookup. Test `resolve_never_waits_on_the_network` in Task 3 (resolution is a pure function of state and files).

---

### Task 1: nest-ui: local time from a POSIX TZ rule

**Files:**

- Create: `crates/nest-ui/src/clock.rs`
- Modify: `crates/nest-ui/src/lib.rs` (add `pub mod clock;`)

**Interfaces:**

- Produces:
  - `pub struct Zone` (parsed rule; `Clone, Debug, PartialEq`)
  - `impl Zone { pub fn parse(rule: &str) -> Option<Zone>; pub fn utc() -> Zone; pub fn offset_s(&self, utc_s: i64) -> i32; pub fn local(&self, utc_s: i64) -> Local; }` (`offset_s` is seconds east of UTC, so `CST6` gives `-21600`)
  - `pub struct Local { pub year: i32, pub month: u8, pub day: u8, pub weekday: u8, pub hour: u8, pub minute: u8, pub second: u8 }` (`month` 1-12, `weekday` 0 = Sunday; `Clone, Copy, Debug, PartialEq, Eq`)
  - `pub const SET_AFTER_S: i64 = 1_735_689_600;` and `pub fn is_set(utc_s: i64) -> bool`
  - `pub fn hm_12(hour: u8, minute: u8) -> String` (`"2:07 PM"`, `"12:00 AM"`, `"12:30 PM"`)
  - `pub fn date_short(l: &Local) -> String` (`"Sat, Dec 6"`)

- [ ] **Step 1: Write the failing tests** in `clock.rs`'s `mod tests`:

```rust
const CHI: &str = "CST6CDT,M3.2.0,M11.1.0";
#[test] fn utc_and_plain_offsets() {
    assert_eq!(Zone::utc().offset_s(0), 0);
    assert_eq!(Zone::parse("UTC0").unwrap().offset_s(0), 0);
    assert_eq!(Zone::parse("JST-9").unwrap().offset_s(0), 9 * 3600);
}
#[test] fn chicago_switches_at_2am_local() {
    let z = Zone::parse(CHI).unwrap();
    // 2026-03-08 07:59:59Z is 01:59:59 CST; one second later is 03:00 CDT.
    assert_eq!(z.offset_s(1_772_956_799), -6 * 3600);
    assert_eq!(z.offset_s(1_772_956_800), -5 * 3600);
    // 2026-11-01 06:59:59Z is 01:59:59 CDT; then 01:00 CST.
    assert_eq!(z.offset_s(1_793_516_399), -5 * 3600);
    assert_eq!(z.offset_s(1_793_516_400), -6 * 3600);
}
#[test] fn parses_quoted_names_and_minutes() {
    assert_eq!(Zone::parse("<+0530>-5:30").unwrap().offset_s(0), 5 * 3600 + 1800);
    assert_eq!(Zone::parse("<-03>3").unwrap().offset_s(0), -3 * 3600);
    assert_eq!(Zone::parse("IST-5:30").unwrap().offset_s(0), 19_800);
}
#[test] fn southern_summer_wraps_the_year() {
    let z = Zone::parse("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
    assert_eq!(z.offset_s(1_767_225_600), 11 * 3600); // 2026-01-01Z: summer
    assert_eq!(z.offset_s(1_782_864_000), 10 * 3600); // 2026-07-01Z: winter
}
#[test] fn rejects_malformed_rules() {
    for bad in ["", "CST", "CST6CDT,M13.1.0,M11.1.0", "C6", "<+05", "CST6CDT,M3.2.0"] {
        assert_eq!(Zone::parse(bad), None, "{bad}");
    }
}
#[test] fn local_fields_and_formats() {
    let l = Zone::parse(CHI).unwrap().local(1_796_588_820); // 2026-12-06 20:27Z
    assert_eq!((l.year, l.month, l.day, l.weekday, l.hour, l.minute), (2026, 12, 6, 0, 14, 27));
    assert_eq!(hm_12(14, 7), "2:07 PM");
    assert_eq!(hm_12(0, 0), "12:00 AM");
    assert_eq!(hm_12(12, 30), "12:30 PM");
    assert_eq!(date_short(&l), "Sun, Dec 6");
}
#[test] fn clock_set_only_after_2025() {
    assert!(!is_set(0));
    assert!(!is_set(946_684_800)); // 2000
    assert!(is_set(SET_AFTER_S));
}
```

- [ ] **Step 2: Run and see them fail:** `cargo test -p nest-ui clock` (does not compile: `Zone` undefined).
- [ ] **Step 3: Implement `clock.rs`.** Rules as POSIX TZ: `std offset [dst [offset] [,start[/time],end[/time]]]`, names alphabetic (3+) or `<...>`, offsets `[+-]hh[:mm[:ss]]` west-positive, dst offset defaulting to std minus 1 h. Only `Mm.w.d` rule dates are needed (the table has no `Jn`/`n`); reject others. Transition time defaults to 02:00 and may be negative or over 24 h. A rule with a DST name but no dates is rejected (the table never has one). Days from civil date by the days-from-epoch algorithm (Hinnant), no dependency. Module doc says what it is for and that it reads no clock.
- [ ] **Step 4: Run:** `cargo test -p nest-ui clock`. Expected: all pass.
- [ ] **Step 5: Commit** `nest-ui: add local time from posix tz rules` (`git add crates/nest-ui/src/clock.rs crates/nest-ui/src/lib.rs`).

### Task 2: nest-ui: read what the launcher hands an app

**Files:**

- Create: `crates/nest-ui/src/env.rs`
- Modify: `crates/nest-ui/src/lib.rs` (`pub mod env;`)

**Interfaces:**

- Consumes: `clock::Zone` (Task 1).
- Produces:
  - `pub const SCREEN_OFF_DEFAULT_S: u64 = 60;`
  - `pub fn screen_off_s(value: Option<&str>) -> Option<u64>` (`None` means never; unset or malformed gives `Some(60)`; `"0"` is malformed)
  - `pub fn zone(value: Option<&str>) -> Zone` (UTC when unset or malformed)
  - `pub fn screen_off_from_env() -> Option<u64>`, `pub fn zone_from_env() -> Zone`, `pub fn zone_name_from_env() -> Option<String>` (thin wrappers over `std::env::var`, untested)

- [ ] **Step 1: Failing tests** in `env.rs`:

```rust
#[test] fn screen_off_values() {
    assert_eq!(screen_off_s(Some("30")), Some(30));
    assert_eq!(screen_off_s(Some("never")), None);
    for v in [None, Some(""), Some("0"), Some("-5"), Some("soon")] {
        assert_eq!(screen_off_s(v), Some(60), "{v:?}");
    }
}
#[test] fn zone_values() {
    assert_eq!(zone(Some("JST-9")).offset_s(0), 9 * 3600);
    assert_eq!(zone(None), Zone::utc());
    assert_eq!(zone(Some("garbage")), Zone::utc());
}
```

- [ ] **Step 2: Run:** `cargo test -p nest-ui env`, expect compile failure.
- [ ] **Step 3: Implement** the functions above.
- [ ] **Step 4: Run** `cargo test -p nest-ui env`, expect pass.
- [ ] **Step 5: Commit** `nest-ui: read the launcher's time zone and screen-off`.

### Task 3: launcher: the zone table and where the zone comes from

**Files:**

- Create: `tools/launcher/zones.sh` (generator), `crates/launcher/src/zones.tsv` (generated, committed), `crates/launcher/src/zones.rs`, `crates/launcher/src/time.rs`
- Modify: `crates/launcher/src/lib.rs` (`pub mod time; pub mod zones;`)

**Interfaces:**

- Consumes: `nest_ui::clock::Zone::parse` (Task 1).
- Produces (`zones.rs`):
  - `pub fn rule_of(name: &str) -> Option<&'static str>`
  - `pub const SHORT: &[(&str, &str)]` — Settings' list as `(label, name)`, in this order: `("US Eastern","America/New_York"), ("US Central","America/Chicago"), ("US Mountain","America/Denver"), ("Arizona","America/Phoenix"), ("US Pacific","America/Los_Angeles"), ("Alaska","America/Anchorage"), ("Hawaii","Pacific/Honolulu"), ("Atlantic","America/Halifax"), ("Newfoundland","America/St_Johns"), ("Mexico City","America/Mexico_City"), ("São Paulo","America/Sao_Paulo"), ("Buenos Aires","America/Argentina/Buenos_Aires"), ("UK","Europe/London"), ("Ireland","Europe/Dublin"), ("Portugal","Europe/Lisbon"), ("Central Europe","Europe/Berlin"), ("Eastern Europe","Europe/Athens"), ("Moscow","Europe/Moscow"), ("South Africa","Africa/Johannesburg"), ("Gulf","Asia/Dubai"), ("India","Asia/Kolkata"), ("China","Asia/Shanghai"), ("Japan","Asia/Tokyo"), ("Korea","Asia/Seoul"), ("Singapore","Asia/Singapore"), ("Australia West","Australia/Perth"), ("Australia East","Australia/Sydney"), ("Queensland","Australia/Brisbane"), ("New Zealand","Pacific/Auckland")`
  - `pub fn label(name: &str) -> String` (SHORT's label, else the name's last part with `_` as space: `"Kolkata"`)
- Produces (`time.rs`):
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum From { Manual, Unit, Network }` with `fn key(self) -> &'static str` (`"manual"`, `"unit"`, `"network"`) and `fn parse(&str) -> Option<From>`
  - `#[derive(Clone, Debug, PartialEq)] pub struct Found { pub name: Option<String>, pub rule: String, pub from: From }`
  - `pub fn from_localtime(path: &Path) -> Option<Found>` (TZif v2+: the rule is the text between the last two `\n`; it must parse; `name` from the symlink target after `zoneinfo/` when it is in the table; `from: Unit`)
  - `pub fn lookup_reply(bytes: &[u8]) -> Option<String>` (status line `HTTP/1.x 200`, body JSON `{"timezone": name}`, name in table)
  - `pub fn lookup(timeout: Duration) -> Result<String, String>` (the request, `Host: ip-api.com`, `Connection: close`, 4096-byte cap; untested network wrapper)
  - `pub fn resolve(manual: Option<&str>, found: Option<&Found>) -> Option<Found>` (manual valid → `Found { from: Manual }`; else `found` if its rule parses; else `None`)

- [ ] **Step 1: Write the generator** `tools/launcher/zones.sh` (dash): for each name in `/usr/share/zoneinfo/zone1970.tab` plus `America/Phoenix`, `Pacific/Honolulu` and any other SHORT name it lacks, print `name<TAB>rule` from the TZif footer (`tail -n 1`), sorted; refuse to write when a footer is empty. Run it: `sh tools/launcher/zones.sh > crates/launcher/src/zones.tsv`; expect about 310 lines, `America/Chicago`, a tab, `CST6CDT,M3.2.0,M11.1.0` among them.
- [ ] **Step 2: Failing tests** (`zones.rs` and `time.rs` `mod tests`):

```rust
#[test] fn every_rule_in_the_table_parses_and_short_is_in_it() {
    for line in include_str!("zones.tsv").lines() {
        let (_, rule) = line.split_once('\t').unwrap();
        assert!(nest_ui::clock::Zone::parse(rule).is_some(), "{line}");
    }
    for (_, name) in SHORT { assert!(rule_of(name).is_some(), "{name}"); }
    assert_eq!(label("America/Chicago"), "US Central");
    assert_eq!(label("Asia/Ho_Chi_Minh"), "Ho Chi Minh");
}
#[test] fn lookup_reply_rejects_bad_answers() {
    let ok = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"timezone\":\"America/Chicago\"}";
    assert_eq!(lookup_reply(ok).as_deref(), Some("America/Chicago"));
    for bad in [&b"HTTP/1.1 500 Oops\r\n\r\n{\"timezone\":\"America/Chicago\"}"[..],
                b"HTTP/1.1 200 OK\r\n\r\n", b"HTTP/1.1 200 OK\r\n\r\n{\"timezone\":\"Mars/Base\"}",
                b"HTTP/1.1 200 OK\r\n\r\n{\"timezone\":\"../etc/passwd\"}", b"garbage"] {
        assert_eq!(lookup_reply(bad), None);
    }
}
#[test] fn reads_the_rule_from_a_tzif_file() {
    // A minimal TZif v2 file: header, empty v1 and v2 bodies, footer.
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), tzif_with_footer("CST6CDT,M3.2.0,M11.1.0")).unwrap();
    let got = from_localtime(f.path()).unwrap();
    assert_eq!((got.rule.as_str(), got.from, got.name), ("CST6CDT,M3.2.0,M11.1.0", From::Unit, None));
}
#[test] fn resolve_never_waits_on_the_network() {
    let net = Found { name: Some("America/Chicago".into()), rule: "CST6CDT,M3.2.0,M11.1.0".into(), from: From::Network };
    assert_eq!(resolve(Some("Asia/Tokyo"), Some(&net)).unwrap().from, From::Manual);
    assert_eq!(resolve(Some("Mars/Base"), Some(&net)), Some(net.clone()));
    assert_eq!(resolve(None, None), None);
}
```

(`tzif_with_footer` is a test helper building `TZif2` + 15 zero bytes + six zero counts, twice, then `\n{rule}\n`.)

- [ ] **Step 3: Run** `cargo test -p launcher zones time`; expect compile failure.
- [ ] **Step 4: Implement** `zones.rs` (parse `include_str!("zones.tsv")` once into a sorted slice or `OnceLock<Vec<..>>`) and `time.rs`. `lookup` resolves with `to_socket_addrs`, `TcpStream::connect_timeout`, `set_read_timeout`, reads with `take(4097)` and fails past 4096.
- [ ] **Step 5: Run** the tests again, expect pass. Check `zones.tsv` is not touched by prettier (it is not one of its types).
- [ ] **Step 6: Commit** `launcher: find the time zone from the unit or the network`.

### Task 4: launcher: keep the zone, show it in Settings, hand it to apps

**Files:**

- Modify: `crates/launcher/src/state.rs` (fields, load, save), `crates/launcher/src/home.rs` (`Row::TimeZone`, `adjust`), `crates/launcher/src/render.rs` (`row_text`), `crates/launcher/src/run.rs` (`run` takes env), `crates/launcher/src/bin/nest-launcher.rs` (unit check, lookup thread, env), `tools/launcher/APPS.md`

**Interfaces:**

- Consumes: `time::{Found, From, resolve, from_localtime, lookup}`, `zones::{SHORT, label, rule_of}` (Task 3).
- Produces:
  - `State { .., pub tz: Option<String>, pub tz_found: Option<Found> }`
  - `impl State { pub fn zone(&self) -> Option<Found>; pub fn app_env(&self) -> Vec<(&'static str, String)>; }` (`zone` = `resolve(self.tz.as_deref(), self.tz_found.as_ref())`; `app_env` gives `TZ`, `NEST_SCREEN_OFF`, and `NEST_TZ_NAME` only when named)
  - `pub fn run(app: &App, stop: &AtomicBool, env: &[(&'static str, String)]) -> Ended`
  - `Home::found(&mut self, f: Found)`: stores `tz_found` and marks for saving
  - `pub const ROWS: [Row; 4] = [Row::Brightness, Row::ScreenOff, Row::TimeZone, Row::Back];`

- [ ] **Step 1: Failing tests**:

```rust
// state.rs
#[test] fn zone_round_trips_and_feeds_the_env() {
    let f = Found { name: Some("America/Chicago".into()), rule: "CST6CDT,M3.2.0,M11.1.0".into(), from: From::Network };
    let s = State { tz_found: Some(f.clone()), screen_off: ScreenOff::After(300), ..State::default() };
    let (dir, path) = tmp_state();
    s.save(&path).unwrap();
    assert_eq!(State::load(&path), s);
    let env = s.app_env();
    assert!(env.contains(&("TZ", "CST6CDT,M3.2.0,M11.1.0".into())));
    assert!(env.contains(&("NEST_TZ_NAME", "America/Chicago".into())));
    assert!(env.contains(&("NEST_SCREEN_OFF", "300".into())));
    let plain = State::default().app_env();
    assert!(plain.contains(&("TZ", "UTC0".into())) && !plain.iter().any(|(k, _)| *k == "NEST_TZ_NAME"));
    assert!(State { screen_off: ScreenOff::Never, ..State::default() }.app_env().contains(&("NEST_SCREEN_OFF", "never".into())));
    drop(dir);
}
#[test] fn unknown_zones_in_state_are_ignored() {
    // write {"tz": 5, "tz_found": {"name": "Mars/Base", "rule": "nope", "from": "network"}}
    // then {"tz": "Mars/Base"}: both load with tz None and tz_found None.
}
// home.rs
#[test] fn time_zone_row_picks_automatic_or_a_zone() {
    // Settings, turn to row 2, click: editing. Turn +2: tz == Some("America/Chicago")
    // (choices are Automatic then SHORT), save requested. Turn back to 0: tz == None.
    // A turn past either end gives Sound::End.
}
// render.rs
#[test] fn time_zone_row_says_where_it_came_from() {
    // tz None, tz_found None: "Time zone  Not set"
    // tz_found Network Chicago: "Time zone  US Central (network)"
    // tz Some("Asia/Tokyo"): "Time zone  Japan (manual)"
}
// run.rs
#[test] fn apps_get_the_env() {
    // sh -c 'test "$TZ" = JST-9 && test "$NEST_SCREEN_OFF" = never' exits 0 → Outcome::Quit
}
```

- [ ] **Step 2: Run** `cargo test -p launcher`; expect failures.
- [ ] **Step 3: Implement.**
  - **`state.rs`:** load accepts `tz` only when `zones::rule_of` knows it. It accepts `tz_found` only when its rule parses and its `from` is `unit` or `network`. It saves both, omitting them when `None`.
  - **`home.rs`:** editing `TimeZone` moves through `[None] + SHORT names`. A manual zone not on SHORT counts as position 0.
  - **`render.rs`:**
    - `row_text` shows `label(name)` and the source in brackets (`(manual)`, `(unit)`, `(network)`).
    - With no name, it shows `"Time zone  UTC±h"` from the rule.
    - With no zone, it shows `"Not set"`.
  - **`nest-launcher.rs`:**
    - At start, call `from_localtime(Path::new("/etc/localtime"))` and store it with `Home::found` when it differs from the state.
    - When `state.zone()` is still `None` or comes from the network, spawn a thread that calls `lookup(Duration::from_secs(5))` every 300 s until it succeeds once, and sends `Found { from: Network, .. }` over an `mpsc` channel.
    - The main loop drains the channel with `try_recv` each round into `Home::found`.
    - Pass `launcher.home.state.app_env()` to `run::run`.
  - **`APPS.md`:** under "What it should do, to feel like the others", add the three variables and the settings rule from TIME.md ("Launcher settings and app settings").
  - **`TIME.md`:** change "Not built yet." to say it is built.
- [ ] **Step 4: Run** the full gate: `cargo test --workspace --locked`, clippy, `dash crates/launcher/tests/boot/host.sh` (and `app.sh`, `edits.sh`), `sh crates/launcher/build-unit.sh`. All pass.
- [ ] **Step 5: Try it in the simulator:** `cargo run -p launcher --bin launcher-sim`. Settings shows the Time zone row. Setting US Central and reopening shows "US Central (manual)", and the state file has `"tz": "America/Chicago"`.
- [ ] **Step 6: Commit** `launcher: add a time zone setting and hand settings to apps`.

### Task 5: on the unit (Erik, from his PC)

Not code; report results separately from the host tests (AGENTS.md).

- [ ] Read only, before installing: `ls -l /etc/localtime; echo "$TZ"; date`, and note where else Nest keeps a zone. If it is somewhere other than `/etc/localtime`, a follow-up adds it to `time.rs`.
- [ ] Confirm the clock gets set with our launcher running (`date` a minute after boot).
- [ ] Install the new launcher. Then check three things:
  - Settings shows the zone and its source.
  - An app sees the variables (`cat /proc/<pid>/environ | tr '\0' '\n'` while Pomodoro runs).
  - A boot with the network unplugged still shows the cached zone.
- [ ] With Erik's go-ahead, open the issue `qsys: follow the launcher's brightness, screen-off and time zone`.

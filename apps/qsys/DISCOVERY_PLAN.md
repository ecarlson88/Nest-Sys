# Core discovery implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task.

**Goal:** the Nest finds Cores by itself, lets its user choose one, and asks
for a login when one is needed.

**Architecture:** a pure parser and list of what was heard (`qsys`), a thin
listening thread, and a pure state machine (`surface::link`) that says what
to show and whom to connect to; `runner` carries it out.

**Tech stack:** Rust 2021, std, serde_json; libc on Linux only.

**Spec:** [DISCOVERY.md](DISCOVERY.md)

## Global constraints

- Never another Core by itself: only the remembered one, the configured one,
  or the only one when none is remembered.
- A login is sent only once per entry by a person; a saved one refused is not
  sent again until entered anew.
- `core` in config.json wins and turns discovery off.
- Sizes: 8 KB a datagram, 32 Cores, 64 characters a name. Heard within 10 s.
- No new dependency but libc (Linux) in `qsys`. No git here: no commits.

## Facts from QSC's documentation (read 2026-12-01)

- QRC error 10: "Logon required"; -32604: the Core is on standby (the QRC
  Commands page for 9.5). **Not documented:** the answer to a wrong PIN,
  whether the Core closes the connection on one, lockout. No Core to try.
- So: code 10 on any request asks for a login; _any_ error answering `Logon`,
  or 10 after it, or the connection closing right after it, is a refused
  login. `login_needed` and `Refused` are in one place, to change once seen.

## Review focus

1. The remembered Core off, another on: never connects to the other (Task 2).
2. Two devices announcing one name: the list shows both, with addresses;
   neither is chosen automatically, remembered or not (Task 1, 2).
3. A Core leaving the list as it is clicked, or with the list scrolled to it
   (Task 2).
4. Wrong PIN, then the connection drops: one attempt, then the PIN page, not
   a reconnect loop with the saved PIN (Task 4).
5. Power lost while core.json is written, or core.json damaged: starts as if
   none were remembered, without an error loop (Task 3).

### Task 1: hearing Cores — `apps/qsys/qsys/src/discover.rs`

**Produces:**

```rust
pub struct Announced { pub name: String, pub design: String, pub design_code: String, pub emulator: bool, pub primary: bool }
pub fn parse(datagram: &[u8]) -> Option<Announced>
pub struct Core { pub said: Announced, pub addr: IpAddr }
pub struct Heard // Default
impl Heard { pub fn hear(&mut self, said: Announced, addr: IpAddr, now_ms: u64); pub fn cores(&mut self, now_ms: u64) -> Vec<Core> } // by name then address, stale ones dropped
pub fn listen(stop: Arc<AtomicBool>) -> io::Result<Receiver<(Announced, IpAddr)>>
```

- [ ] Parser tests: the datagram captured on 2026-12-01 (names made up);
      a device with no control section; entities; a name of 65 characters, 8 KB
      and one byte, invalid UTF-8, unclosed tags, empty: `None`. `primary` is
      true unless it says 0. `type` `emulator` sets `emulator`; any other does
      not. Control characters in a name are dropped.
- [ ] `Heard` tests: expiry at 10 s; same name at two addresses is two
      entries; a 33rd Core is ignored; a change of address is the old one
      expiring.
- [ ] `listen` test: a datagram sent to its socket by unicast arrives; it
      ends within 1 s of `stop`. IGMP bytes test: `igmp_reports()` equals the
      two messages that worked on the unit, checksums included.

### Task 2: the state machine — `apps/qsys/surface/src/link.rs`

**Produces:**

```rust
pub struct Saved { pub name: String, pub user: String, pub pin: String }
pub struct Target { pub name: String, pub host: String, pub login: Option<(String, String)> }
pub enum View { Looking, Waiting(String), List { rows: Vec<Row>, at: usize }, Name { text: String, at: usize }, Pin { len: usize, shown: Option<char>, at: usize, refused: bool }, Connecting(String) }
pub enum Failed { LoginNeeded, Refused, Standby, Other(String) }
pub struct Link
impl Link {
    pub fn new(saved: Option<Saved>) -> Link;
    pub fn tick(&mut self, cores: &[Core], now_ms: u64);
    pub fn handle(&mut self, ev: Event, now_ms: u64);
    pub fn take_target(&mut self) -> Option<Target>;  // connect to this, once
    pub fn connected(&mut self) -> Saved;             // to remember
    pub fn failed(&mut self, why: Failed, now_ms: u64);
    pub fn lost(&mut self, now_ms: u64);              // was connected
    pub fn choose(&mut self, now_ms: u64);            // from Settings
    pub fn view(&self) -> View;
}
```

- [ ] Tests, one a rule: `never_another_core_by_itself` first (remembered
      off; one other, several others, an hour); `waits_and_a_click_opens_the_list`;
      `one_core_is_taken_after_5_s`; `a_second_one_opens_the_list_at_once`;
      `one_emulator_alone_is_taken`; `an_emulator_beside_a_core_is_not`;
      `two_by_one_name_are_never_taken`; `a_backup_is_not_taken`;
      `the_list_keeps_its_place`; `the_chosen_one_leaving_moves_to_the_next`;
      `a_click_on_one_just_gone_does_nothing`; `a_new_address_is_used`;
      `asks_for_a_login_only_when_refused_for_want_of_one`;
      `a_saved_login_refused_is_not_sent_again`; `refused_keeps_the_name_and_clears_the_pin`;
      `hold_goes_back_a_step`; `a_minute_untouched_goes_back_to_the_list`;
      `lost_retries_the_same_core_every_2_s`; `standby_waits_and_tries_again`;
      `choosing_the_same_core_keeps_its_login`; `leaving_the_list_keeps_the_core`.

### Task 3: remembering — `apps/qsys/surface/src/link.rs`

`pub fn load(path: &str) -> Option<Saved>`, `pub fn save(path: &str, s: &Saved) -> io::Result<()>`.

- [ ] Tests: round trip; mode 600 (Unix); damaged, empty, missing, wrong
      types: `None`; a failed write leaves the old one.

### Task 4: carrying it out — `runner.rs`, `bin/nest-surface.rs`, `bin/sim.rs`

- [ ] `connect` returns `Failed` by the rules above. With `config.host` empty
      the runner uses `Link` and `listen`; otherwise as today, existing tests
      unchanged. Settings gains `SettingsRow::Core` only when discovering.
      No `core`: no error at start. Port from config. `core.json` beside
      settings.json.
- [ ] Runner tests with the mock Core (its 10 matches the documentation) and
      an injected source of announcements: found and connected; login asked,
      wrong then right PIN; wrong PIN with the mock closing the connection: one
      attempt; saved login used after a restart; Core gone and back at another
      port is still waited for by name.

### Task 5: drawing — `render.rs`

- [ ] One function a `View`, in the surface's style; tests that each draws,
      and that a PIN's characters but the last are not drawn (compare faces).
      Look at each in the simulator.

### Task 6: the unit

- [ ] Ask Erik before moving his `config.json` aside (kept as
      `config.json.before-discovery`), then: found within 5 s; Designer stopped
      and started; Settings' Core row; long hold exits from each page; reboot
      connects by itself. Erik confirms the looks. **Login cannot be tried on
      hardware: no Core.** `DISCOVERY.md`, `HANDOFF.md`, `README.md`.
- [ ] fmt, clippy, all tests on the PC and the unit; one fresh review before
      installing.

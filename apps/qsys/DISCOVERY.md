# Finding and choosing the Core on the Nest

Status: approved by Erik (2026-12-01). Built
2026-12-01; "As built" says what changed.
_(call)_ marks what Claude proposed rather than Erik said.

## Intent

A Nest finds Q-SYS Cores by itself. Erik: auto-discovery; with several
Cores, a choice on the "Connecting…" page; if the Core needs a password, the
Nest asks for it there. No SSH, no reinstall.

**Not goals:** Cores on another VLAN (config file), scanning the network,
a full text keyboard, failing over between a redundant pair.

**Would make it a failure:** a Nest controlling a Core nobody chose for it;
being stuck on Connecting with no way on; a wrong PIN tried over and over
until the Core locks the user out.

## Facts it rests on

- Announcements: UDP 2467, group 224.0.23.175, every 2 s, XML `<QDP>`
  (HANDOFF.md). Seen from Designer 10.4's emulation only.
- The unit's kernel sends no IGMP reports; a program must (raw socket, root).
- QRC sends EngineStatus unasked on connecting. `Logon` takes `User` and
  `Password` (a PIN, in QSC's example). QRC is not encrypted.
- Settings can be opened only while connected. With no Core configured the
  app exits at once.

## Approaches

- **A (picked): listen.** Quiet, gives names. Same network only.
- B: listen, then scan port 1710. Can alarm a customer's network.
- C: scan only. Slower, and always scans.

## Behaviour

**Which Core**, in this order:

1. `core` in config.json, as today. No discovery, and no Core row in
   Settings, where its address shows on the Network page.
2. The remembered Core, by name: connect whenever it is heard, at the
   address it was heard from. Not heard: "Waiting for NEST-CORE-1", for
   ever; a click opens the list. Never another Core by itself. _(call)_
3. None remembered, and after 5 s exactly one real Core is heard: connect to
   it, and remember it once connected. Emulators do not count unless only
   one emulator and no Core is heard. _(call)_
4. Otherwise the list, as soon as a second one is heard.

**Looking** ("Looking for a Core…", with what to do if it stays: "Same
network?"): a hold exits, as now.

**The list:** a wheel, a Core's name large, its design under it, "emulating"
or "backup" where so; ordered by name, and it holds its place as Cores come
and go. One unheard for 10 s leaves it. Click connects. A hold exits.

**Logging in:** asked only when the Core refuses for want of a login.
Two steps on one wheel: the user name (starting from the last used), then
the PIN. Turning picks a character, a click adds it; the wheel starts at
"done", with "delete" beside it. The name's wheel has a-z, A-Z, 0-9 and
`. - _ @`; the PIN's has 0-9 first, then the rest. The PIN shows as dots but
for the character just added. A hold goes back one step, and from the first
step to the list. After 60 s without input it goes back to the list.

**A refused login** says so and asks again, name kept, PIN empty. Nothing is
retried without someone entering it; a saved login refused once is not sent
again. _(call)_

**Remembering:** `core.json` in the app's folder, mode 600, whole or not at
all (written, synced, renamed): name, user, PIN. Written only once the Core
has accepted it. The PIN is plain text. _(call)_

**Later:** Settings gains "Core NAME", which opens the list. Choosing
another disconnects and starts at its login, if any. Leaving the list
without choosing keeps the present Core. _(call)_

## Parts

- `qsys::discover` (pure): datagram to `Announced {name, design, design_code,
emulator, primary}`, and `Heard`, the list with times. Size limits: 8 KB a
  datagram, 32 Cores, 64 characters a name; anything malformed is dropped.
  XML entities are decoded; no XML library.
- `qsys::listen`: the socket and thread. On Linux also the IGMP reports, v3
  and v2, at once and every 10 s. If the raw socket cannot be made it
  listens without. It runs only while not connected or the list is open.
- `surface::link` (pure): the state machine above (looking, waiting, list,
  login, connecting, connected), driven by events, time and what was heard,
  saying whom to connect to with what. Tested like `app.rs`.
- `surface::runner` uses it in place of its fixed host.
- `install-unit.sh` no longer needs a Core.

## Tests

Parser on captured and malformed datagrams; `link` for every rule above,
the "never another Core" one first; a fake announcer and the mock Core with
users for the whole path; on the unit: found within 5 s, Designer stopped
and started, the PC's address changed, two emulations if Erik has a second
PC, a wrong and a right PIN.

## Open, and how each is settled

- **The error a Core gives when a login is needed, and for a wrong PIN.**
  From memory 10, not confirmed. Settled by Erik running
  `qrc_discover.py CORE --raw` against a Core with a user. Until then any
  refusal of the first request asks for a login.
- Whether a real Core announces as Designer does. Same session.
- **Anyone on the network can announce a Core's name**, and the PIN would be
  sent to it, unencrypted. Discovery adds the first; QRC always had the
  second. Not preventable here: on a network that is not trusted, use the
  config file and a QRC user with few rights.

## As built

- A login once sent and failing in any unclear way (no answer, a hang-up,
  standby, another error): one just entered counts as refused; one accepted
  before is kept and sent at most once a minute (`runner::failed`,
  `Link::failed`). A refused one is also removed from core.json.
- A login goes only to the address that asked for it; a saved one not to
  either of two Cores by its name, unless one is known to be it.
- Other devices (type neither core nor emulator) are listed, never taken.
- At most 4 names from one address; the wanted Core is always heard.
- A remembered Core with a namesake: waits; a click lists both with addresses.
- The list, opened over a remembered Core, closes after a minute.
- "Connecting…" with the name shows for at least 1.5 s (Erik; confirmed on the unit), alongside
  the connecting (`runner::READ_MS`).
- Connecting gives up after 30 s. `"core"` empty or not text is an error.
- Error 10 is QSC's documented "Logon required", -32604 standby. **What a
  real Core answers to a wrong login is not known: no Core was tried.**
- Deferred: a Core that hangs up instead of refusing the first request never
  reaches the login; a person can resend an unclear login within the minute;
  a right PIN can show "Not accepted" while a design is being redeployed.

## Left to the builder

Wording, sounds, animation, and how the wheel looks, in the surface's style.

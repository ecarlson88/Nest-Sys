# Wi-Fi in Settings: design

Agreed with Erik on 2026-12-09, from issue #5 (its first part; the setup
app for fresh units is the second part and comes later). What is marked
_call_ was Claude's proposal, which Erik took as written. Built so far,
in a cloud session before Step 0 at Erik's request ([WIFI_PLAN.md](WIFI_PLAN.md)
Tasks 1–6): the saved-network file, the ring keyboard, the page and its
drawing, the worker over a stand-in for connman, and the page in the
simulator (`launcher-sim`: Settings → Wi-Fi; Venue's password is
`letmein123`). Not yet: Step 0, a test on the unit, which can still change
the design (see "Step 0"); connman over D-Bus; trying it on a unit.

## Why

New units will be set up by a setup app on a computer, over USB (the
issue's second part). This page is for a unit that already runs the
launcher and is taken somewhere else: a demo, a friend's house, a trip.
There it must join the local network from the ring alone, with no
computer, and find its way back home by itself afterwards.

## Goals

- A **Wi-Fi** row in Settings that shows the current network's name and
  opens the Wi-Fi page.
- The page lists **nearby networks**, strongest first, with a lock for a
  password, the signal and a mark on the saved ones; it scans when opened.
- Picking a saved network joins it; picking an open one joins it with no
  password; picking one with a password opens the **ring keyboard**.
- **Several saved networks.** Home stays saved while away; the unit joins
  whichever saved network is in range, by itself, on its return.
- **Joining shows what happened:** "Connecting…", then "Connected" with
  the unit's address, or why it failed ("Wrong password", "Out of range",
  "Could not join") with **Try again**, which keeps the typed password.
- **Saved networks…** lists what is saved; one can be forgotten. Forgetting
  the network the unit is on takes a second click to confirm.

## Non-goals

- Hidden networks (typing a name) and WPA-Enterprise (work and school
  logins): not listed. Open, WEP excluded, and WPA/WPA2/WPA3 personal only.
- Setting up a fresh unit: the setup app's job.
- Static addresses, proxies, IPv6 settings.
- Changing Nest's own `nest.config`.

## Anti-goals

- A failed join that loses the network the unit had: a network that fails
  is never saved, and nothing saved is touched by a failed join.
- A unit that can only be fixed from a computer after using the page.
- A ring that stops answering while a scan or join runs.
- Passwords in logs.

## What is known

- connman manages Wi-Fi. It reads `/var/lib/connman/nest.config`: service
  sections with `Type`, `Security`, hex `SSID` and `Passphrase`
  ([HARDWARE.md](HARDWARE.md)). Joining a network from such a file is
  **untried** on the unit.
- unfr0zen's nestlocal talks to connman over D-Bus (its
  `crates/nestlocal/src/network.rs`, not in this repository). The launcher
  has no D-Bus library today.
- The gen 3's USB console is a root shell, so a broken network can be
  fixed with a computer on the cable; while travelling there is none.
- A factory reset (monit's recovery rule) erases saved Wi-Fi with
  `/media/data`.
- The screen is round (480 px across); the ring has 60 detents a turn;
  lists move one step per 2 detents (`nest_ui::input::LIST_DETENTS`).
- The launcher already does network work off the screen's thread (the
  time zone lookup, Get apps' worker) and the Info page already reads the
  address and the signal.

## Approaches considered

How the launcher talks to connman (Erik picked **A**):

- **A. Saved-network files, plus D-Bus to scan and watch.** The page writes
  each saved network as a section of a file of its own,
  `/var/lib/connman/nest-sys.config` (_call_), leaving `nest.config`
  alone. connman notices the file and joins a saved network when it is in
  range. D-Bus scans, lists networks, asks for a join now and reports the
  state. Saved networks are plain files, readable and fixable over SSH;
  forgetting one deletes its section. Joining from a file is untried.
- B. D-Bus only: the launcher asks connman to join and answers its
  password prompt as an agent; connman keeps the network in its own
  storage. Known to work (nestlocal does it); more code, and saved
  networks are harder to see and remove. **The fallback if Step 0 shows
  that A cannot work.**
- C. Run `connmanctl`: least code, but it may not be on the unit and it
  asks for passwords interactively. Dropped.

## Step 0: a test on the unit, before any code

Run from Erik's PC over SSH (a cloud session cannot reach the unit), on
the spare, with a phone hotspot as the second network. Results go in
[HARDWARE.md](HARDWARE.md), without addresses, network names or
passwords. Restore the unit as it was afterwards.

1. **D-Bus:** is there a system bus (`/var/run/dbus/system_bus_socket`)
   and is connman on it (`net.connman`)? Is `dbus-send` there to try it
   (`net.connman.Manager.GetServices`)?
2. **Tools:** is `connmanctl` there?
3. **Where saved Wi-Fi lives:** is `/var/lib/connman` on persistent
   storage (`mount`, links)? Which files are in it and who writes them?
   Does anything (nlclient, nestlocal, a boot script) rewrite or delete
   files there?
4. **Join from a file:** with the unit on the home network, write a second
   file with the hotspot's section. Does connman see it (a service with
   that name, marked immutable/provisioned)? Does it join by itself, or
   only when asked (`Service.Connect`) or when home is gone?
5. **Wrong password:** a section with a wrong passphrase, joined on
   request: what state and error does the service show (`failure`,
   `invalid-key`?), how long until then, and does the unit go back to home
   by itself?
6. **Forget:** remove the hotspot's section. Does connman drop the service
   and leave the network?
7. **Reboot** with both saved, the hotspot off: back on home by itself?
   Then home out of range, hotspot on: joins the hotspot?
8. **Scan:** does `Technology.Scan` on wifi work while connected, and how
   long does it take?

What decides what: 1 fails → no D-Bus, rethink (perhaps `wpa_cli` or
`iw` for scanning) before going on. 4–6 fail → approach B. 3 shows the
folder is not kept across reboots → save elsewhere and copy it in at boot
(a boot-script change, in the launcher's `rootfs/`).

## The page

```text
        Wi-Fi
   ● HomeNet   connected
     192.168.1.40
   ─────────────
     CoffeeShop  🔒 ▂▄▆
     Venue-Guest    ▂▄
     Saved networks…
     Back
```

- Settings gets a **Wi-Fi** row before Back; its value is the network the
  unit is on, or "Not connected". A click opens the page.
- The top line is the current network and the unit's address. Below:
  nearby networks strongest first, then **Saved networks…**, then
  **Back**. The ring moves, a click picks, a hold goes back (as Settings).
- Networks that are not allowed (hidden, enterprise, WEP) are left out.
- The list updates as scan results arrive; "Scanning…" until the first.

**Saved networks…** lists the saved ones (from `nest-sys.config`; the one
Nest saved in `nest.config` is shown too, marked "Nest", and cannot be
forgotten here, _call_). A click on one offers **Forget**; for the network
the unit is on, **Forget** asks once more.

## The ring keyboard

```text
      x y z ⌫ ✓ abc→ABC a b c
            ┌─────────┐
            │ c0ffee_ │
            └─────────┘
                 d
```

- Characters sit in an arc around the edge; one detent moves one
  character (not `LIST_DETENTS`: typing needs the speed, _call_); a click
  types the one at the top; a hold leaves the keyboard for the page.
- Four sets: lower case, upper case, digits with space and common
  symbols, the other symbols (printable ASCII). Each fits in half a turn
  (the symbols are split in two for that, _call_). The ends of every set
  hold **⌫** (delete the last character), **✓** (join) and the key to the
  next set.
- The password is shown in plain text (_call_: typos are the main risk
  and the unit is in the hand). A ●●● toggle can come later.
- ✓ is dimmed until the password is long enough for the network's
  security (8 characters for WPA).

## Joining

1. ✓ (or a click on an open or saved network): the launcher saves the new
   section **as a candidate** and asks connman to join it now.
2. "Connecting…" for up to about 30 s (_call_; Step 0 says how long a
   failure takes). Input stays live; a hold cancels.
3. **Connected:** "Connected" and the address; the section stays saved; a
   click goes back to the page.
4. **Failed or cancelled:** the section is removed, so a failed network is
   never saved; connman goes back to a saved network by itself (Step 0, 5).
   The notice says why and offers **Try again** (back to the keyboard,
   password kept) and **Back**.

Picking an already-saved network asks connman to join it; its section is
not touched whatever happens.

## The saved-network file

- One file, `/var/lib/connman/nest-sys.config`, one section per network:
  `[service_<id>]`, `Type = wifi`, `SSID = <hex>`, `Security = psk|none`,
  `Passphrase = ...` (key names as in `nest.config`; Step 0 confirms).
- Written whole to a temporary file in the same folder and renamed over
  it, so connman never reads half a file.
- Readable only by root (mode 600).
- Its parsing and writing are pure functions with host tests.

## Smaller calls

All _call_:

- WPA3 is offered only if the unit's connman supports it (Step 0 shows
  the security types it reports); otherwise such networks are left out.
- The screen does not go off while scanning or joining (as with Get apps
  at work).
- The keyboard's ticks and clicks follow the Sounds setting.
- Passwords stop at 63 characters (WPA's limit).
- Network names that are not valid UTF-8 are shown with replacement
  characters; matching uses the raw bytes (the hex `SSID`).

## Where it lives in the code

- `home.rs`: the Wi-Fi row, the page, Saved networks and the keyboard as
  state, with no devices, tested like Settings today. It hands work out as
  actions, like Get apps does.
- A new module (e.g. `wifi.rs`): the file's format; and, on the unit, a
  worker thread that talks to connman over D-Bus and sends back scan
  results and join states.
- The simulator gets a stand-in for the worker (a few fake networks, one
  that fails with a wrong password), so the page can be tried in the
  browser.

## Left to the builder

- The D-Bus library: a pure-Rust crate (zbus with its blocking API, or
  rustbus) or a small client of our own. Constraints: static
  `armv7-unknown-linux-musleabihf`, no C libraries, a binary size that
  still fits `/media/scratch` easily, and `cargo clippy -D warnings`.
- How a service on D-Bus is matched to a saved section (by SSID and
  security, presumably), and the `<id>` in a section's name.
- The exact layout, fonts and spacing of the page and the keyboard, within
  `nest_ui::look`; the character order in each set.
- Timeouts and how often the page rescans while open.

## Before calling it done

- Step 0 results in HARDWARE.md, and this design updated where they
  differ.
- Host tests for the file format and the page's state; the boot tests
  still pass.
- Tried in the simulator.
- On the unit: join the hotspot with a typed password, a wrong password
  (home kept), forget it, reboot with both saved, home out of range. The
  ring stays live throughout. Reported separately from host tests.
- Issue #5 updated: this part done, the setup app still open.

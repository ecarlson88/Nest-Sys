# OpenAVC app: design

The Nest as a small round panel for an [OpenAVC](https://github.com/open-avc/openavc)
server: it shows the pages made for it, and the ring and click work their
controls. From [issue #6](https://github.com/ecarlson88/Nest-Sys/issues/6),
whose notes this replaces.

Protocol facts are from OpenAVC's source at `7d96f48` (version 0.42.1) and a
session recorded from a server running it (`tests/data/session.jsonl`, made by
`tools/record.py`). A refused command and a device going away are from the
source only: the recorded project has no devices.

## Why

One Nest design that works across AV systems, as the Q-SYS app does for
Q-SYS. OpenAVC is first of the others because its server is open source and
runs on a PC, so the app can be tested with no AV hardware.

## Goals

- An integrator makes a page named for the Nest in OpenAVC's Programmer, and
  it works on the round screen with nothing else set up on the Nest.
- It feels like the Q-SYS app: same gestures, same look.
- The room's state on screen is true, or shown as unknown.

## Not goals

- Tablet pages on the round screen. Only pages made for it are shown.
- HTTPS, OpenAVC's cloud, or finding the server over mDNS (it announces
  `_openavc._tcp`, which could later fill in the address).
- Keypads, text entry, matrices, images, camera presets, color pickers,
  custom and plugin controls, web pages, sub-pages, and a button's own hold
  action.
- Sharing screens with the Q-SYS app. That waits until both work.

It has failed if a hold to go back fires a button, a level jumps when the
connection returns, or a control shows a state its device is not in.

## Approaches

| Approach                                                   | Trade-off                                                                                                                   |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| **An app of its own (picked)**                             | Repeats some of Q-SYS's drawing. Fits OpenAVC's pushed state, and cannot break an app that works on a unit.                 |
| A shared control surface, with Q-SYS and OpenAVC behind it | Less code in the end, but reworks the Q-SYS app before anyone knows what the second one needs. Crestron would be the third. |

Pages: only those whose ID starts with `nest_` (picked), over every page,
which works with any project but turns a busy page into a long list.

## Setting up

1. With no server saved, the screen shows a QR code. The phone opens a page
   served by the Nest, takes the server's address (`192.168.1.5`, port 8080
   if none is given), checks that OpenAVC answers there, and saves it. The
   code's URL carries a one-time key, as in the Music Assistant app.
2. The Nest checks in. If panels need approval it shows the space's name and
   OpenAVC's six-digit code, as sent (`562-103`), until someone approves it in the Programmer.
3. Its pages appear.

The page list ends with **Change server**, which goes back to step 1. The
saved server is kept until a new one is saved.

## Screens

### Pages

- A page is shown if its ID starts with `nest_`, in any case, and its
  `render_mode` is not `custom`. Its name is the title, and OpenAVC's page
  order is kept.
- The app opens on the page used last, or the first one.
- A hold (0.7 s) on a page opens the list. Held on to 3 s, it exits.
- If the server sends this panel to a page (`ui.navigate`), it goes there if
  that page is shown, and otherwise ignores it.
- A hold on the list goes back to what was there.
- A click acts only if it comes up on what it went down on: a control that
  was swapped for another meanwhile is not pressed.
- A hold also opens the list while there is no connection, so that Change
  server is always in reach.
- With no such page: "No Nest pages", and "Name a page's ID nest_…".

### Controls

A page's controls are in reading order: rows from the top, then left to
right, by the primary layout. Containers are flattened. The ring moves
between them, and the last stop is **Pages**.

| OpenAVC            | On the Nest                                                          | Sends                                            |
| ------------------ | -------------------------------------------------------------------- | ------------------------------------------------ |
| Button             | its label; a click fires it                                          | `ui.press`, then `ui.release`                    |
| Button, toggle     | on or off; a click flips it                                          | `ui.press` or `ui.toggle_off`, then `ui.release` |
| Button, held       | on while the click is down                                           | `ui.press` down, `ui.release` up                 |
| Slider, Fader      | a click opens it, the ring sets it                                   | `ui.change`                                      |
| Select             | a click opens it, the ring picks, a click sends                      | `ui.change`                                      |
| List               | as Select; its rows can come from state; a `static` one is read only | `ui.select`                                      |
| Page Nav           | a button to another shown page; left out if its page is not shown    | nothing                                          |
| Label              | its words; left out if they never change                             |                                                  |
| Status LED         | a colored light                                                      |                                                  |
| Gauge, Level Meter | a meter                                                              |                                                  |

- **A button counts as held** if it repeats while held (`hold_repeat`) or has
  an action on release. While it is down, a hold means nothing, so moving a
  screen for 10 s does not leave the page. Every other button fires on a
  click only, so holding to go back never fires it.
- **Volume layout:** a page whose only controls are one level and at most one
  mute (a toggle whose ID or label contains "mute") is a volume knob. The
  ring sets the level and a click mutes. While muted, the first turn unmutes
  without changing the level.
- An open level, select or list closes after 5 s, dropping a choice not sent.

### Levels

- A detent moves 1% of the travel, and at least one `step`. `response:
logarithmic` bends the travel as OpenAVC's panel does.
- The value sent is the display value. The server scales it to
  `output_min`…`output_max`, and the Nest scales readings back.
- At most one value per `send_throttle_ms` (100 ms for a slider, 50 ms for a
  fader), and the last one always goes. With `send_on_release`, one value,
  400 ms after the last turn.
- For 800 ms after a turn, the server's readings of that control are held
  back, so they do not pull the level against the hand.
- A level with no reading shows "--" and does not turn: there is nowhere
  safe to start from.

### True or unknown

- Values compare by OpenAVC's own rule: `on`, `true` and `1` are equal, and
  case is ignored.
- A reading from a device that is away is unknown: "--", off, or unlit. The
  exceptions are the ones OpenAVC keeps (`connected`, `presence` and so on).
- `visible_when`, and a script's `ui.<id>.visible` and `ui.<id>.label`, are
  followed.
- A refused command shows OpenAVC's message for 3 s, plays the End sound and
  puts the control back.

## Connection

- Check-in: `GET /api/panel/access`, every 3 s while waiting.

  | Answer                                     | Shown                                                   |
  | ------------------------------------------ | ------------------------------------------------------- |
  | `access: open`, or `status: approved`      | connects                                                |
  | `status: pending`, with `code` and `space` | the code                                                |
  | `status: denied`                           | "Denied", and still asks                                |
  | `status: unavailable`                      | "Too many panels are waiting", and still asks           |
  | a redirect to `https:`                     | "This server needs HTTPS, which this app does not have" |

- The cookie `openavc_panel_<id>` is a credential. The pending one is kept
  too, so a restart keeps the same code.
- State: `ws://HOST/ws?client=panel&peers=named&namespaces=device,var,ui,system,plugin,isc`
  with the cookie. The server sends `state.snapshot` and `ui.definition`,
  then `state.update` and `state.delete`. A new `ui.definition` arrives when
  the project is edited, and the page on screen stays if it is still there.
- `ping` is answered with `pong`. With nothing heard for 75 s the connection
  is taken for dead.
- Close code 4010 goes back to the check-in. Any other end tries again every
  2 s. The page stays up for the first 2 s, then "Reconnecting…". Nothing
  turned or clicked meanwhile is sent later. A held button that loses its
  connection is up when it returns. The server is not told, and OpenAVC does not
  end the press itself, so what it started goes on.
- Limits: 4 MiB a message, 64 KiB a check-in answer, 50,000 state keys, and
  5 s to connect.

## Files on the unit

In `NEST_APP_DIR`, each written whole:

- `server.json`, mode 600: `{"server": "host:port", "cookie": "name=value"}`.
- `settings.json`: `{"page": "nest_room"}`.

Neither the cookie nor state values go in the log.

## Constraints

- The launcher's rules in `tools/launcher/APPS.md`: a 3 s hold exits, the
  first touch only wakes the screen, brightness, screen off and sounds follow
  the launcher, and the network has a thread of its own. The one exception to
  the 3 s hold is a held button, as in the Q-SYS app; the ring reaches
  another stop, where the hold works.
- One new dependency: `tungstenite`, for WebSockets, without TLS.
- "OpenAVC" is a trademark of OpenAVC LLC. Its policy asks permission for the
  name in a product's name, and for the logo. So the app is listed as **AV
  Panel**, "A panel for OpenAVC", with an icon of our own. The id and folder
  stay `openavc`.

## Left to the builder

Text sizes and positions, after `apps/qsys/src/render.rs`; the wording of the
phone page; the icon.

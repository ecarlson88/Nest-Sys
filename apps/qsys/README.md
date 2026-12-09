# Q-SYS tools

Host-side tools for the Nest-as-Q-SYS-control-surface work (see
[HANDOFF.md](HANDOFF.md)), and how the Q-SYS app behaves. Python 3.8+, stdlib
only. The launcher it runs under, and how to build other apps for it, is
[APPS.md](../../tools/launcher/APPS.md).

- `qrc_discover.py`: connects to a Core or Designer's emulation over QRC,
  lists the `NEST_*` Named Components and the widget each control would get.
- `mock_qrc_server.py`: a fake Core for testing offline. Its replies are
  **assumptions**; passing against it proves the script's logic only.
- The app's Rust client (`src/qrc/`) does the same discovery:
  `cargo run -p qsys --example discover -- HOST [same options]`.

## Testing against Designer emulation

The goal is to find out what a real Core returns, so `pick_widget()` (Python)
and `widget::pick` (Rust) match it.

### 1. Build a test design

Add these components to a new design. For each one, set the **Code Name**
in Properties and set **Script Access** to **External** (or All):

| Code Name     | Component                                                                                                                 | What it checks                               |
| ------------- | ------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| `NEST_Zone1`  | Gain                                                                                                                      | Float with range (gain), Boolean (mute)      |
| `NEST_Panel`  | Custom Controls, with: a Toggle button, a Momentary button, a Trigger button, a Text box, a display text, an LED, a Meter | widgets read from Custom Controls' names     |
| `NEST_Combo`  | Text Controller running `combo_box.lua`                                                                                   | what a combo box reports (a `Choices` list?) |
| `NEST_Knob`   | Gain, set to knob style                                                                                                   | whether a knob differs from a fader over QRC |
| `NEST_Hidden` | Gain, **Script Access = None**                                                                                            | that it is left out                          |
| `Other_Gain`  | Gain, Script Access = External                                                                                            | the prefix filter                            |

Save, then switch Designer to **Emulate** mode.

### 2. Run discovery

On the PC running Designer (Windows: use `py` instead of `python3`; in
PowerShell, `> raw.txt` saves UTF-16, which is fine to send back as is):

```sh
python3 qrc_discover.py 127.0.0.1 --raw > raw.txt
python3 qrc_discover.py 127.0.0.1 --all
python3 qrc_discover.py 127.0.0.1 --watch 30     # move controls in Designer meanwhile
python3 qrc_discover.py 127.0.0.1 --set NEST_Zone1.gain=-20 --set NEST_Zone1.mute=true
```

QRC listens on TCP 1710. I believe emulation answers on 127.0.0.1, but I
haven't checked that. If the connection is refused, try the PC's LAN address,
and allow Designer through the Windows firewall if it asks.

### 3. What to look for and send back

`raw.txt` is the main thing. Beyond it:

- Do controls have `Type`, `ValueMin`, `ValueMax`? What exact `Type` strings
  appear (Float/Integer/Boolean/Trigger/Text/…)?
- Is a Boolean's `Value` `true/false` or `0/1`?
- What does the combo box report? Is there a `Choices` field? (Answered
  for everything else: see HANDOFF.md, "Q-SYS QRC".)
- Does the knob-style Gain differ from a fader in any field?

## Offline

```sh
python3 mock_qrc_server.py 11710 &
python3 qrc_discover.py 127.0.0.1 --port 11710 --watch 5
```

## The screen, simulated

The app, `apps/qsys`, is the Nest's screen: one screen per `NEST_` component.
Run on a computer, it is the simulator: it runs the screen against a Core or Designer's emulation and shows the
round face in a browser.

You need Rust (<https://rustup.rs>). From the repository root, with Designer
emulating:

```sh
cargo run --release -p qsys -- 127.0.0.1
```

(Without an address it looks for Cores, as the unit does; on a PC where
Designer is running that may find none, as Designer has the port.)

Then open <http://127.0.0.1:8480>.

| On the Nest            | In the browser                          | On a phone                |
| ---------------------- | --------------------------------------- | ------------------------- |
| turn the ring          | mouse wheel, drag the grey ring, or ← → | drag around the grey ring |
| click                  | click the face, or Space                | tap the face              |
| hold the click (0.7 s) | hold the mouse button or Space          | hold the face             |

To use a phone, start the simulator with `--listen 0.0.0.0:8480` and open
`http://PC_ADDRESS:8480` on the phone (same network; Windows may ask to
let the simulator through its firewall). On a touch screen the grey ring is
wider, to put a thumb on, and each detent buzzes where the phone can.

The unit's ring has 60 detents a turn. Levels and numbers move a step a
detent; lists (the Controls list, Settings, a screen's controls, a combo
box's choices) a step every two detents, 30 a turn. A press drops any part
of a step turned before it, so the ring's slight give when pressed adds
nothing. In the simulator a list step likewise takes two wheel notches.

On the unit the piezo gives each step a soft low "tock", and a turn against
an end (the Controls list's, a level at 0 or 100%) a slightly higher one; a
click makes none by default (the ring's own switch clicks), and a turn
that only wakes the screen is silent.
The launcher's **Sounds** setting turns them off. Their pitch and length are set in
`config.json` (below).

- **A Gain component** is a volume knob: the ring sets the level as it
  turns, shown as 0-100% of the gain's range, 1% a detent, a click mutes or unmutes, a hold opens the **Controls** list.
  While muted (red), the first turn unmutes without changing the level.
  Its bypass and invert are not shown.
- **A component whose only control is a combo box** (e.g. a Text
  Controller running `combo_box.lua`): its choices are always on a wheel.
  Turning scrolls straight away; a click selects the one shown (nothing is
  sent until then), and 5 s without input goes back to the current one. A
  hold opens the Controls list.
- **On any other screen:** the ring moves between the component's controls,
  and after the last one to a **Controls** stop; clicking it opens the
  Controls list (one entry per component). A click on a control flips a toggle, fires a trigger, or opens
  a dial or combo box for editing. A momentary button is on while the click
  is down (holding it keeps it on rather than opening the list).
- **A Level with its Mute:** a toggle named "Mute" in the same component
  as a dial (the one named "Level" if there are several) folds into it. The
  dial shows as a level in 0-100%, red when muted, and Mute is no stop of its
  own. Click the level to adjust it: the ring sets the level (first
  unmuting, if muted), a click mutes or unmutes, and a hold, or 5 s without
  input, finishes.
- **Editing:** the ring changes a dial's value as it turns (sent live). For a
  combo box it moves through the choices; a click picks one, a hold cancels.
  A click closes a dial. Editing also ends after 5 s without a turn or click
  (a combo box's choice is then dropped).
- **Hold** on a screen is a shortcut to the Controls list: a row of icons
  that slides left and right, one per component (a knob for a gain, a list
  for a combo box, sliders for the rest, a gear for Settings, last), the
  one in the middle large with its title. The ring moves along it, stopping
  at either end with a small bounce; a click opens a component.

- **Leaving:** a hold begun on the Controls list (or on "Connecting…"),
  kept up for 3 s, leaves the surface: a red arc fills around the edge
  from the usual hold on, and letting go first cancels. On the unit the
  program exits and the launcher gives the screen back to the thermostat
  (the simulator carries on). The hold that opens the list from a screen
  does not count, however long it is held.
- **Home screen:** after a while without input (1 min by default) the
  screen shows the time and date, in the launcher's time zone, its
  backlight dimmed to a third of the launcher's brightness; after the
  launcher's screen-off delay the backlight goes off. The first turn or
  click only wakes it, back where it was, at the launcher's brightness. If
  the screen goes off no later than the home screen would come, the home
  screen does not show: what was there fades out. So with the launcher's
  screen off at 1 min, its default, a home screen delay of 1 min never
  shows the clock; 30 s does.
- **Brightness, screen off, time zone and sounds are the launcher's**, set
  in its Settings, as in every app (APPS.md). An older `settings.json` that
  still has Q-SYS's own `brightness`, `screen_off_s` and `sounds` has them
  ignored.
- **Settings** ends the Controls list. Its rows: **Helper text** (click
  switches the small "Click to ..." hints on or off), **Home screen** (the
  idle delay: 30 s, 1 min, 5 min or never), **Clock** (12- or
  24-hour), **Core** (when it was found rather than configured: its name; a
  click opens the list to choose another), **Network** (the Core's
  address, this unit's IP, the design and the Core's state; click to go
  back) and **Back to Controls**. A hold also goes back. The simulator keeps
  settings in `qsys-settings.json` (`--settings PATH` to move it), and
  reads `TZ`, `NEST_SCREEN_OFF` and `NEST_SOUNDS` as the launcher would
  set them (UTC, 1 min and on without); it has no backlight, so dimming and screen off show only
  on the unit, which logs it if anything else (nlclient) changes the
  backlight while it runs.

Controls are named by their Q-SYS Legend when the design gives one, else
by their name made readable ("toggle.1" shows as "Toggle", "led.1" as
"LED"; the number stays when a component has several).

Controls the Core reports Invisible or Disabled are left off, and a
component whose bypass is on disappears from the Nest until it goes off.

If the Core goes away (Designer leaving emulation, say), the screen shows
"Connecting…" (or, for a Core that was found, "Waiting…") and tries again
every 2 s; when the Core is back, it discovers the design again, so changes
made meanwhile show up.

### Finding the Core

With no `core` in `config.json` the app finds Cores by itself
([DISCOVERY.md](DISCOVERY.md) has every rule):

- **One Core, none remembered:** connected to after 5 s. **Several:** a list
  to choose from (the ring moves, a click connects).
- **The Core chosen is remembered by name**, in `core.json`, and waited for
  when it is away. It never goes to another by itself; a click on
  "Waiting…" opens the list, and Settings' **Core** row does later.
- **A Core that wants a login** asks for the user name and then the PIN: the
  ring picks a character, a click adds it, "done" ends it. It is kept (in
  plain text, for root only) once accepted, and sent only to that Core.
- "Connecting…" shows the Core's name for at least 1.5 s.
- A hold of 3 s leaves from any of these pages.

Tried with Designer's emulation only: **no real Core, and no login on
hardware.** Cores on another VLAN are not found: configure those.

The first build downloads and compiles dependencies and takes a few
minutes. Options: `--port`, `--user`/`--password`, `--prefix`,
`--listen ADDR` (e.g. `0.0.0.0:8480` to open it from a phone on the LAN).

## On the unit

The same program, `qsys`, is the screen on the unit's own display and ring,
run by the launcher as its Q-SYS app (with `NEST_APP_DIR` set; without it,
it is the simulator). On a unit with the launcher
([BOOT.md](../../tools/launcher/BOOT.md); **nlclient does not run after
this: the unit is no thermostat**):

1. Install it from **Get apps** on the unit. CI publishes a beta from
   `main` whenever the app changes
   ([AUTOPUBLISH.md](../../tools/launcher/AUTOPUBLISH.md)). To put on a
   build of your own instead:

   ```sh
   export SSH_OPTS="-i $HOME/.ssh/unfr0zen -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"
   sh crates/launcher/build-unit.sh qsys qsys
   cargo run -p launcher --bin nest-app -- pack apps/qsys/package --program build/qsys-armv7 -o build/qsys.nestapp
   cargo run -p launcher --bin nest-app -- install UNIT_ADDRESS build/qsys.nestapp
   ```

2. It looks for Cores. For one on another VLAN, give its address:

   ```sh
   echo '{"core": "CORE_ADDRESS"}' | ssh $SSH_OPTS root@UNIT_ADDRESS "cat > /media/data/apps/qsys/config.json"
   ```

A long hold on the Controls list quits back to the launcher's list. Its
output is in `/tmp/nest-launcher.log`. A new version comes from Get apps,
or from step 1 again.

`package/` is the folder `nest-app pack` takes: `app.json`, and `icon.png`,
Q-SYS's own blue mark at 256x256 on a transparent background, from
qsys.com (a personal, non-commercial project; see the root README's
"Disclaimers").

An install keeps what is in the app's folder, `/media/data/apps/qsys/`:
`config.json`, `settings.json` and `core.json` stay. The app was once
`nest-surface`, put on by hand (`install-app.sh`): installing the package
takes its place, and `/media/scratch/.nest-apps/nest-surface` is left
behind, unused; delete it to free its space. The older way of running it
beside a running thermostat, through nlclient's screen hand-over
(`nest-surface.sh`, `/media/data/nest-surface`), is gone.

`/media/data/apps/qsys/config.json` holds the Core's address:
`{"core": "192.168.1.20", "port": 1710, "user": "...", "password": "...",
"prefix": "NEST_"}` (all optional; without `core` it looks for
Cores, and a `core` that is empty is an error). The ring's sounds can be tuned
there too, each as [pitch in Hz, length in ms], or `[0, 0]` or `null` for
none; these are the defaults, Erik's by ear on a gen 3:
`"sounds": {"tick": [70, 10], "click": null, "end": [90, 12]}`.
`qsys --diag` ticks with them as the ring turns (a click
clicks, a 3 s hold plays the end sound), to try them by ear. Settings chosen on the screen
are kept beside it in `settings.json`.

To check a unit's display and ring:

`--diag` needs no Core (the launcher has the screen: stop it first, as
[APPS.md](../../tools/launcher/APPS.md), "To run one by hand"):

```sh
/media/scratch/.nest-apps/qsys/bin/qsys --diag
```

It prints what the framebuffer (size, bits a pixel, channel offsets,
stride, pages), the backlight and each input device report (its name, and
whether it sends the ring's `REL_DIAL`/`REL_X` and the click's
`KEY_ENTER`/`KEY_POWER`), then shows a test pattern through the same path
as the screen and prints how long a frame takes to draw and to show. On the
pattern:

- the arrow points up and reads **UP**, **L** is on the left and **R** on the
  right (otherwise the face is turned or mirrored);
- the white circle and its four ticks are whole and round, not cut off or
  oval;
- the bars read red, green, blue, white from the left (otherwise the
  channels are swapped), and the grey ramp is smooth (bands mean 16-bit
  colour);
- the orange dot moves clockwise when the ring turns clockwise, a step a
  detent, and the counts below follow; a green dot shows while the click is
  pressed, and holding it 0.7 s counts a hold.

Every event the input devices send is printed as it comes (device, type,
code, value), then what it counted as. Without a usable framebuffer it
still reads the ring and the click. Ctrl-C stops it and puts the display
back; its output goes to the terminal, not to the log.

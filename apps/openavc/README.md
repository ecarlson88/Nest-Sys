# OpenAVC

A round panel for an [OpenAVC](https://github.com/open-avc/openavc) server on
the Nest launcher, listed there as **AV Panel**. It shows the pages made for
the Nest and works their controls with the ring and its click.

**State:** built and tested on a computer, against a real OpenAVC 0.42.1
server and a made-up one (`src/fake.rs`). Not yet tried on a unit, nor with a
project that has real devices.

## Setting up

1. Start the app and scan the code on the screen with a phone on the same
   network. Give the address you open OpenAVC's Programmer at.
2. The Nest shows a code such as `562-103`. Approve the panel with that code
   in the Programmer. With **Panel access** set to anyone, this is skipped.
3. The pages appear, and the app opens on the one used last from then on.

To use another server, hold the click for the list of pages and pick **Change
server**, the last one.

## Making a page for the Nest

Make a page in the Programmer whose **ID** starts with `nest_`, such as
`nest_room`. Its name is what the Nest shows. An edit shows on the Nest as soon
as it is saved.

The Nest shows one control at a time, in reading order: from the top, and left
to right along a row. Sizes, fonts and backgrounds mean nothing on it. These
controls work:

| OpenAVC                                                    | On the Nest                                                   |
| ---------------------------------------------------------- | ------------------------------------------------------------- |
| Button                                                     | a click presses it                                            |
| Button, Toggle                                             | a switch                                                      |
| Button, repeating or with a release action                 | on for as long as the click is held                           |
| Slider, Fader                                              | click, turn, click                                            |
| Select, List                                               | click, turn to a choice, click to pick it                     |
| Page Nav                                                   | opens another `nest_` page; one to any other page is left out |
| Label with a value or look, Status LED, Gauge, Level Meter | shown                                                         |

**A volume knob:** a page with only a slider or fader and a mute (a toggle with
"mute" in its ID or label) becomes one. The ring sets the level at once, a click
mutes, and the first turn after that unmutes.

Not shown: fixed labels, keypads, text inputs, matrices, images, camera presets,
color pickers, clocks, sub-pages, and custom, web and plugin controls. A button
with a tap-and-hold press does its tap only. For a camera preset, use a button
that recalls it.

A slider or fader needs a **value** to read. Without one, or while its device is
away, the Nest shows "--" and does not turn it, as it has nowhere to start from.

## Using it

- **Turn** to move between a page's controls. After the last is **Pages**, the
  list of pages.
- **Hold** (0.7 s) for the list of pages, from anywhere but a button that acts
  while held. Holding never presses an ordinary button.
  Hold again to go back.
- **Long hold** (3 s) exits. On a button that acts while held, turn to another
  control first.
- An open level or list closes after 5 s without a turn.
- When a command does not go through, the screen says why for 3 s.

## Build and install

```sh
cargo run -p openavc                    # browser, made-up server: http://127.0.0.1:8480
cargo run -p openavc -- --setup         # the same from the start, phone's page included
cargo run -p openavc -- 192.168.1.5     # browser, as a panel of a real server
cargo test -p openavc
cargo run -p openavc --example shots -- /tmp/shots   # PNGs of each screen

sh crates/launcher/build-unit.sh openavc openavc
# pack names the program after its file, and app.json runs bin/openavc:
cargo run -p launcher --bin nest-app -- pack apps/openavc/package \
    --program .work/surface-target/armv7-unknown-linux-musleabihf/thermostat/openavc
cargo run -p launcher --bin nest-app -- install UNIT_ADDRESS openavc-0.1.0.nestapp
```

`tools/record.py` records a session with a real server running
`tools/project.avc`, the test project. `tests/data` has one, and two of
OpenAVC's own test files, which are under its MIT license (`LICENSE` there).

## Limits

- If the network drops while a button that acts while held is down, OpenAVC
  never hears it let go. Do not rely on one alone to stop something that moves:
  give the device a limit or a timeout of its own.
- Plain HTTP on the local network only. A server set to HTTPS says so on the
  screen.
- Anyone who can read `server.json` on the unit can connect as this panel.
  Revoke the panel in the Programmer if a unit goes missing.

[DESIGN.md](DESIGN.md) has how it works and why.

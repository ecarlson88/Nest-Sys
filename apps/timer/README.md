# Timer

A countdown timer with the last four lengths kept as recents, up to six
one-off alarms, and a dim desk clock when idle. What it does and why is in
[DESIGN.md](DESIGN.md); how it was built, in [PLAN.md](PLAN.md). The rules
every launcher app keeps are in [APPS.md](../../tools/launcher/APPS.md).

It needs the launcher that hands apps the time zone and screen-off
([TIME.md](../../tools/launcher/TIME.md)); with an older one, it shows UTC
and goes to the clock face after 60 s.

## In a browser

```sh
cargo test -p timer
TZ=CST6CDT,M3.2.0,M11.1.0 NEST_SCREEN_OFF=30 cargo run -p timer -- --fast
```

Then open <http://127.0.0.1:8480>. `TZ` and `NEST_SCREEN_OFF` stand in for
what the launcher sets (UTC and 60 s without them). `--fast` makes a
timer's minute last a second; alarms, the clock face and the chime's
repeats keep real time. The mouse wheel or the arrow keys turn the ring,
and a click or Space is the click; hold Space to hold. The terminal shows
the backlight level (`light: Dim`) and the chime's notes, which the browser
does not play. The settings are kept in the system's temporary folder,
under `timer-sim`.

## For the unit

Build, with nothing but Rust (as APPS.md, "Building"):

```sh
rustup target add armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
cargo build --profile thermostat --target armv7-unknown-linux-musleabihf -p timer
```

Pack it, unsigned for now:

```sh
cargo run -p launcher --bin nest-app -- pack apps/timer/package \
    --program target/armv7-unknown-linux-musleabihf/thermostat/timer \
    -o target/timer-0.1.0.nestapp
```

Install it from a computer on the unit's network, with the SSH options from
APPS.md:

```sh
cargo run -p launcher --bin nest-app -- install <unit> target/timer-0.1.0.nestapp
```

Its recents and alarms are kept in `/media/data/apps/timer/settings.json`,
and an update keeps them. For a new version, raise `version` in
[`package/app.json`](package/app.json) before packing.

`package/` is the folder `nest-app pack` takes: `app.json`, and `icon.png`
rendered at 256x256 with a transparent background from
[`icon.svg`](icon.svg). Render it again after changing the SVG; any SVG
renderer works, such as a browser's screenshot of the SVG alone.

## Still to do on the unit

Built and tested on a computer only. On the gen 3:

- The time and zone match a clock in the room, and the date is right.
- A 0:30 timer ends with the chime; an alarm a minute ahead rings.
- Left alone, it dims to the clock face and stays on; the first touch only
  wakes it. An hour on the face leaves the log and memory as they were.
- APPS.md's "Before calling an app done" list: a long hold exits from
  every screen and the clock face, and SIGTERM ends it within 3 s.
- Leaving it returns the unit to the launcher's own screen-off.
- Tune by eye: the dim level (`DIM_LEVEL` in `src/main.rs`, now 10 %).

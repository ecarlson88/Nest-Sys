# Pomodoro

A focus timer for the launcher: 25/5 or 50/10, picked on the ring. What it
does and why is in [DESIGN.md](DESIGN.md); how it was built, in
[PLAN.md](PLAN.md). The rules every launcher app keeps are in
[APPS.md](../../tools/launcher/APPS.md).

## In a browser

```sh
cargo test -p pomodoro
cargo run -p pomodoro -- --fast     # then http://127.0.0.1:8480
```

`--fast` makes a minute last a second, so a 25/5 focus block ends in 25 s.
Dimming and the chime's repeats keep real time. The mouse wheel or the arrow
keys turn the ring, and a click or Space is the click; hold Space to hold. The
terminal shows the backlight level (`light: Dim`) and the chime's notes, which
the browser does not play.

## For the unit

Build, with nothing but Rust (as APPS.md, "Building"):

```sh
rustup target add armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
cargo build --profile thermostat --target armv7-unknown-linux-musleabihf -p pomodoro
```

Pack it, unsigned for now:

```sh
cargo run -p launcher --bin nest-app -- pack apps/pomodoro/package \
    --program target/armv7-unknown-linux-musleabihf/thermostat/pomodoro \
    -o target/pomodoro-0.1.0.nestapp
```

Install it from a computer on the unit's network, with the SSH options from
APPS.md:

```sh
cargo run -p launcher --bin nest-app -- install <unit> target/pomodoro-0.1.0.nestapp
```

It shows in the launcher's list within about a second. Its one setting, the
preset used last, is kept in `/media/data/apps/pomodoro/settings.json`, and
an update keeps it. For a new version, raise `version` in
[`package/app.json`](package/app.json) before packing.

`package/` is the folder `nest-app pack` takes: `app.json`, and `icon.png`
rendered at 256x256 with a transparent background from
[`icon.svg`](icon.svg). Render it again after changing the SVG; any SVG
renderer works, such as a browser's screenshot of the SVG alone.

## Still to do on the unit

Runs on a gen 3: a full 50-minute focus block and 5-minute break, and exit,
work. Still to check there:

- APPS.md's "Before calling an app done" list, in particular: a long hold
  exits from every screen, SIGTERM ends it within 3 s, an hour untouched
  leaves the log and memory as they were, and the first touch on a dim or
  dark screen only wakes it.
- Tune by ear and eye: the chime's notes (`NOTES` in `src/chime.rs`) and
  the dim level (`DIM_LEVEL` in `src/main.rs`, now 10 %).
- Run the tests there too: `cargo test --no-run` for the ARM target, copy
  the test program over, and run it.

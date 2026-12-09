# Spotify

A remote for Spotify on the launcher: play, pause, skip and volume for
whatever is playing on your account, with the track, artist and album art.
What it does and why is in [DESIGN.md](DESIGN.md); how it is built, in
[PLAN.md](PLAN.md). The rules every launcher app keeps are in
[APPS.md](../../tools/launcher/APPS.md).

**Status: runs on a unit.** Sign-in by QR code from Android Chrome, and play,
pause, skip and volume against a real account, all work on a gen 3. The checks
still to do on a unit are in [#28](https://github.com/ecarlson88/Nest-Sys/issues/28).
The simulator still answers with one made-up track and a test image as its
art, made for this repository.

## In a browser

```sh
cargo test -p spotify
cargo run -p spotify     # then http://127.0.0.1:8480
```

The mouse wheel turns the ring, and a click or Space is the click; hold Space
to hold. `-- --simple` starts with the simple controls (below). `cargo run -p spotify -- --logo PATH` tries a PNG logo on the logo
screens, and `-- --setup` starts signed out to show the setup screen (its page
is then on 127.0.0.1:8481).

## Simple controls

Hold the click, release, and pick **Controls: Simple** in the menu (the same
row switches back). The playing screen then has big art with the artist and
track on its foot: a click plays or pauses (the icon shows over the art for
a moment), and the ring is always volume, doing nothing on a device that
cannot set it. Hold still opens the menu, and a long hold leaves. The choice
is saved as `settings.json` in the app's folder and kept by an update.

## The logo

Spotify's logo is its trademark, so it is not in this repository. To show it,
put a PNG named `logo.png` (transparent, at most 512 px a side; it is drawn
160 px across) in the app's folder on the unit, `/media/data/apps/spotify/`.
Without it, the app writes "Spotify".

## Signing in

Spotify needs Premium to control playback. Once:

1. In Spotify's [developer dashboard](https://developer.spotify.com/dashboard),
   create an app (a Premium account owns it) with the redirect URI
   `https://ecarlson88.github.io/Nest-Sys/spotify/callback/` and the Web API.
   Copy its Client ID.
2. Open the app on the unit. With no sign-in it shows a QR code; the unit must
   be on Wi-Fi, and your phone on the same Wi-Fi.
3. Scan the code, paste the Client ID, and approve on Spotify's page. The unit
   shows the player when it is done.

The setup page runs on the unit (port 8480) only while the QR code is shown,
and only answers a link that carries the code on the screen. The app also
shows the QR code again if Spotify stops accepting the saved sign-in.

The result is `credentials.json` in the app's folder
(`/media/data/apps/spotify/`), written with mode 600; never commit it:

```json
{ "client_id": "<your Client ID>", "refresh_token": "<a refresh token>" }
```

Spotify sometimes sends a new refresh token; the app saves it in place.

## Putting it on a unit

`package/` is the folder `nest-app pack` takes: `app.json`, and `icon.png`,
Spotify's own green icon at 256x256 (this is a personal, non-commercial
project, so it is kept here).
Raise `version` in [`package/app.json`](package/app.json) before packing a new
one. From the repository root, after building as below:

```sh
cargo run -p launcher --bin nest-app -- pack apps/spotify/package \
  --program target/armv7-unknown-linux-musleabihf/thermostat/spotify -o .work/spotify.nestapp
cargo run -p launcher --bin nest-app -- install <unit> .work/spotify.nestapp
```

An update keeps `credentials.json` and `logo.png` in the app's folder.

## Tried on the unit

On a gen 3: a real sign-in from Android Chrome, and playing, pause, skip and
volume against a real account (volume greys out on a phone, as Spotify says).
The binary is about 2.1 MB and uses about 12 MB resident.

Still to check, at low priority, in [#28](https://github.com/ecarlson88/Nest-Sys/issues/28):
sign-in from iOS Safari, the poll and memory over a long run, the simple
controls (only run in the simulator so far: whether the text on the art's
foot reads well on the screen, and the memory of the larger art), and
`APPS.md`'s "Before calling an app done".

## Building for the unit

`ring`, which rustls uses, compiles some C, so the build needs a C compiler
for the unit: cargo-zigbuild (as `APPS.md` says), or plain cargo with clang:

```sh
CC_armv7_unknown_linux_musleabihf="clang --target=armv7-unknown-linux-musleabihf" \
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld \
CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes" \
cargo build --locked --profile thermostat --target armv7-unknown-linux-musleabihf -p spotify
```

The binary is about 2.0 MB (1.06 MB before the network thread).

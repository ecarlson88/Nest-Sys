# Spotify

A remote for Spotify on the launcher: play, pause, skip and volume for
whatever is playing on your account, with the track, artist and album art.
What it does and why is in [DESIGN.md](DESIGN.md); how it is built, in
[PLAN.md](PLAN.md). The rules every launcher app keeps are in
[APPS.md](../../tools/launcher/APPS.md).

**Status: M3, the network thread; sign-in is by hand until M4.** On a unit the
app talks to Spotify's Web API once it has saved credentials (below). The
simulator still answers with one made-up track and a test image as its art,
made for this repository.

## In a browser

```sh
cargo test -p spotify
cargo run -p spotify     # then http://127.0.0.1:8480
```

The mouse wheel turns the ring, and a click or Space is the click; hold Space
to hold. `cargo run -p spotify -- --logo PATH` tries a PNG logo on the logo
screens.

## The logo

Spotify's logo is its trademark, so it is not in this repository. To show it,
put a PNG named `logo.png` (transparent, at most 512 px a side; it is drawn
160 px across) in the app's folder on the unit, `/media/data/apps/spotify/`.
Without it, the app writes "Spotify". Check Spotify's brand guidelines first.

## Credentials (until the setup page, M4)

On a unit the app starts signed in when `credentials.json` in its folder
(`/media/data/apps/spotify/`) holds your Client ID and a refresh token, and
shows its setup screen when it does not:

```json
{ "client_id": "<your Client ID>", "refresh_token": "<a refresh token>" }
```

Create the app in Spotify's developer dashboard (a Premium account owns it),
then get a first refresh token once with Spotify's
[authorization code with PKCE flow](https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow),
with the scopes `user-read-playback-state user-modify-playback-state`. Keep the
file private (the app writes it with mode 600) and never commit it. Spotify
sometimes sends a new refresh token; the app saves it in place.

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

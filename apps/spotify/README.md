# Spotify

A remote for Spotify on the launcher: play, pause, skip and volume for
whatever is playing on your account, with the track, artist and album art.
What it does and why is in [DESIGN.md](DESIGN.md); how it is built, in
[PLAN.md](PLAN.md). The rules every launcher app keeps are in
[APPS.md](../../tools/launcher/APPS.md).

**Status: M2, the screens are drawn; nothing talks to Spotify yet.** The
simulator answers with one made-up track and a test image as its art, made
for this repository.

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

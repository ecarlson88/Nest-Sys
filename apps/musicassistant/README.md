# Music Assistant

A jukebox for [Music Assistant](https://www.music-assistant.io/) on the Nest
launcher: browse your favorites, playlists, radio stations and library, or
search, and play what you pick on any of Music Assistant's players. Then
play, pause, skip and set the volume from the ring. It talks to your Music
Assistant server on your own network, over its API on port 8095, signed in
with a long-lived token.

**State:** built and tested on a computer against a made-up server
(`src/fake.rs`). Not yet tried on a unit or against a real server. The design
is in [DESIGN.md](DESIGN.md), the build plan in [PLAN.md](PLAN.md).

## Setting it up

1. In Music Assistant's web page, open **Profile → Security → Long-lived
   access tokens** and create one.
2. Open the app on the thermostat. It looks for Music Assistant on the
   network and shows a QR code. Scan it with a phone on the same Wi-Fi.
3. The page has the server's address filled in when the app found it. Paste
   the token and save. The app checks it with the server, then lists the
   players. Pick one.

The token is kept in the app's folder (`credentials.json`, readable only by
the app). If it stops working (revoked, or a year passed), the QR code comes
back.

## Using it

- **Menu:** ‹ Back, Favorites, Playlists, Radio, Library, Recent and Search….
  Turn to one and click. Every list starts with **‹ Back**: turn up to it and
  click to go back. Back from the menu goes to the playing screen.
- **Lists** load 50 rows at a time as you turn. Turning fast moves through
  artists, albums and tracks a letter at a time, with the letter shown large.
- **An album or playlist** offers ▶ Play and Shuffle, then its tracks. A
  track plays the album or playlist from that track. **An artist** offers
  ▶ Play, then their albums. A station or track plays at once. What you pick
  replaces what was playing on the player.
- **Search…** opens a keyboard round the top of the ring: turn to a letter,
  click to type it. Search shows the results by kind, up to 10 of each.
- **Playing screen:** the player, artist and title on top, the art in the
  middle with the track's progress around it. The ring moves along six
  controls: **volume**, **previous**, **play/pause**, **next**, **menu** (☰)
  and **players** (the house). A click does it.
- **Volume:** click the speaker, turn to set it (the whole group's for a
  group), click to go back.
- **Players:** click the house for the player list, then click one. Choosing
  a player only changes which one the app controls. It doesn't move the
  music.
- **Long hold** (3 s) exits, from every screen. A shorter hold does nothing.

## Build and install

```sh
cargo run -p musicassistant                  # browser, made-up server: http://127.0.0.1:8480
cargo run -p musicassistant -- --setup       # the same, signed out (page on 127.0.0.1:8481)
cargo run -p musicassistant -- --real        # browser, your own network
cargo test -p musicassistant
cargo run -p musicassistant --example shots -- /tmp/shots   # PNGs of each screen

sh crates/launcher/build-unit.sh musicassistant musicassistant
# pack names the program after its file, and app.json runs bin/musicassistant:
cargo run -p launcher --bin nest-app -- pack apps/musicassistant/package \
    --program .work/surface-target/armv7-unknown-linux-musleabihf/thermostat/musicassistant
cargo run -p launcher --bin nest-app -- install UNIT_ADDRESS musicassistant-0.1.0.nestapp
```

The program for the unit is about 1.3 MB.

## Limits

- Long-lived tokens last a year (Music Assistant's web page says 10 years,
  but the server sets 365 days). Make a new one when the QR code comes back.
- Plain HTTP on your own network, as Music Assistant's own web page uses.
  The token goes over it in the clear.
- The unit and Music Assistant must be on the same network. Without
  multicast, the unit can't use Music Assistant's mDNS announcement, so it
  sweeps its own /24 for port 8095. Elsewhere, type the address on the
  setup page.
- No queueing, moving music between players, or grouping: play it now on
  the player chosen.
- No art in lists, only on the playing screen.
- No remote mode (press to play, double press to skip): issue #47.

# Sonos

A remote for a Sonos room on the Nest launcher: pick a room, then play,
pause, skip and set its volume with the ring. It talks to the speakers
directly over Sonos's local control on port 1400, the same one the Sonos
app and Home Assistant use: no account, no sign-in, no cloud.

**State:** built and tested on a computer, against a made-up household
(`src/fake.rs`). Not yet tried on a unit or with real speakers.

## Using it

- **First start:** it looks for speakers, then lists the rooms. Turn to one
  and click. A household with one room skips the list.
- **Playing screen:** the room, artist and track on top, the art in the
  middle with the track's progress around it. The ring moves along the
  controls from left round the bottom to the right: **volume**, **previous**,
  **play/pause**, **next**, **rooms** (the house). A click does it. Previous
  and next are greyed on radio, TV and Line-In.
- **Volume:** click the speaker icon, turn to set the room's volume (the
  whole group's, keeping the speakers in proportion), click to go back.
- **Rooms:** click the house for the room list; click a room, or hold and
  let go to go back.
- **Remote mode**, like the buttons on a Sonos speaker: the ring is the
  volume, a press plays or pauses, two presses skip, three go back. The
  bottom of the screen shows which does what, and lights the one about to
  happen. A press acts 0.45 s after the last one, so a double press is never
  a pause.
- **Hold and let go** (0.7 to 3 s) switches between the full screen and
  remote mode. The app remembers which you left it in.
- **Long hold** (3 s) exits, from every screen, as in every app. While
  holding, the screen says what letting go will do.
- A change made in the Sonos app shows within 2 s. Grouping changes are
  followed: the room follows the speaker you chose into whatever group it
  joins.

## Finding the speakers

Tried in order, until a speaker answers:

1. The addresses kept from last time in `settings.json`.
2. SSDP (an M-SEARCH, answered unicast, so it works without the unit's
   missing multicast support).
3. A sweep of the unit's own /24 for port 1400.

On a network where none of these work (speakers on another VLAN, say),
write an address by hand:

```sh
on 'cat > /media/data/apps/sonos/settings.json' <<'EOF'
{ "hosts": ["192.168.50.11"] }
EOF
```

## Build and install

```sh
cargo run -p sonos                 # browser, made-up household: http://127.0.0.1:8480
cargo run -p sonos -- --real       # browser, your own speakers
cargo test -p sonos
cargo run -p sonos --example shots -- /tmp/shots   # PNGs of each screen

sh crates/launcher/build-unit.sh   # or, for this app alone:
cargo zigbuild --profile thermostat --target armv7-unknown-linux-musleabihf -p sonos
cargo run -p launcher --bin nest-app -- pack apps/sonos/package \
    --program target/armv7-unknown-linux-musleabihf/thermostat/sonos
cargo run -p launcher --bin nest-app -- install UNIT_ADDRESS sonos-0.1.0.nestapp
```

## Limits

- Sonos's local UPnP control is undocumented and not officially supported.
  It works on S2 firmware today; Sonos could change it.
- Art is fetched only over plain HTTP (the speaker's own `/getaa`, which
  serves nearly all of it). An `https://` art URL shows the empty disc.
- No browsing or queue editing: start music in the Sonos app or a service's
  app; this is a remote for what is playing.
- The unit and the speakers must be on the same network.

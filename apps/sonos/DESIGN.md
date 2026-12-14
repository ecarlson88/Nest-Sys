# Sonos: design

The Spotify app's playing screen and state machine, pointed at a Sonos room
over the local network instead of a cloud API.

## API: local UPnP on port 1400 (decided)

- **Why not Sonos's Control API (cloud):** it needs a developer account,
  OAuth and a relay for the redirect, as Spotify does, and every press goes
  through the internet. The local API needs nothing and answers in
  milliseconds.
- **Services used:** `ZoneGroupTopology` (`GetZoneGroupState`) for the rooms;
  `AVTransport` (`GetTransportInfo`, `GetPositionInfo`, `GetMediaInfo` for
  radio, `Play`, `Pause`, `Next`, `Previous`) and `GroupRenderingControl`
  (`GetGroupVolume`, `SnapshotGroupVolume`, `SetGroupVolume`), always on the
  group's coordinator.
- **Polling, not events:** GENA events would need a server on the unit and
  renewals; a poll every 2 s (15 s with the screen off, and at a track's
  end) is three small requests on the LAN.
- Plain HTTP only, so no TLS on the unit.

## Rooms

- A room is a Sonos group. The list shows `Kitchen + 2` for a group of
  three. Hidden members (Sub, surrounds, a stereo pair's second) are left out.
- The choice is kept as a speaker's UUID, not an address or a coordinator:
  if that speaker joins another group, the app follows it to that group's
  coordinator. Rooms are asked for again every 30 s for that.
- If the saved speaker is gone from the household, the list opens.

## Screens

- Finding, problems, connecting, nothing playing: `look::status`.
- Rooms: `look::drum_ends`.
- Playing: room (18 px, accent) at y 52, artist (22 px, grey) at y 82,
  track (28 px, bold) at y 114; art radius 96 at (240, 250) with a 10 px
  progress ring; Previous (148, 396), Play/Pause (240, 422), Next (332, 396),
  Volume (62, 250), Rooms (418, 250). Volume mode as Spotify's.
- No menu on a hold: a hold that opens a menu sits too close to the 3 s
  exit. Rooms has its own control instead, and the one hold gesture (let go
  before 3 s) switches between the full screen and remote mode, or steps
  back out of the room list. While held, a line above "Hold to exit" says
  what letting go will do.
- Remote mode: the gestures of Sonos's own speaker buttons. Ring = group
  volume, 1 press = play/pause, 2 = next, 3+ = previous, counted with a
  0.45 s gap. Art radius 106 at (240, 256); the volume always on the left
  edge (number over the faded art for 1.2 s after a turn); a legend of the
  three gestures at y 404 with 1, 2 and 3 dots, the pending or just-done one
  lit. Kept in settings.json (`remote`).
- With no art: a mark for the source (note, radio waves, screen).
- Colour: the launcher's accent, as Sonos has no brand colour to borrow.

## Robustness

- Each SOAP call has a 2.5 s limit, each answer a 2 MiB limit, art 1 MiB
  and 2048 px a side. The XML reader never panics on rubbish.
- Two failed polls in a row: "The speaker isn't answering", then Find again
  with the room's last address first (DHCP may have moved it).
- A command the speaker refuses (UPnP fault, such as skipping on radio)
  plays the End sound and polls.
- Volume is throttled to one call every 250 ms, and a volume queued behind
  another is dropped, as in Spotify.

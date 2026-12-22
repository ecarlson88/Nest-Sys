# Music Assistant: design

Agreed with Erik on 2026-12-22, from issue #3. What is marked _call_ was
Claude's proposal, not discussed. Nothing is built. The Music Assistant API
was read from its source on 2026-12-19 (`music-assistant/server` `main`,
`music-assistant-models` 1.1.269); nothing has been tried against a real
server.

## Why

A jukebox on the desk: pick something from Music Assistant's favorites,
playlists, radio or library on the unit itself and play it on any speaker
Music Assistant reaches, then control it like the Sonos app. Not only a
remote for what is already playing.

## Goals

- Browse and play from the unit: Favorites, Playlists, Radio, Library
  (Artists, Albums, Tracks), Recent, and Search.
- The Sonos app's playing screen, for the chosen player.
- Choose which player the unit controls from the playing screen.
- Sign in with a long-lived token pasted on a phone: no username or
  password on the unit.

## Non-goals

- Queueing: no "play next" or "add to queue". Choosing something plays it
  now, replacing what that player was playing.
- Moving music between players (`player_queues/transfer`). Choosing a
  player only changes which one the unit controls; music stays where it is.
- Grouping or ungrouping players, editing playlists, changing favorites.
- Art in lists (_call_: text only, for speed and memory; art on the playing
  screen only).
- Remote mode (the Sonos app's press-count gestures with the ring as
  volume): left out for now, as it needs a hold to enter and leave. Kept
  track of in issue #47.
- Talking to Home Assistant: the app talks to Music Assistant's server only.

## Anti-goals

- Making the ring keyboard the way in: Search sits near the bottom of the
  menu, and nothing else needs typing.
- A hold that does anything but exit: a hold also leaves the app after
  3 s, and holding to go back has proved easy to get wrong. Back is always
  something turned to and clicked.
- A press that starts music by accident: a turn never plays anything, only
  a click on a playable row does.
- Losing the token: it is written only by the setup page, never printed or
  logged.

## Approaches

- **A. Its own app, copying what it needs (chosen).** `apps/musicassistant/`
  copies and adapts the Sonos app's HTTP client, polling, volume throttle,
  art, and list and playing screens; the Spotify app's QR code
  and setup page; the Wi-Fi branch's ring keyboard, cut down for search.
  One pull request in the app's own folder; the launcher, the other apps
  and the Wi-Fi branch are untouched, which matters while no unit is at
  hand to check them again.
- B. Move the shared pieces into `nest-ui` first. Avoids a third copy, but
  `AGENTS.md` makes a shared change rewrite Sonos and Spotify in the same
  pull request, untestable on a unit for now.
- C. Move only the keyboard into `nest-ui`. Still a shared change, and the
  untried Wi-Fi branch would need rebasing again; not worth it for a search
  that is rarely used.

Gathering the copies into `nest-ui` is its own later pull request, once
three apps carry them and a unit is at hand.

## The server's API

- Plain HTTP on the LAN, port 8095 by default. Every command is
  `POST /api` with `{"message_id": "<n>", "command": "...", "args": {...}}`
  and `Authorization: Bearer <token>`; the answer is JSON. No WebSocket
  (_call_: polling, as Sonos; a WebSocket client would be the only new kind
  of code).
- `GET /info` needs no token (checked in the source): used to recognise
  a server when sweeping.
- Errors: 401 means signed out (token expired or revoked); a 503 "Setup
  required" means a server with no users.
- Long-lived tokens last **365 days** (`TOKEN_LONG_LIVED_EXPIRATION` in
  `controllers/webserver/auth.py`; the web page's "10 years" is out of
  date) and do not renew.

Commands used:

| For            | Command                                                                                        |
| -------------- | ---------------------------------------------------------------------------------------------- |
| Players        | `players/all`, `players/get`                                                                   |
| Controls       | `players/cmd/play_pause`, `next`, `previous`, `volume_set`, `group_volume`                     |
| Lists          | `music/{artists,albums,tracks,playlists,radios}/library_items` (`favorite`, `limit`, `offset`) |
| Letter jumps   | `music/{artists,albums,tracks}/letter_index`                                                   |
| Inside an item | `music/albums/album_tracks`, `music/playlists/playlist_tracks`, `music/artists/artist_albums`  |
| Recent         | `music/recently_played_items`                                                                  |
| Search         | `music/search` (`media_types`, `limit`)                                                        |
| Play           | `player_queues/play_media` (`queue_id`, `media`, `start_item`, `option: "replace"`, `shuffle`) |

What a player reports (`Player` in the models package): `player_id`,
`name`, `available`, `enabled`, `hide_in_ui`, `playback_state`,
`volume_level`, `group_members`, `synced_to`, `group_volume`,
`elapsed_time` with `elapsed_time_last_updated`, and `current_media`
(`title`, `artist`, `album`, `image_url`, `duration`, `uri`). Art is fetched
from `image_url`; on the server's own `/imageproxy/<id>` a `size` query
asks for a small one.

## Setup and sign-in

- **Settings:** `settings.json` in the app's folder: server address,
  chosen player. **Token:** `credentials.json`, mode 600,
  written only by the setup page (as Spotify's).
- **Finding the server** (_call_): the address from settings first, then a
  sweep of the unit's /24 for port 8095 answering `GET /info`. The unit has
  no multicast, so Music Assistant's mDNS (`_mass._tcp`) is not used. An
  address can also be typed on the setup page.
- **First start, or after a 401:** a QR code. The phone opens a page served
  by the unit (Spotify's setup server) with two fields: the server address,
  filled in when the sweep found one, and the token. The page says where to
  make one: in Music Assistant, Profile → Security → Long-lived access
  tokens, named "Nest". Saving checks the token with `players/all` before
  keeping it; a wrong one is refused on the page.
- The token travels over plain HTTP on the LAN, as all of Music
  Assistant's API does on port 8095.

## Screens

### Menu (the app's home)

```text
  Now playing  ♪ Kitchen
▸ Favorites
  Playlists
  Radio
  Library
  Recent
  Search…
```

- Favorites opens Artists, Albums, Tracks, Playlists, Radio (each a
  `library_items` with `favorite: true`). Library opens Artists, Albums,
  Tracks.
- Opening the app goes to the playing screen when the chosen player is
  playing, otherwise to the menu (_call_).

### Lists

- Turn to move, click to open or play. A hold only exits (3 s), as in
  every app.
- Every list, the menu and the player list start with a **‹ Back** row,
  drawn as the launcher's Get apps back pill (`pill_button` in
  `crates/launcher/src/render.rs`). A list opens on its first real item,
  so Back is one detent up. In the menu, Back goes to the playing screen.
- An album or playlist opens with **▶ Play** and **Shuffle**, then its
  tracks. An artist opens with **▶ Play**, then their albums.
- A track plays now, followed by the rest of its album or playlist
  (`play_media` with the album or playlist as `media` and the track as
  `start_item`). A station, Play or Shuffle plays now. Each then shows the
  playing screen.
- Long lists load in pages of 50 as the ring nears the end, sorted A–Z. A
  fast turn on Artists, Albums or Tracks jumps by letter using
  `letter_index`, showing the letter large while it does (_call_).
- Empty list: "Nothing here". A list that fails to load: the problem, with
  Try again.

### Search

- The ring keyboard from the Wi-Fi branch (`crates/launcher/src/keyboard.rs`
  on `ccr-d7dff9da-b93u6y`), copied in and cut down: lower-case letters,
  digits and space, ⌫, ✓ and **‹ Back** (leaves without searching); text
  shown as typed (it is not a password).
- ✓ runs `music/search` for artists, albums, tracks, playlists and radio, 10
  each, shown as one list with a heading per kind, empty kinds left out.
  Results open and play as in any list.

### Playing

As the Sonos app (`apps/sonos/DESIGN.md`, "Screens"): player name, artist
and track on top, art with a progress ring in the middle; Volume on the
left, Previous, Play/Pause and Next along the bottom, and on the right the
house control, which here opens the **player list**; choosing a player
returns to the playing screen. No remote mode, and no hold-and-let-go.

- **Menu** (☰), Erik's choice: a sixth control on the ring's path, after
  Next and before the house, opens the menu.

  ```text
     🔊    ( art )    🏠
       ⏮    ⏯    ⏭   ☰
  ```

- Volume of a group leader is the group's (`group_volume`), otherwise the
  player's (`volume_set`), throttled as in Sonos.

### Players

- Every player that is `available`, `enabled`, not `hide_in_ui` and not
  `synced_to` another; a group leader shows as `Kitchen + 2`.
- Choosing one only switches which player the unit controls; kept by
  `player_id`. If the saved player is gone, the list opens.

## Polling and robustness

- `players/get` for the chosen player every 2 s with the screen on, 15 s
  off, at once after any command, and at a track's end: Sonos's `Poller`.
  The player list is asked for again every 30 s while shown.
- Each request has a 2.5 s limit (_call_: 8 s for `music/search`, which
  asks streaming services), answers 2 MiB, art 1 MiB and 2048 px a side.
  The JSON reader never panics on rubbish.
- Two failed polls in a row: "Can't reach Music Assistant", then a new
  sweep with the last address first.
- A command refused by the server plays the End sound and polls.

## Left to the builder

- How the menu and lists are drawn beyond the gestures above (start from
  Sonos's `look::drum_ends`), and the Menu icon.
- The setup page's wording, within what is said above.
- Page size and the speed that counts as a fast turn.
- The made-up server for tests and the simulator (as Sonos's `fake.rs`):
  a few players, one a group, a small library, a radio and search results.

## Open, for a unit with a real server

- How quickly `library_items` and `search` answer on Erik's server, and
  whether 50 a page feels right.
- Memory and binary size with art and long lists (Sonos is the reference).
- That `play_media` with `start_item` plays the rest of an album or
  playlist after the chosen track, as its docstring says.

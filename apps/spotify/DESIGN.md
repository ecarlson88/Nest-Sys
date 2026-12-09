# Spotify: design

A remote for whatever is playing on the user's Spotify account. This is the
design as settled in issue [#1](https://github.com/ecarlson88/Nest-Sys/issues/1)
and its work plan; how each milestone is built is in [PLAN.md](PLAN.md).

A control surface app for Spotify: the unit is a remote for whatever is playing on the user's Spotify account.

## Playing screen (decided)

Four controls on screen: **skip back**, **play/pause**, **skip forward** and **volume**. The screen also shows the **track**, **artist** and **album art**.

Layout on the round screen:

- **Top: two rows of text.** The artist on the first row, the track on the second. Keep clipping by the round edge to a minimum. A name too long for its row is cut short with "…".
- **Middle: the album art**, centred. It's sized small enough for the two text rows to fit above it.
- **Bottom: skip back, play/pause and skip forward**, in a row that curves slightly to follow the edge of the display.
- **Volume:** at the middle of the left edge, for now.

In volume mode, the volume ring is drawn around the edge of the display.

The album art is drawn with a **round mask** to suit the round screen. This goes against Spotify's design guidelines (artwork in its original form, uncropped, 4 px corners). That's accepted, because the app is for personal use in Development Mode and won't apply for extended quota.

- **Turning the ring** moves between the controls. The selected one is highlighted.
- **Clicking** skip back, play/pause or skip forward does it straight away.
- **Clicking volume** enters volume mode, and a ring around the edge of the display shows the level:
  - Turning the ring sets the volume.
  - Clicking goes back to choosing a control. There's no mute.
- It always controls the **active device**, so there's no device picker.
- If the active device doesn't allow remote volume (`supports_volume` false), the volume control is greyed out.

### Feedback: close to real time

The Web API doesn't push changes, so:

- Poll `GET /v1/me/player` **every 5 seconds** for now. Tune it once measured on a unit.
- A change made elsewhere (e.g. on a phone) shows within 5 s. The track's progress can count up on the unit between polls.
- Re-read straight after every command, so the screen follows a click within a moment.
- Show the change on screen as soon as the user acts, and correct it from the next poll.
- While the ring is turning in volume mode, send volume at most every ~250 ms, plus the final value when turning stops.
- On `429`, wait as long as `Retry-After` says.

### Other states

- **Nothing playing or no active device:** the Spotify logo.
- **A problem** (no network, rate limited, Premium needed, …): the Spotify logo with a short, friendly message below. For example "Can't reach Spotify. Check Wi-Fi."
- **Sign-in expired or revoked:** the logo, a message ("Sign in to Spotify again") and the setup QR code right on that screen. It starts the same setup page as the first sign-in, with the saved Client ID filled in. Settings also has a "Sign in again" entry.
- **The Spotify logo** is Spotify's trademark, so it's kept off the repository, like the Q-SYS logo, and put on the unit separately. Check Spotify's brand guidelines before publishing the app.

## API: Spotify Web API (decided)

The app uses the official Web API's player endpoints (`/v1/me/player`). The unit doesn't play audio, so a Spotify Connect receiver (librespot) isn't used.

Limits to design around:

- Controlling playback needs **Spotify Premium**.
- A Development Mode app (since Feb/Mar 2026) must be owned by a Premium account and can have at most **5 users**. Extended quota is mostly granted to large companies, so **each user registers their own Client ID** in Spotify's developer dashboard.
- The API doesn't push changes: the app polls the current playback state and backs off on `429`.
- Outbound HTTPS to `accounts.spotify.com` and `api.spotify.com`. The unit's system certificates are old, so the app likely ships its own roots (e.g. rustls with bundled roots).

## Sign-in: QR code and a relay page on GitHub Pages (decided)

Since 27 Nov 2025, Spotify only accepts redirect URIs that are HTTPS or an explicit loopback IP (`127.0.0.1`). So it can't send the phone back to `http://<unit>/` directly.

1. The unit makes a PKCE verifier, which stays on the unit, and a one-time `state`.
2. The user scans a QR code on the unit and, on their phone, opens Spotify's authorize page. The unit's LAN address travels in `state`.
3. Spotify redirects the phone to a static HTTPS relay page on this repository's GitHub Pages site, `https://ecarlson88.github.io/Nest-Sys/spotify/callback/`. The relay forwards it to `http://<unit address>/callback?code=…&state=…`. The phone must be on the same Wi-Fi as the unit.
4. The unit checks `state`, trades the code and verifier for tokens, and saves the refresh token in `/media/data/apps/spotify/`.

Each user registers that URL as the redirect URI in their Spotify app.

Before Pages is turned on, `docs/` is cleared of unfr0zen's website and its `CNAME` (`unfr0zen.com`) is removed. This repository is a fork of `unfr0zen/unfr0zen`, and `docs/` becomes Nest-Sys's own site (#4).

The relay forwards only to private LAN addresses (RFC 1918), so it can't be used as an open redirect. The code it passes on is useless without the verifier.

## Entering the Client ID

**Proposed: the app serves its own setup page.**

While the setup screen is open, the app runs a small plain-HTTP server (like `nest-ui`'s simulator server in `crates/nest-ui/src/sim.rs`). The QR code opens it with a one-time code. The page takes the Client ID and starts the Spotify sign-in, and the same server receives `/callback`. So one QR code covers the whole setup.

- The server only runs while the setup screen is shown, and refuses requests without the one-time code.
- With PKCE there's no client secret, and the Client ID isn't secret.

**Fallback:** write the Client ID to a file in `/media/data/apps/spotify/` over SSH.

**Later:** if Sonos or Music Assistant need the same thing, move the setup page into `nest-ui`, or into a settings page in the launcher shared by all apps.

## References

- <https://developer.spotify.com/documentation/web-api/concepts/redirect_uri>
- <https://developer.spotify.com/blog/2025-02-12-increasing-the-security-requirements-for-integrating-with-spotify>
- <https://techcrunch.com/2026/02/06/spotify-changes-developer-mode-api-to-require-premium-accounts-limits-test-users>

## Decided since (2026-12-03)

1. **Screen off while playing:** the launcher's screen-off setting. Poll every 30 s while the screen is off, once as soon as it wakes, and fetch no art while it's off.
2. **Track progress:** a thin ring around the art, peeking out from behind it (10 px, about 6 px showing, no track). It also sets a poll for when the track should end.
3. **Port:** a fixed 8480, carried in `state`; not port 80.
4. **Problem messages,** under the logo:
   - No network or a timeout: "Can't reach Spotify. Check Wi-Fi."
   - Rate limited (429): "Spotify asked us to slow down. Trying again soon."
   - Not Premium (403): "Spotify Premium is needed to control playback."
   - Spotify's own error (5xx): "Spotify isn't responding. Trying again."
   - Sign-in expired: "Sign in to Spotify again", with the QR code.
   - No Client ID yet: the setup screen (QR), not a message.
5. **Volume mode:** the art and progress ring fade to 15% and the level shows over the art. **Colour:** Spotify green for the arcs and the selection.

## Calls made in the M1 plan

- **Control order:** the ring steps Volume → Previous → Play/Pause → Next, clockwise forward (left to right across the screen), and stops at the ends with `End`. It starts on Play/Pause.
- **Greyed volume** (`supports_volume` false) is skipped by the ring rather than selectable.
- **Previous and Next** change nothing on screen until the poll that follows; only Play/Pause is shown at once.
- **The menu** (hold, then release) has two items, "Sign in again" and "Back", and closes itself after 15 s untouched, as pomodoro's does.

## The face (M2)

As the approved mockup (v3), in face pixels on the 480 circle:

- Artist row at y 62 (24 px, grey) and track row at y 98 (30 px, bold,
  white), each cut short with "…" to the circle's width at its height, less
  20 px a side.
- Album art centred at (240, 240), radius 106, clipped round; a dark grey disc
  until it comes. Art is at most 512 KiB and 1024 px a side, cropped to its
  centre square and scaled once to 212 px.
- Progress ring: radius 107, 10 px, Spotify green `#1ed760`, from 12 o'clock,
  half under the art.
- Controls (icons 28 px): Previous (148, 396), Play/Pause (240, 422), Next
  (332, 396), Volume (62, 240). The selected one is ringed in green. During a
  hold, the bottom three make way for "Hold to exit".
- Volume mode: art and ring at 15%, the level large over the art, the green
  volume ring around the edge, the Volume control filled green.
- Logo screens: `logo.png` from the app's folder, 160 px across at y 200, or
  the word "Spotify"; their message from y 290.

## Sign-in as built (M4)

- The setup screen shows a QR code of `http://<unit address>:8480/setup?k=<key>`
  (a 24-hex one-time key made when the server starts). With no private
  address it shows "Connect to Wi-Fi to set up"; with port 8480 taken, "Can't
  start setup. Port 8480 is in use." Either is tried again every 5 s.
- The server is one thread, one connection at a time: request head at most
  8 KiB, body 2 KiB, 5 s in all, with a CSP and no referrer. It runs while
  the screen asks for setup (not signed in, or Spotify refused the saved
  sign-in) and stops once signed in.
- `GET /setup?k=` is the form; `POST /start` takes the Client ID (32 hex) and
  the key, makes the PKCE verifier and a `state` (nonce and the unit's
  address, as the relay page reads it) and answers 303 to Spotify. One
  attempt at a time, good for 10 minutes. `GET /callback` checks `state`,
  trades the code for tokens, saves `credentials.json` and ends setup.
- Tokens, codes, the verifier and the key never reach logs or pages. The Client
  ID is not secret and is filled into the form when one is saved.

## Simple controls (built, 2026-12-09)

A second layout for the playing screen, chosen in the menu. The full layout
stays as it is. Both use the same sign-in, polling, art and volume sending.

**Why:** after using the full layout, a remote with only play/pause and
volume is enough, and a bigger picture is nicer than four small buttons.

**Goals:** a bigger picture; click and ring do one thing each, with no ring
stepping between controls.
**Non-goals:** a different app, a second sign-in, changes to the full layout.
**Anti-goal:** the two layouts tangled into one state machine.

### Setting

- The menu (hold, then release) gets a middle row, **Controls: Full** or
  **Controls: Simple**, between "Sign in again" and "Back". Clicking it
  switches and saves, and the menu stays open.
- Saved as `settings.json` in the app's folder, `{ "controls": "simple" }`;
  anything missing or unreadable means Full. An update keeps it.

### Simple layout

- **Click** toggles play/pause, shown at once as in the full layout.
- **Ring** is always volume, the same throttled sending. A device without
  volume support (`supports_volume` false): the ring does nothing.
- **No** previous, next or control icons. Hold still opens the menu, long
  hold still exits.
- **Art:** 340 px across, centred (radius 170), clipped round. The progress
  ring peeks out behind it as now.
- **Text:** artist (22 px, grey) and track (28 px, bold, white) on the
  bottom of the art, over a dark gradient that fades from clear to about 85%
  black. Always shown.
- **After a click:** the art dims to 15% and a large play or pause icon shows
  over it, for about a second, then fades back.
- **While the ring turns:** the art dims to 15% as in the full layout's
  volume mode, the green volume ring is drawn round the edge and the level
  shows over the art; it fades back once the ring stops.
- Logo, problem, sign-in and setup screens are unchanged.

### Approaches considered

1. A separate app: needs a second sign-in or shared code. Dropped.
2. A flag through the existing state machine: ties the layouts together.
   Dropped.
3. **Chosen:** a setting, with Simple as its own small handling and drawing
   code beside the full layout.

### Calls made while building

- The text stays on the art's bottom edge in every state; the gradient
  fades with the art. The rows sit at y 334 (artist) and 366 (track) so the
  track name stays on the art.
- The icon shows the state the click led to: pause bars when paused, a play
  triangle when playing. It holds 600 ms and fades over 400 ms.
- No sound on a ring turn when volume is unsupported.
- "Hold to exit" shows under the track, over the art's foot.
- Art is decoded at 340 px; the full layout scales it to 212 when it draws.
- The menu's list does not wrap, as the ring does not: nothing is drawn
  above the first row.
- In a browser the choice lasts the session (`-- --simple` starts with it);
  on a unit it is saved to `settings.json`.

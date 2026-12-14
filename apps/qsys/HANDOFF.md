# Nest Gen 3 as a Q-SYS control surface — handoff

> **New session? Start with [NEXT_SESSION.md](NEXT_SESSION.md)**: where things stand, Erik's decisions and the next steps. Parts of this file below are earlier notes; where they disagree with README.md or the code, those are current.

## Hardware session checklist

For the day the gen 3 arrives. Facts come from this repository (README.md,
`docs/integrations/`, the app's own text); **[unknown]** marks what only the
unit will tell.

### Seen on Erik's unit (2026-11-14, stock software, before rooting)

- USB alone powers it, but the stock UI only asks to be put on its wall
  base; the backplate simulator (step 3) is meant for running off the wall
  **[not yet verified]**.
- Stock text entry, a model if the surface ever needs one: a-z laid around
  the edge, a white dot on the letter the ring has reached; shift, space and
  delete at the lower right; back, a check mark (enter) and "123" (digits
  and symbols) along the bottom; the text field in the middle, a teal pill
  (a lock icon for a password). Erik: "it does work well".
- Stock choice pages (the clock's 12/24 hour): the current value at the top,
  the choices as a list with a check mark on the one in force and a teal
  pill on the one the ring is on, DONE at the bottom.

### Erik's unit as patched (2026-11-14)

- Gen 3, Display-3.7 (diamond3-dvt), i.MX6SoloX; firmware 6.3-5 (kernel
  4.1.15-6.3-5), on root0. NAND backup taken first.
- Patched with the upstream Windows release, unfr0zen v0.5.0: SSH (key
  only, ECDSA), USB root shell, MQTT, Zigbee, Doom, external temperature,
  block cloud, an NTP server. The extras are on purpose, to watch nestlocal
  live (ring, hand-over, sleep). No backplate simulator.
- The patch log shows the framebuffer as 480x640x32 at U-Boot (`bdinfo`).
- The USB root shell works (the app confirmed uid 0).
- **`/media/data` is mounted `noexec`** (`rw,sync,nodev,noexec,noatime`;
  20 MB, almost empty); the root file system is `rw`. Programs go in
  `/nestlabs/sbin` as unfr0zen's do. The unit has **no `scp` and no SFTP
  server**: files go over `ssh ... "cat > FILE"` (from Windows, through
  `cmd /c` so that `<` passes bytes unchanged).
- `/dev/fb0` is `mxs-lcdif`; four input devices, `event0` to `event3`; one
  backlight, `1-0063`; 500 MB of memory, about 170 MB free.
- **First `--diag` run (2026-11-14) [verified]:** framebuffer 480x640
  visible, 480x1280 virtual (two pages; nlclient was showing the second,
  y 640), 32 bits, red 16 / green 8 / blue 0 (XRGB8888), stride 1920, pan
  step y 1: as `device.rs` assumed. Inputs: `event0` snvs power key
  (KEY_POWER), `event1` pwm-beeper, `event2` the ring (`REL_DIAL`, both
  signs), `event3` gpio-keys, the click (`KEY_ENTER`). Backlight 1757 of 2047. The program ran from `/nestlabs/sbin` through the launcher's
  hand-over; turns, clicks and a 0.7 s hold were all read.
- **First run of the real screen (2026-11-15) [verified by Erik]:**
  `nest-surface.sh CORE` on the unit connected to Designer's emulation on
  Erik's PC and worked as intended, ring and click driving it. Lists at 30
  steps a turn and part-steps dropped on press came in with this build.
  Stopping emulation showed "Connecting…"; starting it again reconnected
  by itself. The thermostat screen never showed through. Erik: the gain
  page felt a bit steppy (being narrowed down); the other screens and the
  ring's feel were fine.
- **On USB power alone, off its base (2026-11-15) [verified by Erik]:** the
  surface took the screen over the stock "reconnect to base" message and
  worked, `--diag` and against Designer. With the Core moved off the main
  loop, the gain page now looks smooth. Whether it sleeps on USB: being
  watched.
- SSH was found not running after ~8 h of uptime although its config was
  right and it had started at boot (`Test-NetConnection` good right after a
  reboot); the start script's checks (`$CHECK`, `unlocked`) both pass. Cause
  not found yet; being re-checked after some hours. A monit rule restarting
  sshd would be the robust fix once the cause is known.
- **Sensors (2026-11-15):** the kernel knows only `lm3695` (backlight,
  i2c-1 0x63) and `pfuze200` (PMIC, i2c-3 0x08) on I2C, so proximity and
  ambient light are not kernel devices; probably behind a microcontroller
  (the teardown's STM32?) talking to nlclient over serial: unconfirmed. An
  IIO ADC `2284000.adc` has four unexplained channels (`in_voltage0..3_raw`);
  the ring is `2280000.adc`. **None of its four channels follows light
  or a hand** (Erik covered the front, uncovered it and shone a torch on
  it, 2026-11-16): not the light or proximity sensor. Channel 2 follows the
  ring: steady at rest, swinging while it turns, settling at a new level
  where it stops (2869, 2715, 2438): a raw angle sensor, it seems. Channel
  3 dips between ~1400 and ~960 at random (unknown); 0 and 1 hold steady. Serial ports:
  `ttymxc0` (the console), `ttymxc1`, `ttymxc4`, `ttymxc5`; **nlclient holds
  only `/dev/ttymxc5`**, presumably its link to the backplate (unconfirmed;
  on USB power nothing answers, hence "reconnect to base"?). Whether the
  head's light and proximity sensors come through it is unknown. Reading it
  while nlclient runs would steal its bytes: listen on the sacrificial unit
  with nlclient stopped (`--exclusive`).
- The backlight driver logs "Setting ramp_rise_time 250 msec / ramp_fall_time
  2000 msec" on every write; the first backlight build rewrote it every 2 s
  (its check), now compared with what the driver reads back.
- **Backlight pulsing [verified in the code]:** during the hand-over,
  unfr0zen's patched nlclient runs a keeper thread that calls
  `wake_display` every 2 s (`platform/common/nlclient/src/custom_screen.c`):
  it marks activity and returns `nlUIResultLightDisplay`, which relights
  the display at nlclient's brightness. Against our own backlight that
  pulsed every 2 s. Now: with the hand-over the surface leaves the
  backlight alone (`--no-backlight`, passed by the launcher); with
  `--exclusive` the launcher stops nlclient and the surface owns it.
- **nlclient adjusts brightness to room light [verified, 2026-11-16, on the
  base, surface not running]:** backlight ~1823 uncovered, sinking to
  ~1780 covered, rising to ~1991 under a torch, changing about once a
  second and smoothly: so an ambient light sensor exists and nlclient reads
  it, though Linux shows no sensor device (the source is unknown;
  `ttymxc5` is the lead). **And a far-field presence sensor [verified
  by Erik, 2026-11-16]:** out of its view (moving side to side 4-5 ft
  away) the backlight goes to 0 after a short delay; back in view it is on
  again within a second. Probably what Nest calls Farsight [from memory].
  A candidate trigger for Q-SYS (room occupancy) and for waking the
  surface; but in hand-over the keeper relights every 2 s, hiding it, and
  with `--exclusive` nlclient is gone: the sensor must be read directly
  (source unknown; `ttymxc5` the lead; nlclient's log may name it).
  In hand-over mode the surface gets this for free (nlclient keeps the
  backlight); with `--exclusive` it would need the sensor read itself.
- **Sensor names inside nlclient** (its program text, 2026-11-16):
  `MSG_ALS`, `MSG_PIR`, `MSG_PIR_BUF`, `MSG_NEAR_PIR`, `ReceiveMsgProx`,
  `ReadALSSensor`, `UpdateALSSummary`, `AmbientLightBin`,
  `AmbientLightThreshold{High,Low}`, `BufferedProximity`, `mProxBuffer`,
  `mTimeOfLastBuffered{ALS,PIR,Prox}`, `PIRState`, `Farsight`,
  `FarsightLevel`, `nlWakeupReasonProx`, `Nest:Occupancy`,
  `OccupancySummary`, `OccupancyScaleFactor`, `nlEventOccupancy`. So light
  and presence (a far PIR and a near one) reach nlclient as messages,
  presumably over `ttymxc5` from a microcontroller, and nlclient builds
  occupancy from them. `ttymxc5` as nlclient set it: **115200 baud, 8N1,
  hardware flow control (`crtscts`), raw** (`stty -F /dev/ttymxc5 -a`,
  read-only). Next: capture on the sacrificial unit with nlclient
  stopped.
- **First capture on the sacrificial unit (2026-11-20, USB power only)
  [verified]:** with nlclient stopped, `ttymxc5` set as above, 30 s of
  `cat` read **0 bytes**, no error, while Erik covered the front, lit it
  and walked away and back. Expected if `ttymxc5` is the base's link;
  inconclusive for the sensors. Next: the same capture on a powered base
  (24 V AC; Erik is getting an adapter, as whether the base takes 24 V DC
  is unknown).
- **Stopping nlclient [verified, 2026-11-20]:** it ignores SIGTERM (five
  `kill`s a second apart left it running) and stops on SIGKILL; after
  `monit unmonitor nlclient` nothing starts it again. The launcher's
  `--exclusive` (five TERMs, then KILL) therefore works, taking ~6 s. A
  `cat` started while nlclient still ran ended at once with nothing read.
  The USB shell stayed up the ~40 s nlclient was stopped (too short to say
  whether the unit sleeps).
- **`ttymxc5` on a powered base talks unasked [verified, 2026-11-21]:**
  the sacrificial unit on its base at 24 V AC (a wiring error shown: no
  heating or cooling wires), nlclient stopped, 30 s of `cat`: 1106 bytes,
  ~1 frame pair a second. Frame: `d5 d5 aa 96`, type (u16 LE), length
  (u16 LE), payload, CRC-16/XMODEM (poly 0x1021, init 0, LE) over type,
  length and payload; all 53 frames parsed check. Seen: `0x0a` (4 bytes,
  all zero) and `0x15` (12 bytes, all zero), each about once a second;
  `0x02` once at the start (`fa 07 70 01`: 2042, 368?); `0x0b` once (16
  bytes: `01 16 0a 00 00 00 00 00` then u16s 3566, 4665, 3934, 5652);
  `0x16` (1 byte) three times near the end, `20`, `20`, `02`. Erik ran it
  from another room: nobody in view and the room completely dark, so
  nothing he did caused the `0x16`s, and zeros in `0x15` may be darkness.
  Meanings unknown. Whether the sensors sit in the base or the head
  is still unknown: on USB alone the line was silent either way.
- **The base resets and then goes quiet [verified, 2026-11-21]:** a second
  capture (nlclient stopped again, dark room) streamed `0x0a`/`0x15` as
  before for ~10 s, then sent `0x17` (`20 00`), then text messages (type
  `0x01`, ASCII): `BRK`, three zero bytes, `1.5.39 2023-09-08 01:42:59 K`
  (the base's firmware, it seems), `0x04` and `0x09` status frames, and
  `*sense 00a9 0999 0000 0000 0000 0000 0000 0000 07e2 0808 0808; detect
05c0 0304` (wire sensing?). After that **nothing for 30 s**: the base
  seems to wait for the host to start it, which nlclient does. One frame
  lost a byte (`d5 aa 96`), so reads can drop bytes. Why it reset (a
  watchdog on host silence, or the break) is unknown. So reading the
  sensors without nlclient means speaking the host's side; next, learn it
  by tracing nlclient's reads and writes on `ttymxc5` while it runs.
- **A freshly powered base sends no sensor frames [verified, 2026-12-13,
  a second unit]:** a 3rd-gen head on 6.5-14 with the launcher installed
  (so nlclient never ran), pushed onto a house base at 24 V AC with its
  HVAC wired, `ttymxc5` read-only (`stty` as above, then `cat`) for 120 s.
  The base sent `*HVAC power up` (type `0x01`), its firmware
  `1.5.35 2021-07-18 03:10:43 K` (the sacrificial base has 1.5.39),
  `0x04` (`01 01 01 00 00 00 00 00 00 00 01 00 00`), `0x09`
  (`01 01 00 00 01 01 00 00 00 00 00 00 00 00 00`) and the line
  `*sense 07cb 0999 0000 0000 0000 0000 0000 0000 07c0 07bc 07b8; detect 0654 09cd`,
  then nothing but the same `0x04` and `0x09` again about 60 s later. **No
  `0x0a`, `0x15` or `0x16` at all**, through a hand waved in front, a walk
  out of view and back and the front covered. So the `0x0a`/`0x15`
  streamed in the 2026-11-21 capture were most likely left running by
  nlclient before it was stopped: a base nobody has started does not
  report the sensors. Reading them needs the host's start-up (the
  set-up burst below), which writes to the base: try it on a bench base
  powered by a 24 V AC transformer on R and C only, never on a base wired
  to an HVAC system. Nothing was written to the port, and the HVAC did
  nothing during the test.
- **Stopping nlclient lets the unit sleep and SSH die [seen again,
  2026-11-21]:** after the capture SSH reset and then timed out until Erik
  woke the unit at the ring; nlclient was found running afterwards.
- **nlclient holds two serial ports on the sacrificial unit, on its base
  [verified, 2026-11-21]:** `/proc/$(pidof nlclient)/fd` shows fd 39 ->
  `/dev/ttymxc4` and fd 66 -> `/dev/ttymxc5` (on Erik's house unit only
  `ttymxc5` was seen). What `ttymxc4` is for is unknown. The unit has no
  `strace`, `ltrace`, `gdb` or `busybox`, and no `/sys/power/wake_lock`
  (`/sys/power` has `pm_async`, `pm_freeze_timeout`, `pm_print_times`,
  `pm_test`, `state`, `wakeup_count`).
- **nlclient's side of `ttymxc5`, traced [verified, 2026-11-21]:** a
  static `strace` 6.1 (built from Debian's source with zig, bundled kernel
  headers; copied to `/nestlabs/sbin/strace`) attached to the running
  nlclient (`-f -p PID -P /dev/ttymxc5 -P /dev/ttymxc4 -tt -xx -s 4096 -e
trace=read,write,readv,writev,ioctl`) for 60 s: dark 20 s, a lamp on 20
  s, off 20 s, nobody in the room. Only fd 66 (`ttymxc5`) had traffic;
  `ttymxc4` none. nlclient's command line: `/nestlabs/sbin/nlclient
-config /nestlabs/etc/client.config -config /nestlabs/etc/product.config`.
  - **The host's frames start with `d5 aa 96`** (one `d5`; the base's have
    two), then type, length and CRC as the base's. nlclient reads a byte
    at a time with `FIONREAD`. 204 frames, every CRC good.
  - **Ambient light is type `0x0a`, first u16 [verified]:** 0-2 in the
    dark, 0x36-0x38 (54-56) with the lamp on, following the lamp within
    ~3 s each way (`05`, `37` ... `32`, `0c`, `02`, `01`, `00`).
  - **`0x15` (6 x i16, as 3 pairs) wakes after a set-up burst:** all zero
    until nlclient sent, at one point (cause unknown, mid-trace): `0xc2`
    `00 00 00 80 00 80`, `0xb7` `64 00`, `0xb6` `64 00 64 00 d4 ff bb
ff`, `0xb3` `ff ff ff ff`, `0xb9` `00 00 ff ff`, `0xba` six zeros,
    `0xa4` `ef 0f`, `0xa1` `fe 0d`, then `tcdrain`. After it `0x15`
    swings, most around the lamp switching on and off: likely the PIR
    elements (a PIR also reacts to a sudden change of light). So the zeros
    without nlclient are sensors not set up, and this burst is the likely
    start-up to replay.
  - `0x16` (1 byte: `01 02 04 08 14 20`, bit flags?) comes in bursts with
    `0x15`'s swings: a presence event candidate. `0x05` (4 bytes) changes
    with them too.
  - Polls: host `0xa2` -> base `0x22`, `0xa3` -> `0x23`, then `0x24`,
    `0x2b`, `0x0c`, `0x38`, `0x2f` (status; reply type = request - 0x80
    where seen). Host `0x83` (no payload) every ~15-30 s; host `0xb1` (no
    payload) often, ~1 s apart at times. Meanings unknown.
  - Guesses, unverified: `0x02`/`0x22` `61 08 6e 01` = 21.45 C and 36.6%
    humidity (first capture `fa 07 70 01`: 20.42 C, 36.8%); `0x23` three
    more temperatures (24.62, 22.50, 22.66?).
- **Sleep while the surface runs:** nlclient's log (`/var/log/nlclient`)
  shows "client: AttemptToSleep denied - reason:
  mClientGlobals->IsUserInterfaceActive()". During the hand-over the
  keeper marks activity every 2 s, so the unit likely cannot sleep while
  the surface runs that way (fits it never sleeping in Erik's tests). The
  log has no sensor readings at its normal level. **With the display off
  (nobody in view) the unit suspends and SSH drops** ("client_loop: send
  disconnect: Connection reset"); stay in view or turn the ring while
  working. With `--exclusive` nothing holds it awake: the surface will
  likely need to, as nestlocal does (`crates/nestlocal/src/wake.rs`,
  RegisterEntity with nlsleepd and declining RequestSleep).
- **On USB power only, the display stayed dark (2026-11-16):** backlight 0,
  page 0 shown, nlclient and nestlocal running, no nest-surface left, and
  turning the ring did not light it. Likely nlclient's no-base state (it
  shows "reconnect to base", then perhaps turns the display off and no
  longer wakes for the ring); not confirmed. To tell: after a reboot, see
  whether the ring wakes it before any surface run, then after one.
- **This unit is Erik's house thermostat** (unfr0zen with Home Assistant).
  Keep surface runs on it short until it is known which way the launcher
  took the screen: with nlclient's hand-over the heating keeps running;
  without it nlclient is stopped. The launcher now says which. Sleep and
  USB-only power are to be tested on a second, sacrificial unit.
- **The sacrificial unit (since 2026-11-20):** gen 3, NAND backed up,
  patched with unfr0zen v0.5.1: USB console and Doom; no MQTT, Zigbee or
  backplate simulator. Nest firmware 6.3-5, as Erik's house unit. Erik's
  goal for it: run from USB alone, without a base or 24 V, in normal use. Not on a Nest account; Erik is putting it on his
  house base for a while to join it to Wi-Fi.
- **Phase 0 and the boot work** (2026-11-30 to 12-01) are in
  [HARDWARE.md](../../tools/launcher/HARDWARE.md), shared by every app. Of Q-SYS's own:
  - **The clock flashed up as the screen went off** (Erik, 2026-12-01; home
    and screen-off delays both 60 s): going off drew the home screen, and
    the backlight takes 2 s to fade. Now what was shown stays (App::dark).
    Fixed; Erik confirmed it on the unit.
  - **Q-SYS discovery reaches the unit [verified, 2026-12-01, Designer 10.4
    emulating; no real Core tried]:** an XML datagram (`<QDP>`) every 2 s to
    224.0.23.175 port 2467, with the device's name and addresses, the design's
    name and code, `type` (`emulator` seen) and `primary`. The unit's kernel
    has no `CONFIG_IP_MULTICAST`: a join sets the Wi-Fi filter but sends no
    IGMP report, and the access point then forwards nothing (0 heard, allmulti
    no help; mDNS is heard, as link-local groups are flooded). Sending the
    reports from a raw socket (IGMPv3 to 224.0.0.22 and v2 to the group,
    router alert, TTL 1, every 5 s; which of the two matters is not known)
    it heard 13 in 25 s, the first at once. QRC sends EngineStatus (design
    name, platform, emulator or not) unasked on connecting, before any login.
  - **Core discovery on the spare (2026-12-01)**, `DISCOVERY.md`: 160 tests
    pass on the PC and the unit. With no `core` in config.json it found
    Designer's emulation and connected (Erik; log). On the unit:
    `config.json.before-discovery` and `nest-surface.before-discovery` are
    the originals. Not tried: a real Core, any login on hardware, a second
    Core, a network without a gateway.
- Frame times on the unit: drawing the pattern ~12 ms, laying out for the
  turned panel and showing ~19 ms (the desktop: ~1 ms), so about 30 frames
  a second; the layout is worth speeding up.
- The ring reports in irregular chunks (about every 30 ms, 5 to 250
  counts), and a press or touch adds a few counts (±5 to ±12) of jitter.
  **Erik checked: the pattern was right (upright, not mirrored, colours in
  order, round), and clockwise counts up, anticlockwise down.** **One full turn
  of the ring is 60 detents of 120 counts (7200 counts), 6 degrees a
  detent** (Erik, `--diag`): `COUNTS_PER_DETENT` = 120 holds, and the
  diagnostics' marker (6 degrees a detent) follows the ring one to one.
- **SSH with "password login off" never starts on the gen 3 [verified]**:
  unfr0zen writes `PermitRootLogin prohibit-password`
  (`crates/unfr0zen-core/src/diamond3/rootfs.rs`, `KEY_ONLY_LOGIN`), which
  the gen 3's OpenSSH 6.0 rejects (`sshd -t`: "unsupported option
  \"prohibit-password\"", exit 255), so sshd exits at once and port 22
  refuses. Fixed by hand on the unit with OpenSSH 6.0's name for the same
  setting, `PermitRootLogin without-password`; patching again with password
  login off brings the bug back. An upstream bug, new in upstream #54
  (2026-11-12), where password login off became the app's default. Fixed
  in this fork (writes `without-password`, repairs the old line on a
  re-patch); Erik is reporting it upstream as an issue.

### Before it arrives (Windows PC)

- [ ] The unfr0zen app: the latest **upstream release** for Windows
      (`unfr0zen.exe`, github.com/unfr0zen/unfr0zen/releases). It carries the
      recovery firmware; building it here would need a firmware build, which
      Windows cannot do. Its rooting code is the same as this fork's. Its CLI is
      not on Windows: the window does everything needed.
- [ ] WSL2 with Ubuntu, for building and copying `nest-surface`: Rust
      (rustup), then zig 0.16.0 and cargo-zigbuild 0.23.4 as `BUILDING.md` and
      NEXT_SESSION.md "Tooling notes" say (zig through `pip install
ziglang==0.16.0` in a venv works). Check with
      `sh apps/qsys/surface/build-unit.sh` -> `build/nest-surface-armv7`. No
      Docker needed: that is for the firmware build only.
- [ ] A micro-USB cable that carries data (charge-only cables are the usual
      failure). **[unknown]** how to power it on the bench for long runs
      (Open questions, below).
- [ ] An SSH key: the app's **Create a key for me** makes an ECDSA P-256
      key in `~/.ssh/unfr0zen` (Windows side), the type the gen 3's stock
      OpenSSH 6.0 takes (Ed25519 is not). Copy it into WSL (`~/.ssh`, mode 600)
      for `install-unit.sh`.

### With the unit (in this order)

1. [ ] Note the firmware version (in its Settings menu; the exact page
       **[from memory]**: Technical info) and the serial; tested versions: 5.9.4-5, 6.3-5, 6.4-8, 6.5-14. Ideally
       keep it off Erik's Nest account.
2. [ ] Take the display off its base, plug it in, **back up the NAND**
       (app: Backups -> Back up unit; or the backup offered on the Patch page's
       Review, which uses one recovery trip for both). 512 MiB with a `.sha256`.
       Keep it outside the repository; copy it to a second place.
3. [ ] Patch with the app: on Features, **SSH** with the key (password
       login off); on Review, under Developer options, **Backplate simulator**
       for the bench (1H1C with simulated temperatures, so it does not complain off
       the wall). Nothing else is needed: no MQTT, Matter, Zigbee, Doom.
       Windows only, if it stops with `ACM interface for 18d1:4ee0 did not
appear`: README.md "When something is wrong" has the Device Manager fix.
4. [ ] Back on its base or bench power, join Wi-Fi from its own menu
       (Settings -> Network), note its IP, then from WSL:
       `ssh -i ~/.ssh/unfr0zen root@UNIT`. **[unknown]** whether a current
       OpenSSH client needs legacy options for OpenSSH 6.0; if it refuses, the
       error names the algorithm to add (`-o KexAlgorithms=+...` or
       `-o HostKeyAlgorithms=+...`), and `SSH_OPTS` passes it to
       `install-unit.sh`.
5. [ ] Look around before changing anything: `uname -a`, `ps`,
       `ls /etc/init.d /etc/monit*`, `cat /proc/fb`, `ls -l /dev/fb* /dev/input`,
       `ls /sys/class/backlight`, `df -h /media/data`, `free`. Save the output
       for HANDOFF.md, in our own words.
6. [ ] Copy and run the diagnostics:
       `SSH_OPTS="-i ~/.ssh/unfr0zen" sh apps/qsys/surface/install-unit.sh UNIT CORE`,
       then on the unit `sh /media/data/nest-surface/nest-surface.sh --diag`.
       Check the pattern as README.md "On the unit" says (up, L/R, round, colours,
       ring direction); paste the printed report back into the session.
7. [ ] The real thing: `sh /media/data/nest-surface/nest-surface.sh` with
       Designer emulating on the PC (the unit must reach the PC's port 1710:
       allow it through the Windows firewall). Watch the frame rate, the
       hand-over (whether nlclient stays dark), and whether the unit suspends
       after a minute or two untouched **[unknown]**.
8. [ ] Recovery: confirm that **Restore to unit** with the backup would work
       (the app verifies the image first), without needing it yet.

A session on Erik's PC (Claude Code there, or `claude remote-control`) can
run steps 4 to 7 itself; a cloud session can only read pasted output.

Written 2026-11-12. Context for Claude Code working in the repo. Items are marked **[verified]** (read in docs/repos this session), **[from memory]** (recalled, not checked), or **[unknown]** (must be found out on hardware).

## Goal

Use a used Nest Learning Thermostat **Gen 3** (`diamond3`) purely as hardware: its **round display + rotary ring/click**. The end product is **not a thermostat**. The unit should **boot straight into a Q-SYS control surface** that talks **directly to a Q-SYS Core over QRC**. **No control names are hard-coded on the Nest**: it discovers controls from the running design.

No hardware yet; shopping for cheap used Gen 3 units on eBay.

## Decisions made

1. **Fork `unfr0zen/unfr0zen`** (not Fledge). Reason: the end product should boot straight into the app with the stock thermostat software removed. Fledge adds Home Assistant cards that would just be deleted. Fledge stays a _reference_ for how a custom app takes over the display/ring.
2. **Direct QRC** to the Core (not a Q-SYS plugin, not via Home Assistant). Keep the Q-SYS transport behind a small interface (`get`, `set`, `subscribe`, `list`) so a plugin transport could be swapped in later.
3. **Discovery by Code Name prefix `NEST_`.** Only components whose Code Name starts with `NEST_` (and have Script Access = External or All) are shown. UI widgets are chosen from each control's type/range/direction.

## Facts

### unfr0zen — <https://github.com/unfr0zen/unfr0zen> [verified]

- Roots/frees Nest Learning Thermostat gen 1/2/3 over USB; local control via MQTT, Matter (Wi-Fi/Thread), Zigbee. Desktop app + CLI.
- **GPL-3.0.** Bundled parts (U-Boot, BusyBox, doomgeneric, `zbwake` kernel module) keep their own licenses. Fork must stay GPL-3.0 if distributed.
- Repo layout: `crates/`, `platform/`, `integrations/`, `utils/` (build scripts), `assets/`, `.circleci/` (CI), `Cargo.toml`, `Dockerfile`, `.gitmodules`, `BUILDING.md`, `AGENTS.md`, `CLAUDE.md`. Read `AGENTS.md`/`CLAUDE.md` first.
- Gen 3 tested firmware: 5.9.4-5, 6.3-5, 6.4-8, 6.5-14 (others not blocked).
- Mechanism: installs a `nestlocal` service that stands in for Google's cloud; stock `nlclient` is kept with an **undo journal** so the patch can be reverted. App can **back up/restore the full NAND image** and includes recovery firmware.
- CLI has an `nlclient` command (patch stock nlclient / restore from undo journal), `--ssh` (run an SSH server on the unit), `--block-cloud`, `--doom` (optional Doom port based on doomgeneric).
- **Doom "takes over the UI"; while it runs the thermostat does not control heating/cooling.** This is the existing proof that a custom app can drive the display + ring. How it does so has **not been read** [unknown].
- USB shell/initramfs shell exists on gen 2/3 (not gen 1). Device connects to the host via the micro-USB port on the back (data cable required).
- Gen 3 flow (BUILDING.md): loads a recovery U-Boot over the ROM serial download, then boots the slot's kernel with an initramfs to patch the UBIFS root.
- Build (BUILDING.md): init submodules → `utils/build-firmware.sh` (builds firmware, nestlocal, Doom into `build/`) → `cargo build --release -p unfr0zen-gui`. First firmware build needs internet (busybox, Nest kernel/x-loader, Silicon Labs SDK, OpenThread). macOS/Linux only for firmware; Windows cannot build firmware. Linux needs `arm-none-eabi`, CMake, Ninja, clang, Rust, zig 0.16.0, cargo-zigbuild 0.23.4, Docker. macOS Docker VM needs ≥ 8 GiB RAM.

### Fledge — <https://github.com/sysmoon14/fledge> [verified]

- Fork of unfr0zen adding Home Assistant screen cards, a thermostat card, own releases; GPL-3.0. Tested only on one Gen 3 (fw 6.4-8, European, Heat Link, MQTT).
- Keeps stock nlclient; **while Fledge cards are shown, nlclient hands the display and ring to nestlocal.** Useful reference for the handoff mechanism and ring handling. Docs describe no app SDK.

### Q-SYS QRC — <https://help.qsys.com/Content/External_Control_APIs/QRC/QRC_Commands.htm> [verified unless noted]

- TCP **port 1710**, JSON-RPC 2.0, **every message NUL-terminated**. Works against a Core or Designer emulation.
- `Logon {User, Password}` only needed if the Core has users configured.
- `Component.GetComponents` → all **Named Components** (the docs example passes a dummy `"params":"test"`). `Component.GetControls {Name}` → controls of one component; fields seen in docs: `Name`, `Value`, `String`, `Position`, `Direction` (e.g. "Read/Write"). **[verified against Designer emulation, 2026-11-13]** every control has `Type` (seen: Boolean, Float, Integer, Text, Trigger, Status), `Direction` and `String`; Float/Integer add `ValueMin`/`ValueMax` and `StringMin`/`StringMax`; Booleans are JSON `true`/`false`; **Text has no `Value`, only `String`**; Trigger's `Value` is `0.0`. Script components have some controls with no `Type`. Raw responses: `apps/qsys/qsys/tests/data/designer/`.
- **Custom Controls' indicators (LED, meter, display text) report `Read/Write`**, and Toggle and Momentary buttons are both `Boolean`. Direction and Type alone cannot tell an indicator from an input, or a momentary from a toggle. **Decided:** in `custom_controls` components the names Q-SYS gives decide (`led.N` indicator, `meter.N` meter, `text.display.N` label, `momentary.N` momentary button); a script component's own controls (`code`, `reload`, `log.*`, `script.*`, ...) are hidden.
- Custom Controls' control names contain dots (`text.1`, `text.display.1`). The `NEST_` prefix is matched **in any case** (`Nest_Combo` counts).
- A component with Script Access None is not listed by `GetComponents` at all (`Nest_hidden` was in the design and absent).
- Custom Controls has no combo box; use a Text Controller (`apps/qsys/tools/combo_box.lua`). Knobs are Gain components set to knob style.
- **A combo box's choices are not in `GetControls`, but `Component.Get` and every `ChangeGroup.Poll` change carry `Choices`** (a Text Controller combo, `combo_box.lua`). Discovery fetches them with one `Component.Get` per component for its Text controls; a Text control with choices becomes a picker.
- `Component.Get` and polls report **no `Type`**, **Booleans as `0.0`/`1.0`** (not `true`/`false` as in `GetControls`) and a Text control's `Value` as a meaningless `0.0` (its text is `String`). Polls also carry `Legend` (**verified 2026-11-13: a Text Controller's `Legend` set from its script reaches the Nest as the control's label**), `Disabled`, `Invisible`, `Color`, `CssClass`, `Indeterminate`; `Choices` is `[]` on Custom Controls and absent on gain controls.
- A Text Controller's single control is named `Control` (no index). Its script's own controls (`code`, `log.*`, `script.*`, ...) change often (log, memory), so they are left out of change groups.
- Momentary buttons report inconsistent edges over polling and are rarely used in designs: supported simply (true on press, false on release), not worth more time.
- Change groups: the first `Poll` reports every subscribed control; changes include `Component`. `Component.Set` works for Float and Boolean.
- `Control.Get/Set` operate on loose **Named Controls by known name**; **no method to enumerate them was found** (docs seen only as excerpts). Hence discovery via Named Components + Code Names.
- Component Code Name and **Script Access** (All / External / None / Script) are set in the component's properties. Use `NEST_` Code Names with Script Access External/All.
- `ChangeGroup.AddComponentControl` + `ChangeGroup.Poll` for change notification (max 4 change groups). Keepalive: a `NoOp` method exists to keep the socket open.
- A manifest alternative (a Lua script in the design publishing a JSON description into one string control) was discussed as a later enhancement for labels/ordering/ranges; not chosen for v1.

## Widget mapping (v1)

| Control                       | Widget                                          |
| ----------------------------- | ----------------------------------------------- |
| Boolean, writable             | toggle (click flips)                            |
| Trigger                       | button (click fires)                            |
| Number with min/max, writable | dial (ring adjusts, click confirms/next)        |
| Number, no range              | number entry (ring steps value)                 |
| Text, writable                | picker/preset list (ring text entry is awkward) |
| Any read-only                 | label / indicator / meter                       |

Reference implementation of this mapping: `pick_widget()` in `qrc_discover.py`.

## Test script (works now, no Nest hardware needed)

- Both live in `apps/qsys/`; `apps/qsys/README.md` has the Designer test procedure.
- `qrc_discover.py CORE_IP [--prefix NEST_] [--user U --password P] [--raw] [--watch SEC] [--all] [--set COMP.CTRL=VALUE]` — connects, logs on if asked, lists `NEST_*` components, prints each control with the widget it would get, optionally follows changes via a change group.
- `mock_qrc_server.py [port]` — fake Core for offline testing. **Its response shapes are assumptions** (Type/ValueMin/ValueMax included), so a passing mock test proves script logic only.
- Tested 2026-11-12 against the mock: discovery, prefix filtering, widget mapping, watch mode all worked.
- **First real task for Erik:** run `qrc_discover.py <core-or-emulator> --raw` against a Designer file with a few `NEST_` components (gain, mute, source select, trigger, read-only text) and confirm which fields the Core really returns. Fix `pick_widget()` / the mock to match.

## Found in this repository (2026-11-13)

This repository (`ecarlson88/Nest-Sys`) already is the unfr0zen fork; it has
only `origin` as a remote so far. Read in the code, **not yet seen on
hardware**:

- **Display:** `/dev/fb0`, 480x300 on the gen 3; Doom draws to it directly
  and pans/unblanks it (`platform/common/doom/doomgeneric_nest.c`).
- **Ring and click:** evdev devices under `/dev/input/`: the ring is
  `EV_REL`/`REL_DIAL`, the click `EV_KEY`; Doom takes them with `EVIOCGRAB`
  so nlclient sees nothing. A piezo takes `EV_SND` tones (click feedback).
- **Screen hand-over:** a patched nlclient shows nothing while the pid in
  `/var/run/unfr0zen/screen.owner` is alive, but keeps running
  (`platform/common/nlclient/README.md`, "Screen hand-over"). Otherwise the
  launcher stops nlclient through monit and restarts it after
  (`crates/nestlocal/rootfs/doom.sh`). nestlocal launches Doom when the
  UNFR0ZEN screen leaves a request file (`crates/nestlocal/src/doom.rs`).
  A Q-SYS app can start the same way.
- **New risk: suspend.** The unit suspends whenever nothing holds it awake
  (`nlsleepd`), and asleep wakes only for registered Wi-Fi packet patterns
  (`crates/nestlocal/src/wake.rs`). A control surface must hold the unit
  awake and keep its Core connection; this probably needs steady power.
  Replacing nlclient also means finding out what it does for Wi-Fi and sleep.
- **Toolchain:** device code is Rust for `armv7-unknown-linux-musleabihf`,
  built with cargo-zigbuild (`utils/build-firmware.sh`).

## QRC client crate: `apps/qsys/qsys`

The device-side QRC client, std + serde_json, blocking:

- `Client`: framing, `Logon`, `Component.GetComponents/GetControls/Get/Set`,
  `ChangeGroup.AddComponentControl/Poll`, `NoOp`; unsolicited messages kept.
- `Transport` trait (`list`/`get`/`set`/`subscribe`/`poll`) with a QRC
  implementation, so another transport can stand in later.
- `widget::pick`: the v1 widget mapping, same as `pick_widget()`.
- Tests against an in-process fake Core (`apps/qsys/qsys/tests/`); the example
  `cargo run -p qsys --example discover -- HOST` runs against Designer.

## The screen: `apps/qsys/surface`

One screen per component (decided 2026-11-13). A Gain component is a volume knob
(ring = level, click = mute, bypass and invert hidden). Invisible or
Disabled controls and bypassed components are not shown (decided
2026-11-13). `app` is the state machine
(ring, click, hold; edit mode; component list), `render` draws the 480x480
round face, `canvas::to_panel` lays it out turned and packed for the gen 3's
480x640 panel, and `input` turns `REL_DIAL` counts (120 a detent, negative
clockwise) and `KEY_ENTER` into turns, clicks and holds. The `sim` binary
runs it against a Core in a browser (`apps/qsys/README.md`). The simulator
reconnects when the Core goes away and rediscovers the design. Still to do
for the unit: a framebuffer and evdev backend in place of the browser.
Text is Inter (`crates/nest-ui/fonts`, OFL) drawn with fontdue; shapes are
anti-aliased.

Settings (the Controls list's last entry): helper text on/off and a
Network page; to add on hardware: screen timeout, brightness, and Wi-Fi
details (SSID, signal) on the Network page.

Home screen: the time and date after the idle delay (Settings); on the
unit, dim the backlight there too. The Controls list and combo box choices roll
as a drum (render::Renderer keeps the drum's place between frames); on the
unit, check the frame rate the CPU manages for full-face redraws.

## How nlclient works (from this repository; not yet seen on hardware)

nlclient (`/nestlabs/sbin/nlclient`) is Nest's own program on the unit: the
thermostat UI, the regulation of the heating through the backplate, the
client of Nest's cloud and the owner of much of the unit's housekeeping.
What the code and docs here say about it:

- **Cloud client.** It talks to Nest's service for everything, keeping its
  state in the cloud's "buckets" (device, shared, structure, schedule...). It
  holds a long-poll subscribe open almost all the time (`hold`, 290 s).
  unfr0zen points its `cloudregisterurl` at nestlocal, which serves those
  endpoints on the unit itself (`crates/nestlocal/src/cloud.rs`,
  `liveness.rs`). "nlclient keeps the truth; the server keeps a copy."
- **Clock.** It sets the unit's clock from the cloud's
  `X-nl-service-timestamp`. A unit with no ntpd boots in 2000 and nothing else
  sets it, so nestlocal sets it by NTP or from Home Assistant
  (`crates/nestlocal/src/clock.rs`). **For us:** without nestlocal or the
  cloud, the home screen's time would be wrong unless the surface (or the
  system) sets the clock by NTP.
- **Sleep.** The unit suspends whenever nothing holds it awake: `nlsleepd`
  ("nlscpm" on D-Bus, `com.nestlabs.scpm.sleepd`). Asleep, it wakes only for
  packets the Wi-Fi chip was told to watch, which nlclient's own "sniffer"
  programs for its cloud connection. A program can be a sleep entity
  (`RegisterEntity`; nlsleepd calls `RequestSleep` before each sleep and
  `WakeUp` after) and decline sleep, as nestlocal does while it needs to
  (`crates/nestlocal/src/wake.rs`). **For us:** the surface's QRC connection
  will not wake a sleeping unit; it likely has to be a sleep entity that
  declines sleep while the screen is on (or keep the unit awake for good on
  mains power).
- **Display and activity.** nlclient lights and dims the display by user
  activity; "stock user-activity notifications keep the display and device
  awake" (`platform/common/nlclient/README.md`).
- **Screen hand-over** (patched nlclient only, same README): while the pid in
  `/var/run/unfr0zen/screen.owner` is alive, nlclient keeps running (and
  regulating) but shows nothing. Gen 3 from 6.x draws with **EGL** (kind 1:
  its `eglSwapBuffers` is skipped); the 2019 gen 3 and the gen 2 draw
  straight into fb0 (kind 2: its mapping is swapped for private memory).
  Meanwhile a thread in nlclient "lights the display every 2 s", since the
  owner grabs the ring and button and nlclient would otherwise see no
  activity. **nlclient writes `keeper.pid` only at its first bucket commit
  or a click on the UNFR0ZEN screen**; until then a launcher stops nlclient
  instead of handing over. **For us:** at boot, the launcher may find no
  `keeper.pid` yet and fall back to stopping nlclient.
- **Starting programs.** nlclient cannot start a program; the UNFR0ZEN
  screen (code injected into nlclient, `platform/common/nlclient/src`)
  writes a request file in `/var/run/unfr0zen` (`doom.request`) and
  nestlocal launches it (`crates/nestlocal/src/doom.rs`). A "Q-SYS" entry
  there could start the surface the same way.
- **Startup order.** nestlocal starts before nlclient: nlclient opens the BLE
  chip's UART and reads its settings file as it starts, and nestlocal must
  have its stand-ins in place first (`crates/nestlocal/rootfs/nestlocal.init`,
  `sensor/port.rs`, `structure.rs`).
- **Patching is reversible.** The patched nlclient keeps the original at
  `/etc/unfr0zen/nlclient.original` and an undo journal
  (`/etc/unfr0zen/nlclient.undo.gz`).
- **Bench use.** unfr0zen's `--backplate-sim` gives a "1H1C with a simulated
  temperature, for testing off the wall" (`docs/integrations/index.html`):
  probably what a unit on the bench, without heating wiring, needs.
- **Not covered here:** how Wi-Fi is configured and kept up (nlclient's
  setup screens, presumably), and whether anything watchdogs nlclient or
  the unit. Find out on hardware (`ps`, `/etc/init.d`, `/etc/monit*`).

## Gen 3 hardware (a published teardown, 2026-11-15)

From frdmtoplay.com's "Nest Thermostat V3 teardown", checked against the
unit where we can:

- SoC: Freescale MCIMX6X3, an i.MX6 SoloX (**matches** the unfr0zen log:
  "i.MX6SoloX rev 1.3"). **[from memory]** One Cortex-A9 application core
  plus a Cortex-M4; so extra threads do not speed up drawing, drawing less
  does (dirty regions, a cheaper turned layout).
- RAM: Elpida, 4 Gbit = 512 MB (**matches** `free`: 500 MB). NAND: Micron
  MT29F4G08, 4 Gbit = 512 MiB (**matches** the backup).
- Radios: Silicon Labs EM3581 (802.15.4, Zigbee/Thread; **matches**
  unfr0zen) with a Skyworks SKY66109 front end; a Murata Wi-Fi/Bluetooth
  module, "potentially" a Cypress CYW4339; a Dialog DA14580 (Bluetooth LE).
- An STM32L151 the teardown guesses is the LCD driver; on the unit the
  i.MX's own `mxs-lcdif` drives the panel, so its role is unknown.
- Four test points that may be a UART, and unpopulated 10- and 14-pin
  headers: a possible serial console for the sacrificial unit.
- Not covered: the sensors, the ring's encoder, power and battery.

## Hardware decision: keep the stock stack, or go "nuclear"

Once the surface runs on a unit, judge the stock route (unfr0zen + the OEM
nlclient + our app beside it) by these:

**Signs the stock stack is fine** (then: an upstream PR to unfr0zen for a
generic "run this app instead of the thermostat UI" option, and a repo of
our own holding only the Q-SYS Rust app):

- the hand-over is clean: no flicker, nlclient never takes the screen back;
- the unit stays awake and on Wi-Fi while the surface runs, without fights;
- it comes back by itself after a reboot or a Wi-Fi drop;
- frames draw comfortably fast with nlclient running behind.

**Signs to go nuclear:**

- fighting `nlsleepd` to stay awake;
- display glitches, or nlclient grabbing the screen back;
- nlclient's CPU or memory use making the animation stutter;
- a slow or fragile start that waits on the stock software.

**Nuclear** means replacing the stock userland with a minimal system: our app
plus only what brings up Wi-Fi, keeps the time, and drives the display and
ring, perhaps with our own kernel and root file system. unfr0zen's recovery
and flashing still matter (that part is worth tracking upstream); less of
what it installs does. More work (Wi-Fi, power, any watchdog become ours),
but a lean, fast-booting device that is wholly ours.

Either way the Q-SYS app changes little: its front end (`device.rs`) is
separate from everything else (`runner.rs`), which is why it should end up
in a repository of its own whichever route wins. Repository options talked
through (2026-11-13), none acted on: keep this whole fork; a fork with the
unwanted parts deleted (constant conflicts; avoid); or two repositories, an
almost-stock unfr0zen fork plus a separate Q-SYS app repository (preferred,
after hardware).

## Suggested milestones

1. Real-Core run of `qrc_discover.py --raw`; settle the field names and widget rules.
2. Fork unfr0zen; build unmodified; confirm output matches the upstream release.
3. Get a used Gen 3. **Take a NAND backup before anything else**, then root with the stock tooling; confirm recovery works.
4. SSH in (`--ssh`). Identify display (framebuffer?) and ring/click (input event devices?) nodes. Read the doomgeneric port source and the `nlclient`/`nestlocal` handoff (see Fledge) to learn how apps take over the screen/ring.
5. "Hello world" app that takes the screen through the hand-over (as Doom
   does), with nlclient still running; boot-in-place-of comes in step 7.
6. Put `apps/qsys/qsys` on the device behind a framebuffer UI (Rust, built like
   nestlocal).
7. Boot-to-app image: remove/disable stock thermostat software cleanly; keep the recovery path intact.

## Open questions / risks

- **[unknown]** Does the stock software feed a watchdog or talk to the heating hardware, such that stopping it reboots the unit? Check in milestone 4.
- **[unknown]** Bench power: how to power a unit without furnace wiring (USB alone may not suffice). Check the unfr0zen Discord/issues before assuming.
- **[unknown]** Display/ring interfaces and whether sockets/libraries are available in the on-device userland.
- Keep upstream as a git remote; keep Q-SYS code in its own module/crate to ease rebasing. Don't modify the flashing/recovery code unless necessary — recovery is what prevents bricks.
- Gen 3 only; Thermostat E and Gen 4 are not listed as supported. Ask sellers for the firmware version and photos of the unit/backplate.
- Rooting is "as is" with no warranty and voids the Nest warranty. Use a spare unit, not the one heating the house.
- Fork must remain GPL-3.0 if distributed.

## Sources

- unfr0zen: <https://unfr0zen.com/> · <https://github.com/unfr0zen/unfr0zen> · BUILDING.md in that repo
- Fledge: <https://github.com/sysmoon14/fledge>
- QRC: <https://help.qsys.com/Content/External_Control_APIs/QRC/QRC_Commands.htm>
- Q-SYS Lua Component API: <https://help.qsys.com/q-sys_9.5/Content/Control_Scripting/Using_Lua_in_Q-Sys/Component.htm>

# What was found on the hardware

Facts about the gen 3 that any app or the launcher rests on, as found on the
spare unit, on USB power (a PC's port, not a wall charger), 2026-11-30 to
2026-12-01: firmware 6.3-5, unfr0zen's v0.6 scratch layout. [verified] was
seen; the rest says what it is. Older findings (the display and ring as
first measured, the sensors' serial line, nlclient's hand-over) are in
`tools/qsys/HANDOFF.md` on `feature/app-qsys`.

**State of the spare (2026-12-01):** boots into the launcher
([BOOT.md](BOOT.md)); rcS, rcH and monitrc are stock with unfr0zen's edits;
nestlocal runs, nlclient does not. Originals of what was edited are in
`/etc/nest-apps` and `/media/data/apps/.boot`.

- SSH works with the ECDSA key; the USB console is a root shell, opened
  by only one program at a time.
- **Without nlclient (killed, unmonitored): 62 minutes, no suspend, no
  reboot, no failed ping, no USB drop [verified].** nlsleepd and
  nestlocal were running. Syslog has "shutdown-manager: USB is present.
  Skipping EvaluateNeedForShutdown" every 15 s; whether USB also prevents
  suspend is not proven. Both runs ping the gateway every
  10 s and wrote to flash each time.
- **Booted without nlclient, then nestlocal stopped too: 3714 s (368
  samples), no suspend, reboot, failed ping, USB drop or address change
  [verified].** nlsleepd was running. So neither nlclient nor nestlocal
  is what holds this unit awake here, and nlsleepd did not need
  stopping. Not known: why it stays awake (the
  logger's own pings and flash writes every 10 s are not ruled out), and whether a USB wall charger
  (power without a data host) behaves the same. To test before relying
  on it.
- Built with plain `cargo build` on Windows, rust-lld as the linker (no
  zig): `CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld` and
  `..._RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"`.
  `nest-surface` starts from `/media/scratch/.nest-apps` and ran
  `--diag` there without nlclient or nestlocal: exit 0, same framebuffer,
  inputs and backlight as the first unit; drawing 10.3 ms, layout and
  show 24.0 ms on average; 61 detents clockwise and 2 anticlockwise, 1
  click, 1 hold counted. Backlight 150, 0 and 2000 written while it ran
  read back the same. Erik confirmed by eye that the picture was right and
  that the screen went dim, off, then bright. Whether the ring was also
  turned back during the run is not known.
- **First launcher run on a unit (2026-11-30):** `nest-launcher` from
  `/media/scratch/.nest-apps`, nothing at boot, nlclient and nestlocal
  stopped. It took fb0, the ring and the click, set the backlight to 1433
  (70%), and later read 0 (screen off). Erik: it works. SIGTERM stopped
  it and restored 1842. It loads the app list only as it starts. No
  state.json was written in the first run (saved only on a change; not
  known whether a setting was changed). The Q-SYS app was added in
  `/media/data/apps/qsys` with `exec` pointing at
  `/media/scratch/.nest-apps/nest-surface` (the repo's app.json says
  `/nestlabs/sbin`). Started from the list once [launcher log]; Erik: it
  works. The surface had not reached a Core: its log says "cannot reach
  CORE:1710: connection timed out", and nothing on the PC was
  listening on 1710. state.json was written (screen_off "never", 70%).
  Later, with Designer emulating: the surface connected (log: "connected
  ... 1 screens") and a long hold quit to the launcher; Erik confirmed
  both. A press injected into event3 for 4 s showed that the long hold
  also left "Connecting…", but nothing on screen said so: the surface now
  draws "Hold to exit" and the exit arc there, and the launcher's icons
  are larger and drawn from an app's `icon.png` (host tests and, run on
  the unit, the ARM ones pass, but for the one that reads a source file;
  three catalog tests fail on a Windows host, where `/bin/sh` is not an
  absolute path). Q-SYS's logo, from Designer's `qsys_logo.svg`, is only on
  the unit (QSC's trademark: not in the repository). Uptime at that point
  13826 s, suspend count 0, with the launcher and surface running and
  no logger (the surface retried the Core every 2 s).
- **Boot without nlclient [verified, one reboot]:** with
  `nestlabs start` commented out in `/etc/init.d/rcS` and the
  `nlclient.monitrc` include in `/etc/monitrc`, the unit booted and SSH
  and Wi-Fi (saved network) were up within about 22 s. Originals are in
  `/media/data/p0/*.orig`. Two edits because monit's control of nlclient
  is in both; with only the
  monit include removed, `nestlabs start` would presumably stall boot the
  same way (not tried). Not yet a permanent way.
- That reboot's shutdown took about 6.5 minutes, caused by the test edit:
  `/etc/init.d/rcH` runs `nestlabs stop`, whose `monit_service_action`
  retries after 1, 3, 9, 27, ... s when monit has no nlclient service
  (syslog: "service 'nlclient' -- doesn't exist"). A permanent way of
  keeping nlclient off must also take care of `nestlabs stop` in rcH.
- Nothing rebooted the unit for lack of nlclient: watchdogd and
  nlheartbeatd kept running (about an hour; not tested longer).
- Backlight without nlclient: values written to
  `/sys/class/backlight/*/brightness` (400, 0, 1200) read back the same;
  a value left alone for 4 s was not rewritten.
- `/media/scratch` is **exec** (a script ran from
  `/media/scratch/.nest-apps`), 153 MB free; `/` 30 MB; `/media/data`
  20 MB and noexec. `cleanup_scratch` in `/etc/init.d/nestlabs` skips
  dot-names.
- Wi-Fi: connman reads `/var/lib/connman/nest.config` (service sections
  with `Type`, `Security`, hex `SSID`, `Passphrase`). Joining a network
  from such a file is untried.
- Doom's files and `wpantund` are present; Doom is not in unfr0zen's
  manifest.
- **A night untouched (2026-12-01) [verified]:** uptime 67822 s, suspend
  count 0, no logger and no pings, nlclient and nestlocal stopped,
  launcher running, Erik's PC asleep for hours. The "USB is present" line
  never paused more than 20 s in 16.5 h of syslog. So the logger was not
  what kept it awake, and a USB host that is awake is not needed. Wi-Fi
  dropped once (03:16 UTC) and came back by itself. nlsleepd logged
  "Delaying sleep due to WiFi state" 7 times, so it may still mean to
  sleep. One SSH connection from the PC timed out just after it woke; no
  cause found, and the next ones worked. A wall charger (no host at all)
  is still untested.
- **Two hazards for keeping nlclient off (read in the scripts and code,
  not tried):** (1) monit's nlclient rule runs `client_recovery` after 5
  restarts within 100 cycles: the first time it reboots, a second within
  an hour it can factory reset (erases `/media/data` and
  `/media/user-config`, saved Wi-Fi with it). Never leave that rule
  active with nlclient gone. (2) unfr0zen's setup refuses an rcS where
  `nestlocal start` is not followed directly by `nestlabs start`
  (`nestlocal.rs`, `edit_rcs`): the spare's test edit would make a
  re-setup or update fail until rcS is restored.
- **Boot into the launcher, installed on the spare (2026-12-01)
  [verified]:** `install-unit.sh`, reboot: the launcher and the last app
  (Q-SYS) came up, nlclient absent, Wi-Fi up. Launcher killed with Q-SYS
  open: back in 4 s, one app. Killed each time it came back: monit let go
  after 5 restarts, no reboot, no `tier_recovery_state`. Program missing:
  booted, reachable, no loop. Uninstall: `nestlabs` and the rule byte for
  byte as before, nlclient ran after a reboot. Installed over a running
  nlclient: monit held both its rules as "Not monitored"; nlclient then
  killed on purpose: nothing reacted in 45 s. Shutdown to kernel start
  17-18 s (it was 6.5 minutes). unfr0zen's `set_up_local_cloud` and
  `set_up_nlclient_memory` accept the edited files, and its `edit_rcs`
  refuses the old `#p0` one (temporary tests, removed). Not done: a real
  unfr0zen re-setup; a power cut; a run on a wall charger.
- sshd looks up the PC's name on each login, which can take about 10 s
  (a 9 s timeout on ssh made the unit look down).
- **Still open:** an hour on a wall charger (log without pings), joining Wi-Fi
  from a file, and a real unfr0zen re-setup.

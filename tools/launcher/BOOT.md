# Starting the launcher at boot

Status: approved by Erik (2026-12-01). Phase 4 of `PLAN.md`, the
boot part. Approach A was picked by Erik; what is marked _call_ was
Claude's proposal. Built and tried on the
spare 2026-12-01 ([HARDWARE.md](HARDWARE.md)); changed where a fresh review or
the unit showed it had to be, as "As built" says.

## Intent

The unit powers up into the launcher and the app last used, with nlclient
installed but never running; it shuts down normally; and it can be put back,
and set up again by unfr0zen, without surprises.

**Not goals:** keeping the unit awake (waits for the hour on a wall
charger), an on-screen Wi-Fi page, falling back to the thermostat by itself.

**Would make it a failure:** a crashing launcher leading to Nest's factory
reset; a unit unfr0zen's setup refuses; a unit that cannot be reached.

## Constraints found

- monit's stock nlclient rule runs `client_recovery` after 5 restarts in 100
  cycles (5 s each): a reboot, then within an hour possibly a factory reset.
- rcH runs `nestlabs stop`, which through monit retries for about 6 minutes
  when monit has no service named nlclient.
- unfr0zen's setup needs `nestlocal start` directly followed by
  `nestlabs start` in rcS, one line starting nlclient in
  `/etc/init.d/nestlabs`, and `nlclient.monitrc` present (read in the code).
- `/media/data` is noexec; `/media/scratch` is not, and dot-names there are
  left alone.
- rcS starts `nestlabs` before monit.

## Approaches

- **A (picked): take over `/etc/init.d/nestlabs`.** Clean boot and shutdown,
  stock rcS, rcH and monitrc. Edits two files; a firmware update undoes it.
- B: comment lines out of rcS, rcH and monitrc. unfr0zen's setup refuses the
  result.
- C: stop nlclient after boot. The thermostat shows first, and the recovery
  rule stays armed.

## Design

1. **`/etc/init.d/nestlabs`:** after its `#!/bin/sh`, between marker
   comments, "if `/etc/init.d/nest-launcher` is executable, exec it with the
   same arguments". The rest stays as it is, so unfr0zen's setup still finds
   its line.
2. **`/etc/init.d/nest-launcher`** (new): `start` and `monit_start` run
   `/media/scratch/.nest-apps/nest-launcher` with a pid file; `stop`,
   `monit_stop` and `kill` send TERM, then KILL after 10 s; `restart` does
   both. It never goes through monit, so neither boot nor shutdown waits on
   it. Before starting, it stops any program left running from
   `.nest-apps` (an app whose launcher was killed still holds the screen).
   Without the program it says so and exits. Its output goes to
   `/tmp/nest-launcher.log`.
3. **`/etc/monit.d/nlclient.monitrc`:** replaced by a check of the
   launcher's pid file, unmonitored after 5 restarts in 20 cycles. No
   `client_recovery`, and no rule named nlclient.
4. **`crates/launcher/install-unit.sh`** copies the programs and the app
   folders, keeps the originals of both edited files in
   `/media/data/apps/.boot/` (never overwriting ones already there), and
   refuses, changing nothing, if either file is not what it expects, or if
   rcS, rcH or monitrc is not stock plus unfr0zen's own edits. Order: the
   monit rule first, then the init script, then `nestlabs`, so that the
   recovery rule is never active with nlclient gone. A second run changes
   only what differs. _(call)_
5. **`crates/launcher/uninstall-unit.sh`** takes the block out of
   `nestlabs`, restores the monit rule last, and leaves the programs and
   settings. It does not start nlclient; a reboot does. _(call)_
6. nestlocal stays: unfr0zen's updates come through it. _(call)_
7. A crashing launcher stays stopped; SSH and the USB console still work.
   _(call)_

## As built

- **One file is the switch.** The hook in `nestlabs` does nothing unless
  `nlclient.monitrc` is our rule. Install writes the rule last and uninstall
  first, so the disk is always wholly Nest's or wholly ours; a run cut off
  anywhere is safe and is finished by running it again. (This replaces the
  order in "Design" 4 and the hook in 1.)
- **monit's memory:** before the switch, install has monit leave `nlclient`
  and `limits-check` alone, and refuses if it does not. Reboot right after.
- **Originals** are kept twice, in `/etc/nest-apps` and
  `/media/data/apps/.boot` (a factory reset erases the second).
- Every write goes to the flash before its rename (UBIFS).
- The init script also ends nlclient (SIGKILL; it ignores TERM), and takes a
  lock, as rcS and monit can start it at once. **toybox's `mkdir` succeeds
  on a folder that exists**, so the lock is a file made with `set -C`.
- To stop the launcher by hand: `monit unmonitor nest-launcher` first, then
  `/etc/init.d/nest-launcher stop`. After a crash loop monit leaves it
  stopped until a reboot or `monit monitor nest-launcher`.

## First, on the spare

Restore rcS and monitrc from `/media/data/p0/*.orig` with the launcher
stopped, checking each against what is there. Restoring monitrc brings
nlclient's rule back in the same step the new `nlclient.monitrc` replaces
it: the new rule goes in first.

## Checks

Host: the init script and the edits against copies of the unit's files,
kept out of the repository (Nest's scripts are confidential); tests use
short stand-ins. unfr0zen's own `edit_rcs`, `set_up_local_cloud` and
`edit_monitrc` on the edited stand-ins.

Unit, each logged: boot to the list, and to the last app; shutdown time;
kill the launcher (monit restarts it); kill it six times (it stays stopped,
nothing reboots, `tier_recovery_state` is not written); program missing;
uninstall, reboot, the thermostat is back; install again. Not covered: a
real unfr0zen re-setup, which Erik runs.

## Left to the builder

Exact wording of messages, shell structure, and how the stand-ins look.

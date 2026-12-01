# Launcher boot implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task.

**Goal:** the unit boots into the launcher with nlclient never running, shuts
down normally, and can be put back.

**Architecture:** a small on-unit script (`boot-unit.sh`) makes and unmakes
the edits under a root prefix, so the same code is tested on a folder on the
PC and run on the unit over SSH. A host script copies the files and calls it.

**Tech stack:** POSIX sh (toybox/busybox on the unit; dash for tests), monit
5.4, start-stop-daemon 1.x.

**Spec:** [BOOT.md](BOOT.md)

## Global constraints

- monit's `client_recovery` rule is never active while nlclient cannot run.
- rcS, rcH and monitrc end up stock plus unfr0zen's own edits.
- Programs: `/media/scratch/.nest-apps`. Originals: `/media/data/apps/.boot/`,
  never overwritten.
- None of Nest's own files in the repository; stand-ins only.
- No scp on the unit: files go over `ssh ... cat`.
- The working copy has no git: no commit steps. Erik commits.

## Review focus

1. Install run twice: the second changes nothing (Task 2).
2. A `nestlabs` without exactly one nlclient start line: refuse, change
   nothing (Task 2).
3. Connection lost mid-install: rerunning finishes it; at every point in
   between, the recovery rule is inactive or nlclient can run (Task 2).
4. Launcher killed with an app open: the restart stops the app first
   (Task 1).
5. A stale pid file naming another process: neither start nor stop acts on
   that process (Task 1).

### Task 1: the init script and monit rule

**Files:** create `crates/launcher/rootfs/nest-launcher.init`,
`crates/launcher/rootfs/nlclient.monitrc`,
`crates/launcher/tests/boot/init.sh`.

**Produces:** `/etc/init.d/nest-launcher {start|monit_start|stop|monit_stop|kill|restart}`;
pid file `/var/run/nest-launcher.pid`; log `/tmp/nest-launcher.log`. For
tests, `NEST_ROOT` prefixes every path (empty on the unit).

- [ ] Tests (stand-in programs are copies of a static sleeper, run on the
      unit, as it needs Linux's `/proc`):
      `start_runs_it_and_writes_its_pid`; `start_twice_keeps_one`;
      `stop_ends_it_within_10_s`; `stop_kills_one_that_ignores_term`;
      `start_stops_a_leftover_app`; `a_stale_pid_is_left_alone`;
      `a_missing_program_exits_1_and_says_so`; `an_unknown_verb_exits_1`.
- [ ] Run; expect every one to fail (no script).
- [ ] Write the script. A process counts as ours when `/proc/PID/exe` is
      under `.nest-apps/` (with or without " (deleted)"); pid files only name
      candidates. monit rule, exactly:

  ```text
  check process nest-launcher with pidfile /var/run/nest-launcher.pid
    start program = "/etc/init.d/nest-launcher monit_start"
    stop program = "/etc/init.d/nest-launcher monit_stop"
    if 5 restarts within 20 cycles then unmonitor
  ```

- [ ] Run; expect all to pass. `dash -n` on the script.

### Task 2: making and unmaking the edits

**Files:** create `crates/launcher/rootfs/boot-unit.sh`,
`crates/launcher/tests/boot/edits.sh`.

**Produces:** `boot-unit.sh {check|install|uninstall} [ROOT]`; exit 0 done
or already so, 3 refused with the reason and nothing changed.

- [ ] Tests, on stand-in trees, under `dash` on the PC:
      `install_edits_only_its_two_files_and_adds_the_init_script` (rcS, rcH and
      monitrc byte-identical); `install_keeps_the_start_line` (exactly one);
      `install_twice_changes_nothing`; `originals_are_not_overwritten`;
      `refuses_two_start_lines`; `refuses_an_rcs_with_lines_between`;
      `refuses_a_monitrc_without_the_include`;
      `order_is_rule_then_script_then_nestlabs` (stop after each write by a
      `NEST_STOP_AFTER=n` test hook; after each n, the rule is ours or nothing
      has changed, and install again completes);
      `uninstall_restores_both_byte_for_byte`, rule last;
      `uninstall_keeps_programs_and_settings`.
- [ ] Run; expect failures. Write it. Every write is to `FILE.new`, mode
      copied, then `mv`. Block inserted after line 1, exactly:

  ```sh
  # nest-apps: begin
  [ ! -x /etc/init.d/nest-launcher ] || exec /etc/init.d/nest-launcher "$@"
  # nest-apps: end
  ```

- [ ] Run; expect all to pass.
- [ ] Check with unfr0zen's own code: a temporary test in
      `unfr0zen-core/src/setup.rs` and `nestlocal.rs` runs `edit_rcs`,
      `edit_monitrc` and `set_up_local_cloud` on the edited stand-ins, and
      `set_up_local_cloud` on a copy of the unit's edited `nestlabs` kept in
      `.work/`. Expect Ok and our block intact. Remove the temporary test. If
      the crate does not build on Windows, say so and leave this open.

### Task 3: host scripts

**Files:** create `crates/launcher/build-unit.sh` (as surface's, building
both programs, with cargo-zigbuild or, without it, rust-lld),
`crates/launcher/install-unit.sh UNIT [CORE]`,
`crates/launcher/uninstall-unit.sh UNIT`; `SSH_OPTS` as in surface's.

- [ ] install: `boot-unit.sh check` first, stop on refusal; copy programs
      (`.new`, compare md5, `mv`); write `app.json` with the scratch path only
      if absent, config only when CORE is given; then `install`. Does not
      reboot or start anything: says to reboot.
- [ ] Test with a fake `ssh` on PATH that runs the command under a test
      root: `a_refusal_copies_nothing`; `an_existing_app_json_and_icon_are_kept`;
      `a_bad_copy_is_not_moved_into_place`.

### Task 4: the spare (each step logged; stop and ask if one fails)

- [ ] Copy `/etc/init.d/{rcS,rcH,nestlabs}`, `/etc/monitrc` and the monit
      rules to `.work/unit-before/` (ignored). Confirm no app is open.
- [ ] Put the new `nlclient.monitrc` in place, then restore rcS and monitrc
      from `/media/data/p0/*.orig`, first checking that only the `#p0` line
      differs. `monit -t`. Do not reload monit yet.
- [ ] `install-unit.sh`, stop the hand-started launcher, reboot.
- [ ] Boot: launcher up, nlclient absent, Wi-Fi up, `monit summary` shows
      nest-launcher. Time the shutdown: under 60 s.
- [ ] Reboot with Q-SYS last used: it opens. (Erik confirms on the screen.)
- [ ] Kill the launcher: back within 15 s. With an app open: same, one app
      at most. Kill it 6 times quickly: stays stopped, uptime unbroken, no
      `/media/data/tier_recovery_state`.
- [ ] Program renamed away, reboot: SSH up, nothing loops. Put it back.
- [ ] Uninstall, reboot: nlclient runs. Install, reboot: launcher.

### Task 5: notes

- [ ] `HANDOFF.md` (results, device state), `PLAN.md` phase 4,
      `surface/README`-style usage in `tools/qsys/README.md`.
- [ ] `cargo test`, clippy and `cargo fmt --check` for the changed crates,
      and the ARM tests on the unit.

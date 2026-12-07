# Macropad phase 0 probe Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A read-only script that reads the unit's USB gadget setup over SSH and writes a report Erik can paste into issue #9.

**Architecture:** `probe.sh` runs on the PC. It sends one read-only shell script to the unit over `ssh ... sh -s`, captures the output as the report, copies four modules back with a checksum check, and redacts the report on the PC. A test stands in a folder for the unit and an `ssh` that runs the command locally, as `crates/launcher/tests/boot/host.sh` does.

**Tech Stack:** POSIX sh (the unit has busybox; the PC runs Git Bash or similar), `dash` for tests, shellcheck and shfmt through pre-commit.

**Spec:** `apps/macropad/PROBE.md` (phase 0 of `apps/macropad/DESIGN.md`).

## Global Constraints

- Nothing on the unit is loaded, mounted, written, restarted or unbound. Only reads, plus `cat` of files back to the PC.
- Usage: `sh apps/macropad/tools/probe.sh UNIT_ADDRESS`. Exit 2 on wrong usage, exit 1 if the unit cannot be reached, otherwise 0, including when checks come back "missing".
- `SSH_OPTS` adds ssh options, as in `install-unit.sh`. `NEST_UNIT_ROOT` (test only) prefixes every path on the unit; `NEST_BUILD` (default `<repo>/build`) is where the output goes.
- Output: `$NEST_BUILD/macropad-probe/report.txt`, `kernel-crcs.txt`, `modules/<name>.ko`. Any earlier `macropad-probe/` is replaced whole.
- Every path read on the unit goes through `$R` (the remote copy of `NEST_UNIT_ROOT`, empty on a real unit). Read the kernel release from `$R/proc/sys/kernel/osrelease` and loaded modules from `$R/proc/modules`, not `uname`/`lsmod`, so the test can stand them in.
- Report sections start with a line `== <title> ==`. A failed check prints `missing` under its title.
- Never commit `build/`, the `.ko` files or a report. Four-space indent, `switch_case_indent` (`.editorconfig`).
- Commit subjects: `macropad: <lowercase imperative>`.

## Review Focus

1. **A command that writes to the unit.** A person trusts "read only". Test: every file under the stand-in unit has the same checksum, and no file is added, after a run (Task 1).
2. **Unit unreachable or SSH refused.** Expected: one clear line, exit 1, and no `report.txt` left looking complete. Test: an `ssh` that exits 255 (Task 1).
3. **Serials leaking into the pasted report.** `g_acm_ms`'s `iSerialNumber`, a `serial=` argument in `usb-gadget`, MAC addresses in `dmesg`, and the unit's address. Test: each one planted in the stand-in, none in `report.txt` (Task 3).
4. **A module arriving cut short** over a flaky link. Expected: that module is removed from `modules/` and the report says it did not arrive whole. Test: an `ssh` that truncates one `cat` (Task 2).
5. **A unit with no `/proc/config.gz`, no configfs and no `g_acm_ms` loaded** (USB shell off). Expected: each section says `missing`, the run completes, exit 0. Test: a second, near-empty stand-in unit (Task 1).

---

### Task 1: The report

**Files:**

- Create: `apps/macropad/tools/probe.sh`
- Test: `apps/macropad/tools/probe-test.sh`

**Interfaces:**

- Produces: the CLI and environment in Global Constraints; `on_unit()` (as `install-unit.sh`'s: `ssh ${SSH_OPTS:-} "root@$unit" "$@"`); `$out` = `$NEST_BUILD/macropad-probe`; `release` (the unit's kernel release, read once, used by Task 2).

- [ ] **Step 1: Write the test.** `probe-test.sh` sources `crates/launcher/tests/boot/lib.sh` (`ok`, `no`, `is`, `done_testing`) and puts a fake `ssh` first on `PATH` that runs its last argument with `dash -c`, passing stdin through (as `host.sh`'s). `NEST_FAKE_SSH_FAIL=1` makes it exit 255. It builds stand-in unit `full` with:
  - `proc/sys/kernel/osrelease` = `4.1.15-test`; `proc/version`; `proc/modules` with a `g_acm_ms` line; `proc/mounts` with a `configfs /sys/kernel/config configfs` line
  - `proc/config.gz` gzipped from `CONFIG_MODVERSIONS=y` and `# CONFIG_USB_CONFIGFS_F_HID is not set`
  - `proc/kallsyms` with two `__crc_` lines and one other symbol
  - `lib/modules/4.1.15-test/kernel/drivers/usb/gadget/{libcomposite,usb_f_acm,u_serial,usb_f_mass_storage}.ko`, each a small file holding `vermagic=4.1.15 test`
  - `sys/class/udc/ci_hdrc.0/state` = `configured`
  - `sys/module/g_acm_ms/parameters/file` = `/dev/x`
  - `etc/init.d/usb-gadget` with `USB_GADGET_MOD=g_acm_ms`; `etc/inittab` with a `ttyGS0` line

  It also builds stand-in unit `bare` with only `proc/sys/kernel/osrelease`. Checks:
  - `full`: exit 0; `report.txt` holds `== kernel ==` followed by `4.1.15-test`, `CONFIG_MODVERSIONS=y`, `configured`, `USB_GADGET_MOD=g_acm_ms`, `ttyGS0` and `file=/dev/x`.
  - `full`: `kernel-crcs.txt` has exactly the two `__crc_` lines.
  - `full`: `find . -type f | sort | xargs md5sum` of the stand-in is the same before and after the run.
  - `bare`: exit 0; `report.txt` has `missing` under `== kernel config ==` and under `== g_acm_ms parameters ==`.
  - `NEST_FAKE_SSH_FAIL=1`: exit 1, and no `report.txt`.
  - No argument: exit 2.

- [ ] **Step 2: Run it and see it fail.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: FAIL lines (no probe.sh yet).
- [ ] **Step 3: Write `probe.sh`.** Usage check, then `on_unit true </dev/null` or print `cannot reach root@$unit over ssh` and exit 1. Build the report in `$out.new/` and rename it to `$out` only at the end, so a failed run leaves no half report. Feed one read-only heredoc to `on_unit "R='${NEST_UNIT_ROOT:-}' sh -s"`. It has a helper `section TITLE COMMAND` that prints the title line, then the command's output, or `missing` if the command fails or prints nothing. Sections, in this order:
  - `kernel`: osrelease and `/proc/version`
  - `firmware`: every `$R/etc/*version*` and `$R/etc/*release*` file, with its name
  - `kernel config`: `zcat` of config.gz, grep `MODVERSIONS|CONFIGFS|USB_CONFIGFS|F_HID|LIBCOMPOSITE|USB_GADGET|USB_G_`
  - `modules on the unit`: `find $R/lib/modules/<release>`, grep `composite|usb_f_|g_acm|u_serial|hid|mass`
  - `modules loaded`: `$R/proc/modules`
  - `configfs`: grep configfs in `$R/proc/mounts`, then `ls $R/sys/kernel/config/usb_gadget`
  - `udc`: each `$R/sys/class/udc/*/` as `name: state`
  - `usb-gadget script`: the whole file, then `grep -l usb-gadget $R/etc/init.d/* $R/etc/inittab`
  - `g_acm_ms parameters`: `name=value` per file under `$R/sys/module/g_acm_ms/parameters`
  - `usb shell`: grep `ttyGS` in inittab, `ls $R/dev/ttyGS*`
  - `module tools`: `command -v insmod rmmod modprobe modinfo`
  - `space`: `df` of `$R/media/scratch` and `$R/media/data`
  - `dmesg`: grep `-iE 'gadget|udc|ci_hdrc|acm|mass_storage|hid'`
  - `kernel crcs`: `grep -c __crc_` in kallsyms

  The `__crc_` lines themselves go to `kernel-crcs.txt` through a second `on_unit` call, so they stay out of the report.

- [ ] **Step 4: Run it and see it pass.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: all `ok`. Then `pre-commit run --files apps/macropad/tools/probe.sh apps/macropad/tools/probe-test.sh` passes.
- [ ] **Step 5: Commit.** `git add apps/macropad/tools/probe.sh apps/macropad/tools/probe-test.sh`, then `git commit -m "macropad: add a read-only probe of the unit's usb gadget"`.

### Task 2: The modules, copied back

**Files:**

- Modify: `apps/macropad/tools/probe.sh`
- Test: `apps/macropad/tools/probe-test.sh`

**Interfaces:**

- Consumes: `on_unit`, `$out`, `release` from Task 1.
- Produces: `$out/modules/<name>.ko`, and a report section `== modules copied ==` with one line per module: `<name>: copied, <vermagic line>`, `<name>: not on the unit`, or `<name>: did not arrive whole`.

- [ ] **Step 1: Write the tests.**
  - `full`: each of the four `.ko` files in `modules/` matches the stand-in's by md5, and the report has `libcomposite: copied, vermagic=4.1.15 test`.
  - With `usb_f_mass_storage.ko` removed from the stand-in: `usb_f_mass_storage: not on the unit`, exit 0.
  - With the fake ssh truncating when `NEST_FAKE_SSH_CUT=u_serial` (its command contains `u_serial` and `cat`: pipe through `head -c 3`): no `modules/u_serial.ko`, and `u_serial: did not arrive whole`.
- [ ] **Step 2: Run them and see them fail.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: FAIL on the new checks.
- [ ] **Step 3: Add the copying.** For each name, find its path with `find $R/lib/modules/<release> -name <name>.ko` on the unit. `cat` it back into `$out.new/modules/`, then compare the local `md5sum` with `md5sum` run on the unit (as `install-unit.sh`'s `put`, in reverse). Delete the copy on a mismatch. The vermagic comes from `grep -a -o 'vermagic=[^[:cntrl:]]*'` on the local copy.
- [ ] **Step 4: Run them and see them pass.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: all `ok`.
- [ ] **Step 5: Commit.** Use `git commit --fixup` onto Task 1's commit, as AGENTS.md says. This is one logical change.

### Task 3: Redaction

**Files:**

- Modify: `apps/macropad/tools/probe.sh`
- Test: `apps/macropad/tools/probe-test.sh`

**Interfaces:**

- Consumes: `$out.new/report.txt` before the rename.
- Produces: a redacted `report.txt`, and a last line in it: `Serial numbers, MAC addresses and the unit's address were taken out.`

- [ ] **Step 1: Write the tests.** Plant these in `full`:
  - `sys/module/g_acm_ms/parameters/iSerialNumber` = `SERIAL0123456789`
  - a `serial=SERIAL0123456789` argument in `usb-gadget`
  - `18:b4:30:aa:bb:cc` in a `dmesg` stand-in: a `dmesg` script on the fake PATH that prints one gadget line with it

  Run with the unit address `10.9.8.7`, which the fake ssh ignores. Expected: `report.txt` contains none of `SERIAL0123456789`, `18:b4:30:aa:bb:cc` or `10.9.8.7`, and still contains `iSerialNumber=` and `4.1.15-test`.

- [ ] **Step 2: Run them and see them fail.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: FAIL on the redaction checks.
- [ ] **Step 3: Add `redact FILE`.** A `sed -E` on the PC with three rules:
  - the value after `iSerialNumber=`, `SerialNumber=`, `serial=` or `serial:` (case-insensitive) becomes `<removed>`
  - `([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}` becomes `<mac removed>`
  - the literal unit address becomes `<unit address>`, with its dots escaped
- [ ] **Step 4: Run them and see them pass.** Run `dash apps/macropad/tools/probe-test.sh`. Expected: all `ok`.
- [ ] **Step 5: Commit.** Again a fixup onto Task 1's commit.

### Task 4: The app's notes

**Files:**

- Create: `apps/macropad/DESIGN.md` (the `DESIGN.md` from issue #9's body, verbatim)
- Create: `apps/macropad/README.md`
- Keep: `apps/macropad/PROBE.md`, `apps/macropad/PLAN.md`

- [ ] **Step 1: Copy DESIGN.md out of the issue.** Get the text between `<details>` and `</details>` from `gh api repos/ecarlson88/Nest-Sys/issues/9 --jq .body`, without the summary line. Check it starts `# Macropad: design`.
- [ ] **Step 2: Write README.md.**
  - Title `# Macropad`, then one paragraph on what the app will be, linking DESIGN.md.
  - `## Status`: "Phase 0: a read-only probe of the unit. No app yet."
  - `## Probe`: the run command, what it writes where, "paste `report.txt` into #9; never commit `build/`", and the test command `dash apps/macropad/tools/probe-test.sh`.

  Then, in the root `README.md`'s `## Status` table, add the row `| Macropad app | Phase 0: a read-only probe of the unit's USB gadget. No app yet. |` after Spotify's, take "USB macropad" out of the "Planned apps" row, and let the formatter realign the columns. AGENTS.md lets an app's pull request touch only its own folder, but it also names this table as where an app says how far along it is.

- [ ] **Step 3: Check.** Run `pre-commit run --all-files`. Expected: passes (markdown formatting included).
- [ ] **Step 4: Commit.** `git add apps/macropad/DESIGN.md apps/macropad/README.md apps/macropad/PROBE.md apps/macropad/PLAN.md README.md`, then `git commit -m "macropad: add the design and the phase 0 notes"`.

### After the tasks (Erik, on his PC)

Run `sh apps/macropad/tools/probe.sh <unit>` (adding `SSH_OPTS` if needed), and paste `build/macropad-probe/report.txt` into #9. Keep `kernel-crcs.txt` and `modules/` for phase 1. The findings then go into DESIGN.md's "What is known", and phase 1 is planned.

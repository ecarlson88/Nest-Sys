# Macropad: the phase 0 probe

Approved by Erik on 2026-12-06. Phase 0 of [DESIGN.md](DESIGN.md): find out
what the unit has for a USB gadget before the module (phase 1) and the
gadget (phase 2) are planned. Nothing here changes the unit.

## Why

Phases 1 and 2 rest on facts only the unit has: which gadget modules it
carries, the symbol checksums a module built from Nest's 6.1 source must
match on this unit's 6.3-5, and how `usb-gadget` sets up `g_acm_ms` today.
The unit is reached from Erik's PC only, so this is a script he runs there.

## Approaches

- **A read-only script that writes a report (chosen).** Repeatable,
  nothing to mistype. It puts `apps/macropad/` on `main` before the app's
  code, which AGENTS.md otherwise keeps as an issue; the probe counts as the
  app's first code.
- Commands posted on issue #9, output pasted back. Fits the rule, but is
  hand work and easy to miss a step of.

## Design

- `sh apps/macropad/tools/probe.sh UNIT_ADDRESS`, run from the repository
  on Erik's PC, in the manner of `crates/launcher/install-unit.sh` (POSIX
  sh, `SSH_OPTS`).
- **Read only.** Nothing is loaded, mounted, written, restarted or unbound
  on the unit. A check that cannot be made says "missing", and the probe
  goes on.
- **What it reads:** kernel and firmware version; the gadget modules on the
  unit and those loaded; `/proc/config.gz` (`MODVERSIONS`, configfs, HID,
  libcomposite); whether configfs is mounted; the UDC's name and state;
  `/etc/init.d/usb-gadget` whole and what calls it; `g_acm_ms`'s
  parameters; init's `ttyGS0` line; the module tools on the unit; free
  space on scratch and data; gadget lines from `dmesg`; the kernel's
  exported symbol checksums (`__crc_` in `/proc/kallsyms`).
- **What it copies back:** `libcomposite.ko`, `usb_f_acm.ko`, `u_serial.ko`
  and `usb_f_mass_storage.ko`, each checked to have arrived whole, for phase
  1. They stay in the ignored `build/` and are never committed.
- **Output:** `build/macropad-probe/` with `report.txt` (serial numbers, MAC
  addresses and the unit's address taken out, so it can be pasted into #9),
  `kernel-crcs.txt` and `modules/`.

## Calls made (Erik to check)

- No CI test: that means editing `ci.yml`, which an app's pull request does
  not touch. A test of the probe against a stand-in unit is in
  `apps/macropad/tools/probe-test.sh`, run by hand with `dash`; pre-commit's
  shellcheck and shfmt check both scripts.
- This file sits in `apps/macropad/`, not `docs/`, which is the website.
- DESIGN.md moves here from the issue as it is; its out-of-date names are
  updated when phase 1 is planned.

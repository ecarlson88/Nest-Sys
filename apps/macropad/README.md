# Macropad

Makes the unit a USB keyboard of macros, a volume knob and a Windows wheel
for the computer it is plugged into, with nothing to install there. The
macros are edited in `macros.json` on a small drive, MACROPAD, that the
computer sees beside the keyboard. What it does and why is in
[DESIGN.md](DESIGN.md); the rules every launcher app keeps are in
[APPS.md](../../tools/launcher/APPS.md).

## Status

Phase 3: the app (Pick, Keys with profiles and its menu, Volume, Dial, and
the drive), packed by hand with its module; not published, as CI cannot
build the module. The probe's design is [PROBE.md](PROBE.md), and how it
was built, [PLAN.md](PLAN.md).

## The app

Opened, it shows **Pick**: turn to Keys, Volume or Dial and click. In
**Keys** a turn moves through the profile's macros and a click sends the
one in the middle; a short hold opens its menu (profiles, Reload from
drive, Change mode). In **Volume** each detent is a volume step and a click
mutes; a short hold goes back to Pick. In **Dial** the ring is a Surface
Dial for Windows, its click passed through as it is, so Windows' own hold
opens its wheel menu. A long hold leaves from every screen.

The first start after a boot swaps the unit's own USB gadget for the
macropad's: the computer sees it unplugged and plugged back, and the USB
shell drops for a moment. It stays until the next boot.

In a browser, where the reports are printed instead of sent and the drive
is a file in the temporary folder:

```sh
cargo run -p macropad      # then http://127.0.0.1:8480
cargo test -p macropad
```

For a unit, build the program and the module (below), then pack both:

```sh
sh crates/launcher/build-unit.sh macropad macropad
mkdir -p build/macropad-pkg
cp build/macropad-armv7 build/macropad-pkg/macropad
cp build/macropad-module/usb_f_hid.ko build/macropad-pkg/
nest-app pack apps/macropad/pack --program build/macropad-pkg/macropad \
    --program build/macropad-pkg/usb_f_hid.ko -o build/macropad-pkg/macropad.nestapp
nest-app install UNIT_ADDRESS build/macropad-pkg/macropad.nestapp
```

`pack/` holds `app.json` and `icon.png` (drawn by `cargo run -p macropad
--example icon`). It is not `package/` so that CI, which publishes every
`package/`, does not publish the app without its module.

## Probe

From the repository, on a computer that reaches the unit over SSH:

```sh
sh apps/macropad/tools/probe.sh UNIT_ADDRESS
```

It changes nothing on the unit. It writes `build/macropad-probe/`:

- `report.txt`: what the unit has for a USB gadget, with serial numbers,
  MAC addresses and the unit's address taken out. Paste it into issue #9.
- `kernel-crcs.txt`: the kernel's exported symbol checksums, for phase 1.
  A 4.1 kernel may leave these out of `/proc/kallsyms`, so this can be
  empty; the modules below hold the checksums of every kernel symbol they
  use, in their `__versions` sections (`modprobe --dump-modversions`).
- `modules/`: the unit's `libcomposite`, `usb_f_acm`, `u_serial` and
  `usb_f_mass_storage` modules, for phase 1.

Never commit `build/`: the modules are Nest's. `SSH_OPTS` adds options for
ssh, as for `crates/launcher/install-unit.sh`. Its tests, against folders
standing in for the unit:

```sh
dash apps/macropad/tools/probe-test.sh
```

## Module

`usb_f_hid.ko`, the kernel's USB HID gadget function, which the unit's
firmware leaves out. Built on Linux (WSL on Windows) with `git`, `make`,
`bc`, a host `gcc` and `arm-none-eabi-gcc` (Ubuntu: `build-essential bc
gcc-arm-none-eabi`):

```sh
sh apps/macropad/module/build.sh build/macropad-module build/macropad-probe/modules
```

It clones Nest's kernel source (6.1), builds the module alone and writes
`build/macropad-module/usb_f_hid.ko`. The second argument, the probe's copy
of the unit's modules, is optional: with it, every CRC those modules know
is checked, and a module the unit would refuse is not written.
`NEST_KERNEL_TREE` reuses a clone instead of making a new one.

## Gadget by hand

`tools/gadget.sh`, run on the unit over SSH (never the USB shell, which
drops), swaps the stock gadget for the macropad's: the root shell's port, a
keyboard, media keys, the Windows wheel and, given an image, the drive.
Copy it and the module to the unit's `/tmp`, then:

```sh
sh /tmp/gadget.sh /tmp/usb_f_hid.ko [IMAGE]
```

There is no way back but a reboot: taking the gadget apart hangs the unit
(DESIGN.md, phase 2).

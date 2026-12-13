# Macropad: design

Drafted with Erik on 2026-12-02, for his review. A launcher app for the gen 3
([APPS.md](../../tools/launcher/APPS.md)) that makes the unit a USB device for the
computer it is plugged into: a keyboard of macros, a volume knob and a
Windows wheel (the Surface Dial's kind of device). Not built yet; nothing
here has been tried on a unit.

## Why

Erik is on Windows and wants the unit on his desk to do something for the
computer it is plugged into. Over USB the computer needs nothing installed:
it sees a keyboard and a wheel as it would any other. The unit is on USB
power at the desk already ([PLAN.md](../../tools/launcher/PLAN.md)), so the cable is
there.

## Goals

- Three modes, one at a time: **Keys** (pick a macro with the ring, click to
  send it), **Volume** (the ring is the computer's volume, click mutes) and
  **Dial** (the ring and click are a Windows wheel).
- Nothing to install on the computer. Keys and Volume work on Windows,
  macOS and Linux; Dial is Windows' own.
- The USB root shell keeps working, and unfr0zen still finds the unit.
- Macros are edited on the computer, in a file on a small USB drive the unit
  shows, and take effect when the drive is ejected. SSH is the fallback.
- Sets of macros (profiles), such as one per application, chosen on the
  unit.

## Non-goals (for now)

- Editing macros on the unit's screen, or from a page on the computer.
- **Switching profiles by itself** as the application in front changes. A
  USB keyboard cannot see which window is in front; that needs a program on
  the computer, and Erik does not want one installed for now. The profiles
  are shaped so one could be added later (a profile could name the
  programs it is for).
- A Wi-Fi way to reach the computer (for a unit not plugged into it).
- Reading the computer's volume back to show it: a USB keyboard cannot.
- Keyboard layouts other than US for typed text.

## Anti-goals

- **A key that stays down on the computer.** Every press is followed by its
  release; leaving, SIGTERM and a lost cable release everything.
- **A ring loop that blocks** because the computer is asleep or unplugged:
  writes to the HID device never wait.
- **A unit unfr0zen cannot find or set up again**, or one without its USB
  shell.
- **Typing into the wrong place by accident:** a turn never sends a key in
  Keys mode; only a click does.
- **The unit reading the drive while the computer writes it.** The unit
  reads the drive's image only once the computer has let go of it.

## Can it be both a macropad and a wheel?

Yes, to the computer. One USB device can carry a keyboard, media keys and a
wheel at once, and Windows lists each as its own device. What cannot be
shared is the ring: it either picks macros, turns the volume or turns the
wheel. So the app has modes, and the computer always sees all three devices,
whichever mode is on the screen.

## What is known, and what is not

Read in Nest's published kernel source for the gen 3
(`nest-learning-thermostat/6.1/linux-imx-4.1.15`, `diamond3_defconfig` and
`diamond3_release_fragment`) and in this repository:

- The USB controller can be a device (`USB_CHIPIDEA_UDC=y`), as it is today
  for the root shell. `USB_GADGET_VBUS_DRAW=500`.
- `CONFIGFS_FS=y`. `libcomposite` is a module (`=m`, pulled in by
  `USB_G_ACM_MS=m`), and in this tree it always has the configfs gadget code
  (`drivers/usb/gadget/Makefile`: `configfs.o` is in `libcomposite-y`;
  `configfs.c` registers `usb_gadget` as the module loads).
- `usb_f_acm` and `u_serial` are modules (selected by `USB_G_ACM_MS`).
- **`usb_f_hid` is not built** (`USB_CONFIGFS_F_HID` is not set). Its source,
  `drivers/usb/gadget/function/f_hid.c`, is in the tree and takes its report
  descriptor through configfs.
- `/etc/init.d/usb-gadget` loads `g_acm_ms` (ACM and mass storage) when the
  USB shell is on; unfr0zen's setup refuses that script unless it has
  exactly one `USB_GADGET_MOD=g_acm_ms` line
  (`crates/unfr0zen-core/src/common/rootfs.rs`). **So it is not edited.**
- unfr0zen knows a running gen 3 by `2464:0030`, and its terminal opens the
  shell by that identity (`APP_ACM`, `crates/unfr0zen-host/src/diamond3/usb.rs`).
- `usb_f_mass_storage` is a module (selected by `USB_G_ACM_MS`). When the
  computer ejects a removable drive, the kernel closes its file
  (`do_start_stop` in `f_mass_storage.c`), so the LUN's `file` reads empty;
  it refuses if the computer has asked to prevent removal. This kernel has
  no `forced_eject`, so the unit cannot take the drive back by force.
- `BLK_DEV_LOOP`, `MSDOS_FS` and `VFAT_FS` are built in (not needed by this
  design, which reads the image itself).
- `platform/common/zbwake/build.sh` already builds a module for these
  kernels from Nest's sources and makes the symbol CRCs the kernel checks.

Found by the phase 0 probe on the spare (6.3-5, kernel `4.1.15-6.3-5`,
built 2025-02-05), on 2026-12-13:

- `/lib/modules` has `libcomposite`, `usb_f_acm`, `u_serial`,
  `usb_f_mass_storage`, `usb_f_rndis`, `g_acm_ms` and `g_mass_storage`; no
  `usb_f_hid`. `g_acm_ms`, `usb_f_acm`, `u_serial`, `usb_f_mass_storage` and
  `libcomposite` are loaded. `insmod`, `rmmod`, `modprobe` and `modinfo`
  are there.
- `CONFIG_USB_CONFIGFS` is not set, but the unit's `libcomposite.ko` still
  has the configfs gadget code (`configfs_register_subsystem`,
  `unregister_gadget_item`), as the source said. **configfs is built in but
  not mounted**; the app mounts it.
- `CONFIG_MODVERSIONS=y`. `/proc/kallsyms` shows no `__crc_` lines, but the
  unit's modules hold the 6.3-5 CRCs of the 127 symbols they import, and
  `libcomposite`, `u_serial` and `usb_f_mass_storage` the CRCs of what they
  export. A module built from 6.1 is checked against those.
- `usb-gadget` loads `g_acm_ms` when the unit is unlocked (otherwise
  `g_mass_storage`), with only `iSerialNumber=` (the unit's serial) on the
  command line; `rcS` calls it. `g_acm_ms`'s parameters: `idVendor` 9316
  (`0x2464`), `idProduct` 48 (`0x0030`), `bcdDevice` 256 (`0x0100`),
  `iManufacturer` "Nest", `iProduct` "Learning Thermostat", one removable
  LUN with `file` empty: **the stock drive shows nothing today.**
- The UDC is `ci_hdrc.0` (`2184000.usb`), high speed, not self-powered.
- The root shell is `ttyGS0::respawn:` in inittab.
- Scratch has 149 MB free, data 19.6 MB.

Found in phase 1, on the same unit and day:

- **`usb_f_hid.ko` built from the 6.1 tree loads on 6.3-5**: `insmod`
  exits 0 with nothing in `dmesg`, `libcomposite` counts it as a user, and
  `rmmod` takes it out again; `g_acm_ms` and the USB shell are untouched.
- The whole 6.1 kernel does not build with gcc 9 (`__asmeq`'s `.err` in
  ARM inline assembly), and need not: `modules_prepare`, then `f_hid.c` as
  an out-of-tree module with a `Module.symvers` written by the script.
- It imports 53 symbols. 39 of them, `module_layout` and every
  `libcomposite` export among them, take the CRC the unit's own 17 modules
  carry (their `__versions`, and `__crc_` in the exporters). The other 14
  (`cdev_*`, `*_chrdev_region`, `__class_create`, `class_destroy`,
  `device_create`, `device_destroy`, `ida_simple_*`, `idr_is_empty`,
  `abort_exclusive_wait`, `noop_llseek`) are used by no module on the unit;
  theirs come from genksyms over the 6.1 sources, which give the unit's CRC
  for all 58 symbols both know.
- Built with Ubuntu 20.04's `gcc-arm-none-eabi` 9.2.1 (the unit's kernel
  says gcc 9.3.0). modpost warns of an empty `.noinit` section; the kernel
  ignores it.

Found in phase 2, the gadget by hand over SSH on the spare and a Windows 11
PC, on 2026-12-13:

- **The gadget works.** With `g_acm_ms` unloaded and a configfs gadget of
  the same identity (`bcdDevice` one higher) bound to `ci_hdrc.0`, Windows
  shows the COM port (the same COM21 as before), a HID keyboard, a
  HID-compliant consumer control device, a HID-compliant system multi-axis
  controller and the mass storage device, all working.
- **Reports arrive.** A Caps Lock press and release written to `/dev/hidg0`
  toggles Windows' Caps Lock; Volume Up and Down (Consumer 0xE9, 0xEA) move
  its volume one step each. The wheel was seen as a device, but no dial
  report was sent yet.
- **4.1's `f_hid` needs a patch.** It never ends a control reply with a
  zero-length packet, so a report descriptor of a multiple of 64 bytes (ours
  is 128) stalls Windows' request for it: Code 10 on the HID interface.
  `module/build.sh` patches it as later kernels do.
- **configfs takes each `write()` as the whole value**, so the report
  descriptor goes into `report_desc` in one write; it can only be written
  while the function is not linked into a configuration (`EBUSY`).
- **The root shell comes back by itself:** init's respawn opens `ttyGS0`
  again on the new ACM function, and the shell answers on COM21.
- **The drive behaves as hoped.** A 2 MB FAT image (`mkfs.vfat` is on the
  unit) shows in Explorer as a removable drive; a file written there and
  Explorer's Eject leave the LUN's `file` empty and the file readable in the
  image; written back into `file`, the drive shows again within 3 s, with no
  prevent-removal in the way.
- **The gadget cannot be taken down.** Removing the ACM function
  (`rmdir functions/acm.usb0`) waits for `ttyGS0` to close, and init's
  shell keeps it open; the unit hangs until the watchdog reboots it, twice
  in two tries. Unbinding and rebinding the UDC, and unlinking functions
  from the configuration, are safe. So the way back to `g_acm_ms` is a
  reboot.
- `nlshutdownd`'s "USB is present" went on as before; nothing stock
  reloaded `g_acm_ms`.

Not known until checked on the unit:

- That Windows' wheel menu takes the dial's reports as it does the Surface
  Dial's over Bluetooth.
- That unfr0zen still lists the unit and its terminal opens the shell (the
  identity is unchanged, but unfr0zen was not run).

## Approaches considered

### Reaching the computer

- **USB HID gadget (chosen).** Nothing on the computer; works whatever it
  runs. Needs one module we build, and a unit plugged into that computer.
- **A program on the computer, over Wi-Fi.** No kernel work, and the unit
  could be anywhere; but a program to install and keep running on every
  computer, and a Windows wheel would need it to fake one.

### Setting up the gadget

- **A. The app sets it up on its first start after a boot, and leaves it
  (chosen).** No change to the launcher or the boot; installs as a package
  like any app. The computer sees the unit re-plug once, the first time the
  app starts after a boot (at boot, when it was the last app used). A
  configfs gadget is not a program, so this does not break "start no other
  programs that outlive you".
- **B. The launcher's boot sets it up.** The unit is a keyboard from power
  up, but every unit with the launcher changes, used or not, and shared code
  changes on `feature/launcher`.
- **C. Set up on start, taken down on leaving.** The computer would see a
  re-plug at every start and exit, and the USB shell would drop each time.

### The HID devices

- **One HID function with report IDs (chosen):** keyboard (1), media keys
  (2) and wheel (3) as three top-level collections in one descriptor, one
  `/dev/hidg0`, one interrupt endpoint. Windows makes a device of each
  collection.
- Three HID functions: three endpoints and three `/dev/hidgN`; simpler
  descriptors, more endpoints on the controller. The fallback if Windows
  does not take the wheel from a shared descriptor.

## Design

### Names

| What              | Name                                                                     |
| ----------------- | ------------------------------------------------------------------------ |
| Crate and program | `apps/macropad`, binary `macropad`                                       |
| Kernel module     | `usb_f_hid.ko`, built by `apps/macropad/module/build.sh`                 |
| App id and name   | `macropad`, "Macropad"                                                   |
| Notes             | `apps/macropad/` (this file)                                             |
| Package           | `macropad-<version>.nestapp`, starting at `0.1.0`, with the module in it |

`app.json` and `icon.png` are in `pack/`, not `package/`: CI publishes every
`package/`, and cannot build the module, so a package it made would lack
it. The package carries `bin/macropad` and `bin/usb_f_hid.ko`, packed by
hand (README.md) until building the module is part of publishing. `/media/scratch`
is not noexec, and `insmod` reads the file from there.

### The module

[`module/build.sh`](module/build.sh), after unfr0zen's zbwake: clone
Nest's `linux-imx-4.1.15` (6.1), merge `diamond3_defconfig` and the release
fragment as they are, `modules_prepare`, and build
`drivers/usb/gadget/function/f_hid.c` with `u_hid.h` and `u_f.h` as an
out-of-tree module. modpost's list of what it uses is the list of CRCs to
find: for each, genksyms over the sources this configuration compiles that
export it, `libcomposite`'s among them, and `module_layout`. Given a folder
of a unit's modules (the probe's `modules/`), it checks each CRC they know
and fails on a difference. It needs Linux (WSL on Windows).

Built by hand into the package at first; nothing of Nest's is committed.
Wiring it into CI waits until the app needs it there.

### The gadget

Set up through configfs by the app, when `/sys/kernel/config/usb_gadget/nest`
does not exist yet (the first start after a boot):

1. Mount configfs at `/sys/kernel/config` if it is not; `insmod
libcomposite` and `usb_f_acm` if they are not loaded (`modprobe` from
   the unit's modules), then `insmod
/media/scratch/.nest-apps/macropad/bin/usb_f_hid.ko`.
2. Take the running gadget's identity (vendor, product, strings, serial)
   from what `usb-gadget` passes `g_acm_ms`; phase 0 says where it is.
3. Unbind and unload `g_acm_ms`.
4. Make `usb_gadget/nest` with the **same `idVendor` and `idProduct`
   (`2464:0030`)**, strings and serial as before, a higher `bcdDevice` (so
   Windows reads the new interfaces instead of what it cached), and one
   configuration with, in this order:
   - `acm.usb0`: the root shell's port, first, so its interfaces stay 0 and
     1 as before (Windows' COM port and unfr0zen's terminal).
   - `hid.usb0`: `protocol` 0, `subclass` 0, `report_length` 9, and the
     report descriptor below.
   - `mass_storage.usb0`: one LUN, `removable` 1, `ro` 0, `cdrom` 0, `file`
     the drive's image (see "The drive"). `usb_f_mass_storage` loaded first
     if it is not.
5. Bind it to the UDC.

Each step is checked, and the report descriptor is written in one `write()`.
A failure before `g_acm_ms` is unloaded changes nothing. After it, the gadget
cannot be taken apart (phase 2: removing the ACM function hangs the unit), so
the app shows what failed, that a restart brings the stock USB back, and
stays on that message until the long hold.

The gadget stays after the app exits. At the next boot it is gone and stock
`g_acm_ms` is back until the app starts again. Before rebinding, the app
logs it once ("USB: macropad gadget set up"), as the computer will see a
re-plug and the USB shell drop.

### Report descriptor

One descriptor, three collections. The wheel's part is Microsoft's
documented radial controller (Generic Desktop, System Multi-Axis Controller,
with a Digitizer Puck holding a button and a relative Dial in tenths of a
degree); the builder checks each byte against Microsoft's "Radial
controller" HID documentation, not this sketch.

| ID  | Collection                                          | Report                                                 |
| --- | --------------------------------------------------- | ------------------------------------------------------ |
| 1   | Keyboard (Generic Desktop 0x06)                     | modifiers (8 bits), reserved byte, 6 key codes         |
| 2   | Consumer Control (Consumer 0x01)                    | one 16-bit usage (0 = none)                            |
| 3   | System Multi-Axis Controller (Generic Desktop 0x0E) | button (1 bit), dial (15 bits, signed, relative, 0.1°) |

`report_length` is the longest report with its ID: 9 bytes.

### The drive

A 2 MB FAT12 disk image, labelled `MACROPAD`, that the computer sees as a
removable drive. The app makes and reads it itself with a Rust FAT library
(such as `fatfs`): no `mkfs` or `mount` on the unit, and the code runs in
host tests.

- **Where:** `/media/scratch/.macropad/drive.img`. `/media/data`, where
  `NEST_APP_DIR` is, has 20 MB for every app together; scratch has about
  150 MB, and `cleanup_scratch` skips dot-names. The image is only the way
  in: what the app uses is its own copy, `macros.json` in `NEST_APP_DIR`.
  A lost image is made again from that copy.
- **Made** when missing, before the gadget is bound: `macros.json` (the
  app's copy, or the example below on a first start), `README.txt` (the
  file's format, in short) and `LAST-LOAD.txt`.
- **Read once the computer lets go:** off the ring loop, every second, the
  app reads the LUN's `file`. Empty means the computer ejected the drive.
  The app then reads `macros.json` from the image and checks it as under
  "Macros". If it is usable, it becomes the app's copy (written whole), and
  the screen says "Macros loaded: 12" (and how many were left off and why).
  If it is not, the app's copy stays as it was and the screen says what is
  wrong. Either way the app writes what it found into `LAST-LOAD.txt` in the
  image, then puts the image back in `file`, so the drive shows on the
  computer again with the answer on it.
- **Unplugged without an eject:** when the UDC has not been `configured` for
  5 s, the app takes the file back itself and reads it the same way. The
  checks guard against a file the computer did not finish writing.
- **Reload on the unit:** an item in Keys' menu. It empties `file` itself;
  if the kernel refuses (the computer prevents removal), the screen says
  "Eject the MACROPAD drive on the computer first". The drive then stays
  away 4 s before it is given back, as it does when the app starts again
  with the gadget up: given back at once, Windows never saw it go and went
  on showing the files it had cached (found on a unit).
- **Edited over SSH instead:** the app keeps the SHA-256 of the last
  `macros.json` it took from the drive. At start, if its copy in
  `NEST_APP_DIR` differs (edited over SSH), it writes that copy into the
  image before the drive is attached, so the drive shows what is in use.
- Anything on the computer can write the drive. Nothing in it is run; it is
  read with the limits under "Macros", and a malformed image is a message,
  never a crash.

### Writing to the computer

- `/dev/hidg0` opened `O_NONBLOCK`, written from a thread of its own with a
  queue: the ring loop never waits on USB. A write that cannot go
  (`EAGAIN`) is retried for 100 ms, then the queue is dropped, the screen
  says so, and a release of everything is sent once it can go again.
- A key press is the press report then the release report. A macro of
  several presses sends each in order with 10 ms between.
- "Connected" is `/sys/class/udc/*/state` reading `configured`, read every
  second off the ring loop. Otherwise the screen shows "Not connected to a
  computer" and nothing is queued: a click then does nothing.
- On leaving, SIGTERM, and on a lost connection: an all-zero report for each
  ID (no keys, no media key, button up).

### Modes and screens

The exit rule holds everywhere: from the ordinary hold (0.7 s) on, the
screen shows `look::exit_arc`; at the long hold (3 s) the app releases
everything and exits with status 0. "Hold to exit" is written on every
screen.

**Pick.** A drum of the three modes, "Keys", "Volume" and "Dial", opened on
the one used last. Turning moves (`input::ListGear`, `Tick`, `End`); a click
opens that mode. The app always opens here, so a boot into the macropad
sends nothing until someone clicks.

**Keys.** A drum (`look::drum`) of the current profile's macros, in file
order, each with its name, and the profile's name small above it. A turn
moves between them and never sends anything; a click sends the one in the
middle, and its name flashes. A hold released before 3 s opens Keys' menu.
With no usable macros the screen says so, and to edit `macros.json` on the
MACROPAD drive.

**Keys' menu.** A drum: the profiles by name (the current one marked), then
**Reload from drive** and **Change mode** (back to Pick). Click chooses; a
hold released before 3 s goes back to Keys. Left untouched for 15 s it
closes back to Keys. With one profile, the menu has only the last two.

**Volume.** A speaker drawing in the middle. One detent clockwise is one
Volume Up (Consumer 0xE9), anticlockwise Volume Down (0xEA); a click is Mute
(0xE2); each shows briefly as an arrow or a crossed speaker. A hold released
before 3 s goes back to Pick. Windows moves 2 % a step, so a whole turn (60
detents) is more than the full range.

**Dial.** A dial drawing that turns with the ring. Each detent is sent as
the wheel turning 6.0° (60 tenths: 60 detents to a turn), as the ring
actually turns; the Surface Dial has 36 detents of 10°, so Windows may feel
quicker. The button is passed through as it is: down when pressed, up when
released, so Windows' own click and press-and-hold (its wheel menu) work.
**There is no hold-for-Pick here**, as Windows needs the hold; Dial is left
by the long hold, to the launcher, and the app opens on Pick next time. At
the long hold the button is released to Windows before the app exits.

Dial is per application by itself: Windows lets programs that support the
wheel (Office's, Edge, Photoshop and others, by Microsoft's and their own
documentation) add their own tools to its menu while they are in front.
Nothing in the app does this; it is Windows'.

### Sleep and the screen

As APPS.md says: off after a while, the first input only wakes it. Off after
60 s untouched in every mode. A waking turn or press is not sent to the
computer.

### Macros

`macros.json`, edited on the MACROPAD drive (see "The drive"). Macros are
in profiles; the first is the one used until another is chosen:

```json
{
  "profiles": [
    {
      "name": "Default",
      "macros": [
        { "name": "Screenshot", "keys": "win+shift+s" },
        { "name": "Play / pause", "media": "play_pause" },
        { "name": "Sign-off", "text": "Thanks,\nErik" }
      ]
    },
    {
      "name": "Teams",
      "macros": [
        { "name": "Mute", "keys": "ctrl+shift+m" },
        { "name": "Camera", "keys": "ctrl+shift+o" },
        { "name": "Raise hand", "keys": "ctrl+shift+k" }
      ]
    }
  ]
}
```

A file with only `"macros": [...]` at the top is one profile, "Default".

- `keys`: modifiers (`ctrl`, `shift`, `alt`, `win`, with `left`/`right`
  forms) and one key by name (`a`-`z`, `0`-`9`, `f1`-`f12`, `enter`, `esc`,
  `tab`, `space`, arrows, `home`, `end`, `pageup`, `pagedown`, `delete`,
  ...), joined by `+`. A list of them (`["ctrl+k", "ctrl+c"]`) sends one
  after another.
- `media`: `play_pause`, `next`, `previous`, `stop`, `mute`, `volume_up`,
  `volume_down`.
- `text`: typed as a US keyboard would; a character it cannot type makes the
  macro unusable (the screen says which).
- Exactly one of the three. At most 16 profiles of at most 64 macros,
  names at most 24 characters, text at most 512, the file at most 64 KB; a
  macro that breaks a rule is left off, a profile left with none is left off,
  and the screen and `LAST-LOAD.txt` count them and say why. Unknown fields
  are ignored, so a later version can add some (such as the programs a
  profile is for). F13 to F24 are past the keyboard report's range
  (`0x65`); sending them would take a new descriptor.

### What it keeps

In `NEST_APP_DIR`, each written whole:

- `macros.json`: the macros in use (above).
- `settings.json`: the last mode and the last profile's name. A missing or
  unreadable file means Keys and the first profile.
- `macros.sha256`: the SHA-256 of the last `macros.json` taken from the
  drive, apart from the settings so that each file has one writer (the
  drive's thread, the screen's); missing means none.

A profile chosen last that is no longer in the file means the first.

### Icon

Drawn for this app: four round keys inside the ring, by
[`examples/icon.rs`](examples/icon.rs) into `pack/icon.png`.

## Phases

### 0. On the unit, read only (Erik's PC, about 10 minutes)

Over SSH, nothing changed:

```sh
uname -a; cat /proc/version
ls -R /lib/modules/$(uname -r) | grep -iE 'composite|usb_f_|g_acm|u_serial|hid'
lsmod; mount | grep configfs; ls /sys/kernel/config /sys/class/udc
cat /sys/class/udc/*/state
cat /etc/init.d/usb-gadget
ls /sys/module/g_acm_ms/parameters 2>/dev/null && cat /sys/module/g_acm_ms/parameters/file
zcat /proc/config.gz 2>/dev/null | grep -E 'MODVERSIONS|USB_CONFIGFS|USB_F_HID|LIBCOMPOSITE'
```

Record what is found in this file, and decide whether the plan holds.

### 1. The module

Build `usb_f_hid.ko`; `insmod` it on the unit by hand and see it accepted
(`dmesg`). Done on 2026-12-13 (above), and built since by
[`module/build.sh`](module/build.sh), which makes the same file.

### 2. The gadget by hand

Over SSH (not the USB shell, which drops), the steps of "The gadget" by
shell; on the PC, check Device Manager shows the COM port, a keyboard, a
HID consumer control device and the wheel. `printf` a keyboard report into
`/dev/hidg0` and see it type. Check unfr0zen still lists the unit, its
terminal opens the shell, and the USB shell is back on the COM port. With a
FAT image as the drive: Explorer shows it; edit a file and Eject; the LUN's
`file` reads empty; put it back and see whether Explorer shows the drive
again by itself. Then `g_acm_ms` back, as the fallback will. Done on
2026-12-13 (above), except the last: going back takes a reboot.

### 3. The app

Pick, Keys with its profiles and menu, Volume, Dial, and the drive; tests first, in the browser simulator (nest-ui's
`sim`, with the HID writer as a fake), then on the unit.

Tried on the spare with a Windows 11 PC on 2026-12-13, the ring pressed
and turned over SSH:

- The first start after a boot set the gadget up; Windows showed COM21,
  the keyboard, the consumer control device, the wheel and the MACROPAD
  drive. A start since (the gadget up) skips the setup.
- Keys: a profile from the drive's `macros.json` sent Caps Lock on and
  off. Its menu chose profiles, and Reload from drive loaded the file
  ("Macros loaded: 9; 1 left off"), with `LAST-LOAD.txt` saying why.
- Volume: three detents up took Windows from 66 % to 72 %, one down to 70 %.
- Dial: turns move the drawn dial and send reports; whether Windows' wheel
  acts on them was not seen (its tool may be set to scroll).
- The long hold leaves (exit 0) and SIGTERM ends it in under 0.5 s, the
  gadget staying up either way.
- The screen went dark after the launcher's 30 s, and the next input only
  woke it, as it should.

Not tried yet: Windows' wheel menu, an eject in Explorer and an unplug
without one (the code paths have host tests), an hour untouched, a power
cut while saving, and a start at boot.

## Constraints

- Static `armv7-unknown-linux-musleabihf`, as APPS.md says; no network.
- Nothing to install on the computer, for any of it.
- This design needs nothing new from `nest-ui`.
- On the unit: SIGTERM ends it within 3 s, exit 0 on leaving, and the
  "Before calling an app done" list in APPS.md.
- Hardware tries run from Erik's PC: a cloud session cannot reach the unit.

## Calls made in writing this (Erik to check)

- Three modes, and the app always opening on Pick (one click more after a
  boot, nothing sent by surprise).
- No hold-for-Pick in Dial; Dial is left by the long hold, back to the
  launcher.
- One detent is 6° of wheel (the ring's real angle), not the Surface Dial's
  10°.
- The gadget set up by the app on its first start after a boot (approach A),
  and left up after it exits.
- The drive: 2 MB FAT12, its image on scratch, the app's own copy of the
  macros in `NEST_APP_DIR`; read after an eject, or after 5 s unplugged;
  the answer written back as `LAST-LOAD.txt`.
- Keys' menu by a short hold: profiles, Reload from drive, Change mode.
- The last profile remembered; the first profile when it is gone.
- `2464:0030` kept, with a higher `bcdDevice`, so unfr0zen and its terminal
  still find the unit.
- Volume: one step per detent, click mutes.
- SSH edits copied into the drive at the next start; US layout for text.
- Off after 60 s untouched; a waking input is not sent.

## Left to the builder

The module layout inside the crate; exact drawings, colours and sizes; the
descriptor's bytes (checked against Microsoft's documentation and with a
HID descriptor parser); the key-name table; the tests, which cover the
state machine with a fake clock and a fake HID writer (every mode, waking,
exit from every screen, release on leaving and on SIGTERM, a disconnected
computer, a full queue), the macro file (missing, malformed, every limit,
profiles and the one-profile form, every key name and every character US
text can type), the drive (made from scratch, read after an eject and after
an unplug, a malformed or half-written image, an SSH edit copied in) and the
descriptor (its length and report IDs); and `tools/macropad/README.md` on building the
module, packing and installing.

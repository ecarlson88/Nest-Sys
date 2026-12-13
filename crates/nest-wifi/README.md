# nest-wifi

Puts a rooted Nest on Wi-Fi from a computer, for a unit whose own screens
can't: a locked unit, or one that has never been set up. It works over the
USB cable, through the root shell unfr0zen puts on the unit's USB serial
port, so it needs no network to begin with.

**State:** tested on a computer against a stand-in shell (`tests/unit.rs`).
Not yet tried on a unit: joining Wi-Fi from a connman file is still an open
question in `tools/launcher/HARDWARE.md`.

## What it needs

- A unit set up by unfr0zen with its **USB console** on (the app's Set up
  page, or `--usb-shell` on its command line). Turn on **SSH** too: the
  launcher is installed over SSH once the unit is on Wi-Fi.
- The unit's display on USB to this computer with a data cable.
- unfr0zen's **Serial console** page closed (one program at a time on the port).

## Use

```sh
cargo run -p nest-wifi -- join "Home Wi-Fi"        # asks for the password
cargo run -p nest-wifi -- status                   # address, saved networks, connman
cargo run -p nest-wifi -- scan                     # networks the unit can see
cargo run -p nest-wifi -- forget                   # removes what join saved
cargo run -p nest-wifi -- ports                    # serial ports; the unit is marked *
```

Options: `--password PASSWORD` (or `NEST_WIFI_PASSWORD`), `--open` for a
network without one, `--hidden` for one that does not announce its name,
`--wait SECONDS` (60), `--restart-connman`, `--port PORT` (`COM5`,
`/dev/ttyACM0`, `/dev/cu.usbmodem1101`) when it can't tell which port is the
unit.

On success it prints the unit's address: the one `install-unit.sh` takes.

### Without this tool

`nest-wifi script "Home Wi-Fi"` prints the same steps as shell lines to paste
into unfr0zen's own **Serial console** page. The password is in them only as
octal escapes, so don't post the output anywhere.

## How it works

1. Writes `/var/lib/connman/nestsys-wifi.config`, a connman provisioning file
   (`Type = wifi`, the name as hex `SSID`, `Security`, `Passphrase`), whole:
   to a temporary name, checked by size, then renamed. Nest's own
   `nest.config` is never touched. Every byte is sent as an octal escape to
   `printf`, so quotes, `$` and backslashes in a name or password are safe.
2. Turns the Wi-Fi radio on (`connmanctl enable wifi`, or the same over
   D-Bus) and asks connman to scan.
3. Waits for `wlan0` to have an address.

Each command runs between markers that `printf` makes, so its output and exit
status are found in what the shell echoes. Typed lines stay under 900
characters (BusyBox's line editor keeps 1024). `status` masks Nest's
passphrases on the unit, so they never cross the cable.

## If it doesn't join

- `nest-wifi status`: is connman running, is the network saved, which tools
  the unit has, and where `/var/lib/connman` lives (if that is a RAM disk, the
  network won't survive a reboot: please report it).
- `nest-wifi scan`: does the unit see the network? Check the exact name.
- `join … --restart-connman`, for a connman that does not notice a new file.
- Reboot the unit (type `reboot` in its USB console). The file stays.
- WPA2 and WPA2/WPA3 mixed networks with a password, and open networks, are
  covered. WPA3-only and enterprise (802.1X) networks are not.

# Building apps for the launcher

How to write an app for the Nest launcher and put it on a unit. Written for
people and coding agents who have not seen this repository. The contract is
read from the launcher's code, and the example was built (with Rust alone, on
Windows), installed and run on a gen 3 by these steps on 2026-12-01; what was
not tried says so.

Start from [`crates/nest-ui/examples/hello.rs`](../../crates/nest-ui/examples/hello.rs):
a whole app in one file, which runs in a browser and on a unit.

## What an app is

A program and a folder:

```text
/media/data/apps/<id>/      the app's folder: settings and data
    app.json                required
    icon.png                optional
/media/scratch/.nest-apps/<id>/bin/...   the programs, installed from a package
/media/scratch/.nest-apps/<program>      the program, put on by hand (install-app.sh)
```

The launcher lists every folder in `/media/data/apps` that holds an
`app.json`. One app runs at a time, as root, and has the whole screen, ring,
click, backlight and piezo until it ends.

### As a package

An app travels as one `.nestapp` file, a gzip-compressed GNU tar (pax
headers are refused):

```text
manifest.json    the format, id, version, and every other file's SHA-256 and mode
manifest.sig     the manifest's signature (optional)
app.json         required
icon.png         optional
bin/<program>    the programs, and any data they need beside them
```

`nest-app pack` writes it. `app.json` in a package has more to say:

```json
{ "id": "hello", "name": "Hello", "version": "1.0.0", "exec": "bin/hello", "devices": ["diamond3"] }
```

- `id`: lower case `a-z`, `0-9` and `-`, 1 to 32 characters, not starting
  with `-`; `nest-launcher` is not one.
- `version`: one to four numbers with dots (`1.2.0`); a missing number is 0.
- `exec`: relative, inside `bin/`. Installed, the program is in
  `/media/scratch/.nest-apps/<id>/`.
- `devices`: optional; the devices the app is for (the launcher runs on
  `diamond3`).
- `summary`: optional; one line on what it does, shown in Get apps.
- `min_launcher`: optional; the oldest launcher version the app runs under.
  An older launcher refuses to install it.
- `source`: written by `nest-app pack`, not by you: the git branch and
  commit it was packed from.
- `kind`: `app` if left out. `launcher` is the launcher's own package, whose
  id is `launcher`; no app may have that id.
- `name` and `args` as below.

### app.json

```json
{ "name": "Hello", "exec": "/media/scratch/.nest-apps/hello", "args": [] }
```

- `name`: shown in the list (the folder's name if left out).
- `exec`: required. In a package, relative inside `bin/` (above); for an
  app put on by hand, an absolute path. **Programs go in
  `/media/scratch/.nest-apps`.** `/media/data` is mounted noexec, so a
  program there does not start; a crash of the launcher also leaves an app
  from elsewhere running.
- `args`: optional, a list of text.

A folder whose `app.json` cannot be used is left off the list, and the
launcher's **Info** page and log say why. If `exec` does not exist, the app
is listed as "Not installed" and cannot be started.

The folder's name is the app's id. Pick one that will not change, in lower
case. `.boot` is taken, as are names that begin with a dot.

### icon.png

Square, at most 512x512, with transparency; 256x256 is plenty. Drawn on
black, about 183 pixels across in the middle of the list. Without one the
list shows the name's initials. **Do not commit other companies' logos to
this repository** (it is public); put them on the unit only. The
exceptions are Spotify's and Q-SYS's icons in `apps/spotify/package/`
and `apps/qsys/package/`.

## What the launcher promises

- Your program starts with its folder as working directory,
  `NEST_APP_DIR` set to that folder, and `args`.
- It is told the launcher's settings in its environment (`nest_ui::env`
  reads them, `nest_ui::clock` turns the zone into local time):

  | Variable          | Value                                              |
  | ----------------- | -------------------------------------------------- |
  | `TZ`              | the time zone's POSIX rule, or `UTC0` when not set |
  | `NEST_TZ_NAME`    | the zone's name (`America/Chicago`), or unset      |
  | `NEST_SCREEN_OFF` | seconds until the screen goes off, or `never`      |
  | `NEST_SOUNDS`     | `on`, or `off` for no ring and click sounds        |

  A change in Settings reaches an app the next time it starts.

- The framebuffer and input devices are free: the launcher has let go of
  them. It keeps the console in graphics mode.
- The unit is awake and on Wi-Fi. At boot Wi-Fi may come up **after** your
  app has started: keep trying, never give up.
- stdout and stderr go to `/tmp/nest-launcher.log`. That is RAM, with no
  limit: log when something changes, never once per retry or frame. Never
  log passwords.
- If the launcher is stopping it sends SIGTERM and waits 3 s, then SIGKILL.

## What your app must do

1. **Leave on a long hold** (3 s), from every screen, including "connecting"
   and error screens. Show `look::exit_arc` while the hold builds, from the
   ordinary hold (0.7 s) on, and say "Hold to exit" somewhere. The launcher
   cannot see the hold while your app has the ring. An app that does not do
   this traps its user.
2. **Exit with status 0** to mean "back to the list". Any other status, or a
   signal, shows "<name> stopped" with the reason.
3. **Handle SIGTERM** (`device::stop_flag()`), and stop within 3 s.
4. **Never block the loop that reads the ring**: network and disk on another
   thread. Give every connection, read and reply a time limit, and everything
   kept from the network a size limit.
5. **Start no other programs that outlive you.** The launcher waits only for
   the one it started.
6. **Keep your files in `NEST_APP_DIR`** and write them whole: to `x.new`,
   `sync_all`, then rename over `x`. A power cut is the normal way to turn
   the unit off. Files with secrets: mode 600. `link::save` in
   `apps/qsys/src/link.rs` does all of it. The volume has 20 MB for
   every app together.

The last app started is started again at boot. If it fails within 10 s of
starting twice in a row, the launcher stays on the list instead.

## What it should do, to feel like the others

- Turn clockwise: forward or up. Lists move one step per two detents
  (`input::ListGear`), levels one per detent. A turn is 60 detents.
- A click acts; a hold (0.7 s) goes back or opens a menu.
- `look` has the colours, the wheel (`drum`), dots, the edge arc and a
  message page (`status`). Inter is the font, in three weights.
- Sounds: `Tick` for a step, `End` against an end, silent on a click.
  Play them with `Tones::from_env()`, silent when the launcher's Sounds is
  off. An alert (a timer's chime) is not one of these: it sounds either
  way.
- **Settings the launcher has are the launcher's.** Brightness, screen off,
  time zone and sounds are the same in every app: follow them, and depart only
  where your app's purpose calls for it (a timer stays lit while it
  counts), saying so in its design rather than adding a setting. Keep
  settings of your own only for what is unique to your app.
- **The screen goes off after a while** (`NEST_SCREEN_OFF`), and the first
  input after only wakes it and does nothing else. Nothing does this for you: `device::Backlight`
  sets the level, and it fades over about 2 s, so do not draw something new
  as it goes. `apps/qsys` is the example; `hello` leaves it on.
- Draw only when something changed. A whole frame takes about 10 ms to draw
  and 24 ms to show (about 29 a second at most).

## The unit

- i.MX6 SoloX, one ARMv7 core (hard float, NEON), 500 MB of memory of which
  about 240 MB is free. Linux 4.1.
- The face is a 480x480 circle. `Canvas` is upright; `device::Framebuffer`
  turns it for the panel. Only the circle shows: call `mask_round`.
- **Build static** for `armv7-unknown-linux-musleabihf`. Do not depend on the
  unit's libraries. There is no Python, Lua, Perl or Node on it; a shell
  script works as `exec`, but has no way to draw.
- There is a `curl` and an `openssl`, as old as the firmware, and a handful
  of CA certificates. For TLS bring your own, in the program (not tried).
- The shell is dash, the tools toybox 0.8.5, with surprises: **`mkdir`
  succeeds on a folder that exists**, `which` says nothing for what is not
  there. No scp and no sftp.
- **The kernel has no IP multicast.** Joining a group works but tells the
  network nothing, so most access points then forward none of it. mDNS does
  arrive (its group is forwarded anyway). For any other group send the IGMP
  reports yourself: `apps/qsys/src/qrc/discover.rs` does.
- The clock is right only once nestlocal has set it over the network, some
  seconds after Wi-Fi is up; before that it can be 1969 or 2000. Measure time
  with `Instant`; for the time of day, `nest_ui::clock::is_set` says whether
  it can be trusted yet.
- No light or presence sensors: they are silent without the wall base.
- Anything on the network can be hostile: limit sizes, and test with
  malformed data.

## Building

Rust, with the ARM target:

```sh
rustup target add armv7-unknown-linux-musleabihf
```

A new app in this repository is a folder `apps/<id>/` holding its crate
(add it to `members` in `Cargo.toml`), depending on
`nest-ui = { path = "../../crates/nest-ui" }`; "Where apps live" below has
the rest. From another repository, depend on it by git:

```toml
nest-ui = { git = "https://github.com/ecarlson88/Nest-Sys", branch = "main" }
```

(Not tried.) The program can also be in any other language that builds to a
static ARMv7 binary and draws to `/dev/fb0` itself.

**In a browser first.** Keeping the app's state machine free of the display,
ring and clock, as `hello` does, lets the simulator drive it, and tests too
where one is worth having (they are optional; the unit is where an app is
checked):

```sh
cargo test -p nest-ui --example hello
cargo run -p nest-ui --example hello     # then http://127.0.0.1:8480
```

The mouse wheel turns the ring (two notches a list step), a click or Space
is the click.

**For the unit**, with cargo-zigbuild where there is one (Linux, macOS; not
tried for an app yet):

```sh
cargo zigbuild --release --target armv7-unknown-linux-musleabihf -p nest-ui --example hello
```

or with nothing but Rust (as on Windows, in Git Bash), if the app is all
Rust:

```sh
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
cargo build --release --target armv7-unknown-linux-musleabihf -p nest-ui --example hello
```

The program is
`target/armv7-unknown-linux-musleabihf/release/examples/hello` (for a crate's
own program, without `examples/`). Use `--profile thermostat` for a smaller
one.

Tests can run on the unit too, when one is in doubt there: build them with
`cargo test --no-run`, send one with `ssh ... "cat > FILE"`, and run it
there.

## Putting it on a unit

The unit needs the launcher (`crates/launcher/install-unit.sh`, see
[BOOT.md](BOOT.md)) and SSH. `nest-app` (`cargo run -p launcher --bin
nest-app --`) packs and installs over `ssh` as root; `NEST_SSH` names the ssh
program and `SSH_OPTS` gives it options:

```sh
export SSH_OPTS="-i $HOME/.ssh/unfr0zen -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"
unit=192.0.2.10        # the unit's address

nest-app pack path/to/hello --program target/armv7-unknown-linux-musleabihf/release/examples/hello
nest-app install $unit hello-1.0.0.nestapp
nest-app list $unit
nest-app remove $unit hello                    # --keep-data keeps its settings
```

`path/to/hello` holds `app.json`, and `icon.png` if there is one. The file is
checked here before connecting, and one login installs it. `pack` records the
git branch and commit in the package's `app.json`, and refuses to pack while
tracked files have changes unless given `--dirty` (the commit is then marked
`+dirty`).

**Publishing**, for Get apps ([CATALOG.md](CATALOG.md)): CI publishes an app
on merge to `main`, as a beta with the run number as its fourth version number
(`0.2.0` becomes `0.2.0.57`, and so does `0.2`); see
[AUTOPUBLISH.md](AUTOPUBLISH.md). To promote an app to the stable channel, set
`"channel": "stable"` in its `app.json` with a newer version of at most three
numbers, and merge. Units show betas only
with Beta apps on in Settings.

By hand, for when CI is down, needs Erik's key file and the GitHub CLI (`gh`,
logged in; `NEST_GH` names another program); `--sign -` reads the key from
stdin instead. `catalog` and `prune` read only a catalog signed by a key built
into the launcher, or by the `--trust` key (a public key file):

```sh
nest-app pack path/to/hello --sign KEYFILE --build 57   # hello-0.2.0.57.nestapp
nest-app publish hello-0.2.0.57.nestapp --sign KEYFILE                   # beta
nest-app publish hello-0.2.0.nestapp --sign KEYFILE --channel stable
nest-app unpublish hello --sign KEYFILE [--channel beta|stable]  # both when left out
nest-app catalog [--trust KEY.pub]                       # what is published
nest-app prune [--keep 3] [--trust KEY.pub]  # delete betas no entry names, but the newest 3 of each app
nest-app meta path/to/hello  # id, version, channel, program, check (what CI reads)
```

Everything is in the GitHub release `apps`: the packages, `catalog.json` and
its signature `catalog.sig`. `publish` refuses a package not signed by the
key, or not newer than the one published on that channel; it uploads the
package first and the catalog after. The first publish makes the release. A
package taken out or replaced stays among the release's files: a beta until
`prune` or removal by hand, a stable until removal by hand (a unit's kept
catalog may still name it).

**Signing.** A signed package (`pack ... --sign KEYFILE`) installs only where
its public key is trusted: built into the launcher (`TRUSTED` in
`crates/launcher/src/package/keys.rs`, which holds Erik's key) or given to
the unit's `nest-launcher install` with `--trust PUBKEYFILE`. `nest-app
install` passes no `--trust`, so a package signed by any other key is
refused on the unit; pack unsigned unless you hold Erik's key file. A new
key is made with `nest-app keygen KEYFILE`. Keep key files private.

By design, and not yet tried on a unit:

- The list shows the app within about a second, and the launcher is not
  restarted.
- An app that is running is not stopped: it goes on as it was, and the next
  start is the new version. `install` says `(was 1.0.0)` when it replaces one.
- Settings in the app's folder are kept by an install. `remove --keep-data`
  keeps them for the next install of the same id; without it they go.
- After a failure or a power cut the unit has the old version or the new one,
  never half.
- Install and remove only while nobody restarts or stops the launcher. The
  init script takes any running `nest-launcher`, an install or a remove
  included, for the launcher: a restart then may end it, or record it as the
  launcher. An install or remove cut off that way is finished or undone the
  next time one runs (or the launcher starts); run it again.

### The old way

`install-app.sh` still works, for an app put on by hand (no package, no
version). It needs the launcher restarted to list a new app. Keep `app.json`,
and `icon.png` if it has one, in a folder named as the app's id:

```sh
export SSH_OPTS="-i $HOME/.ssh/unfr0zen -o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa"
unit=192.0.2.10        # the unit's address
on() { ssh $SSH_OPTS "root@$unit" "$@"; }

# 1. Program, app.json and icon: copied, checked, then moved into place.
#    Nothing else on the unit is touched, and nothing restarted.
sh crates/launcher/install-app.sh $unit path/to/hello target/armv7-unknown-linux-musleabihf/release/examples/hello

# 2. A NEW app only: the launcher reads the list as it starts. This ends the
#    app that is open, and starts the last one used again. So look first, and
#    ask whoever is using it:
on 'ls -l /proc/[0-9]*/exe 2>/dev/null | grep "/.nest-apps/" | grep -v nest-launcher || echo none'
on /etc/init.d/nest-launcher restart
```

- **A new version of a program needs no restart:** it is used the next time
  the app is started. One that is running goes on as it was.
- Settings and an icon already on the unit are kept; `app.json` is replaced.
- It refuses a program that another app's `app.json` names.
- Every SSH login takes about 10 s (the unit looks up the computer's name):
  give it 20 s before deciding the unit is gone.
- The log: `on tail -n 40 /tmp/nest-launcher.log` (the one before it, from
  the last launcher start, is `.log.old`).
- An app put on this way is taken off by hand:
  `on rm -r /media/data/apps/hello`, its program, and a launcher restart.
  **Write such paths out in full: `rm -r` with a variable that is empty has
  the whole volume, settings and Wi-Fi included.** `nest-app remove` takes it
  off too: its folder, and its program when that is named as the app's id
  (`/media/scratch/.nest-apps/<id>`); a program with another name stays.
- To move it over to a package, `nest-app install` a package of the same id.
  It takes over the program at `/media/scratch/.nest-apps/<id>` that the
  app's `app.json` names, and keeps its settings; a program with another name
  stays, to remove by hand. A package whose id is the name of another app's
  program is refused.
- To run one by hand over SSH, without the launcher in the way (not tried):
  `monit unmonitor nest-launcher`, `/etc/init.d/nest-launcher stop`, then
  `NEST_APP_DIR=/media/data/apps/hello /media/scratch/.nest-apps/hello`;
  after, `/etc/init.d/nest-launcher start` and `monit monitor nest-launcher`.

### Pressing the ring from SSH

To try **your own app, which controls nothing real**, with nobody at the
unit. The presses go to whatever app is open, and are real: sent while Q-SYS
was connected, they changed the design (a hold presses a momentary button
rather than leaving). So check first that the app open is yours; to leave
another, with its user's word, `kill -TERM` it. `event3` is the click and
`event2` the ring on a gen 3 (`cat /proc/bus/input/devices` lists them):

```sh
on '
z="\000\000\000\000\000\000\000\000"
[ -n "$(pidof hello)" ] || exit 1
key() { printf "$z\001\000\034\000\00$1\000\000\000$z\000\000\000\000\000\000\000\000" > /dev/input/event3; }
key 1; sleep 4; key 0        # a long hold; "sleep 0.2" for a click
'
```

## Working on one unit with others

Several people or agents may share a unit. There is one screen, and one
launcher.

- Touch only your own app's folder and program. Never another app's, the
  launcher's, `/etc`, monit's rules or nestlocal.
- **Never restart the launcher or reboot while an app is open** without
  asking the person using it: step 1 above, every time, right before.
- Put test files in a folder of your own,
  `/media/scratch/.nest-test-<id>`, and remove it by its full name.
- Only one program at a time can have the USB console.
- Do not start nlclient, and do not edit `/etc/init.d/nestlabs` or
  `/etc/monit.d/nlclient.monitrc`: with Nest's own rule back and nlclient
  not running, monit can **factory reset** the unit (BOOT.md).
- There is also a thermostat in use in a house. Be sure which unit an address
  is before doing anything: the hostname (`uname -n`) is its serial number;
  ask Erik which is the spare.
- The repository: branches and pull requests as `AGENTS.md` says. Pushing is
  Erik's to say. Never commit device logs, dumps, keys, addresses, or Nest's
  own scripts.

## Before calling an app done

- [ ] Long hold exits from every screen, with the arc, on the unit.
- [ ] Exits 0 on quit; SIGTERM ends it within 3 s.
- [ ] With the network unplugged, the far end gone, slow, and answering
      rubbish: no freeze, no exit, and it recovers by itself.
- [ ] Started at boot, before Wi-Fi is up.
- [ ] An hour untouched: the log has not grown, and memory has not.
- [ ] First touch after the screen is off only wakes it.
- [ ] Power pulled while it saves: starts again, with the old or new settings.
- [ ] No secret in the log, in `ps`, or in a file others can read.
- [ ] CI passes: fmt, clippy, and any tests it has; `pre-commit run` on
      the files changed.
- [ ] An app for another company's product: that company and its trademark
      are named in "Disclaimers" in the repository's README, in the pull
      request that adds the app.

## Where apps live

Every app is on `main`, in a folder of its own:

```text
crates/launcher, crates/nest-ui, tools/launcher    shared
apps/<id>/                 one folder per app, named after its id
    Cargo.toml, src/, tests/    its crate; an app of several crates
                                keeps each in a subfolder
    package/                    app.json and icon.png, for nest-app pack
    README.md                   what it is and how to use it; DESIGN.md
                                and PLAN.md beside it when there are some
```

- **Work happens on short-lived branches**, one pull request each, rebased
  on `main` and squash-merged (`AGENTS.md`). There are no long-lived app
  branches.
- **An app joins `main` once it builds and CI passes**, not
  once it is finished. Its README and the status table in the repository's
  README say how far along it is.
- **A change to shared code** (`crates/launcher`, `crates/nest-ui`) goes
  with the changes it needs in every app, in the same pull request, so CI
  builds and tests them together.
- **An app's pull request touches its own folder**, `Cargo.toml` and
  `Cargo.lock` for its crate, and the repository's README: the app's row in
  the status table, and its maker in "Disclaimers". A conflict in
  `Cargo.lock`: take either side and run `cargo check`.
- **An app not started yet** is an issue titled `app: ...`, with its notes,
  until its first code lands.

#!/bin/sh
# Installs the launcher on a rooted unit over SSH (unfr0zen with SSH), and
# makes the unit boot into it in place of nlclient (tools/launcher/BOOT.md).
# The program, from build-unit.sh, goes to /media/scratch/.nest-apps. It
# checks first, and copies nothing if the unit's boot files are not what it
# expects. It starts nothing: reboot the unit after. Apps are put on it with
# install-app.sh, and are left alone here.
#
#     sh crates/launcher/install-unit.sh UNIT_ADDRESS
#
# SSH_OPTS adds options for ssh (the gen 3's OpenSSH 6.0 needs some on a newer
# computer: "-o HostKeyAlgorithms=+ssh-rsa -o PubkeyAcceptedAlgorithms=+ssh-rsa").
# NEST_UNIT_ROOT and NEST_BUILD are the tests'.
set -eu
[ $# -eq 1 ] || {
    echo "usage: $0 UNIT_ADDRESS" >&2
    exit 2
}
unit=$1
crate=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
build=${NEST_BUILD:-$crate/../../build}
root=${NEST_UNIT_ROOT:-}
bin=$root/media/scratch/.nest-apps
apps=$root/media/data/apps
stage=$root/tmp/nest-boot
[ -f "$build/nest-launcher-armv7" ] || {
    echo "$build/nest-launcher-armv7 is missing: run crates/launcher/build-unit.sh first" >&2
    exit 1
}
# SSH_OPTS splits into options; the command is meant to expand here.
# shellcheck disable=SC2086,SC2029
on_unit() { ssh ${SSH_OPTS:-} "root@$unit" "$@"; }

# put LOCAL REMOTE: copies it, and makes sure it arrived whole.
put() {
    on_unit "cat >'$2'" <"$1"
    want=$(md5sum <"$1" | cut -d' ' -f1)
    got=$(on_unit "md5sum <'$2'" </dev/null | cut -d' ' -f1)
    if [ "$want" != "$got" ]; then
        echo "$1 did not arrive whole; nothing installed" >&2
        exit 1
    fi
}

on_unit "mkdir -p '$stage'" </dev/null
for f in boot-unit.sh nest-launcher.init nlclient.monitrc; do
    put "$crate/rootfs/$f" "$stage/$f"
done
on_unit "sh '$stage/boot-unit.sh' check '$root'" </dev/null

on_unit "mkdir -p '$bin' '$apps'" </dev/null
put "$build/nest-launcher-armv7" "$bin/nest-launcher.new"
on_unit "chmod 755 '$bin/nest-launcher.new' && sync && mv '$bin/nest-launcher.new' '$bin/nest-launcher' && sync" </dev/null
on_unit "sh '$stage/boot-unit.sh' install '$root'" </dev/null
echo "Installed on $unit. Reboot it now: until then neither"
echo "nlclient nor the launcher is watched over."
echo "To put the thermostat back: sh crates/launcher/uninstall-unit.sh $unit"

#!/bin/sh
# Puts a unit's boot back to the thermostat (undoes install-unit.sh's boot
# edits). The programs, apps and settings stay. Reboot the unit after.
#
#     sh crates/launcher/uninstall-unit.sh UNIT_ADDRESS
#
# SSH_OPTS adds options for ssh. NEST_UNIT_ROOT is the tests'.
set -eu
[ $# -eq 1 ] || {
    echo "usage: $0 UNIT_ADDRESS" >&2
    exit 2
}
unit=$1
crate=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=${NEST_UNIT_ROOT:-}
stage=$root/tmp/nest-boot
# SSH_OPTS splits into options; the command is meant to expand here.
# shellcheck disable=SC2086,SC2029
on_unit() { ssh ${SSH_OPTS:-} "root@$unit" "$@"; }

on_unit "mkdir -p '$stage'" </dev/null
for f in boot-unit.sh nest-launcher.init nlclient.monitrc; do
    on_unit "cat >'$stage/$f'" <"$crate/rootfs/$f"
done
on_unit "sh '$stage/boot-unit.sh' uninstall '$root'" </dev/null
echo "$unit boots to the thermostat again: reboot it."

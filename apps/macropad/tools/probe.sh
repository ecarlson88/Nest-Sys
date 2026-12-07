#!/bin/sh
# Reads what a rooted unit has for a USB gadget, over SSH, for the
# macropad's phase 0 (apps/macropad/PROBE.md). It changes nothing on the
# unit: it only reads, and copies files back. What it finds goes to
# build/macropad-probe/, replacing an earlier run's.
#
#     sh apps/macropad/tools/probe.sh UNIT_ADDRESS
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
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
build=${NEST_BUILD:-$here/../../../build}
root=${NEST_UNIT_ROOT:-}
out=$build/macropad-probe
# SSH_OPTS splits into options; the command is meant to expand here.
# shellcheck disable=SC2086,SC2029
on_unit() { ssh ${SSH_OPTS:-} "root@$unit" "$@"; }

on_unit true </dev/null || {
    echo "cannot reach root@$unit over ssh; nothing written" >&2
    exit 1
}
rm -rf "$out.new"
mkdir -p "$out.new"
fail() {
    rm -rf "$out.new"
    echo "$1; nothing written" >&2
    exit 1
}
# lost STATUS: ends the run if ssh failed (255), so a dropped connection is
# never written down as something the unit lacks.
lost() { [ "$1" -ne 255 ] || fail "the unit stopped answering"; }

# Runs on the unit. Each section prints its title, then what it read, or
# "missing" when it read nothing. Only reads: nothing here may write.
# shellcheck disable=SC2016
on_unit "R='$root' sh -s" >"$out.new/report.txt" <<'END' || fail "the unit stopped answering"
section() {
    echo "== $1 =="
    o=$($2 2>/dev/null) || :
    if [ -n "$o" ]; then printf '%s\n' "$o"; else echo missing; fi
}
strip() { sed "s|^$R/|/|"; }
rel=$(cat "$R/proc/sys/kernel/osrelease" 2>/dev/null) || rel=unknown
kernel() { cat "$R/proc/sys/kernel/osrelease" "$R/proc/version"; }
firmware() {
    for f in "$R"/etc/*version* "$R"/etc/*release*; do
        [ -f "$f" ] && echo "${f#"$R"}: $(cat "$f")"
    done
}
config() {
    zcat "$R/proc/config.gz" |
        grep -E 'MODVERSIONS|CONFIGFS|F_HID|LIBCOMPOSITE|USB_GADGET|USB_G_|USB_CHIPIDEA'
}
on_disk() {
    find "$R/lib/modules/$rel" | grep -E 'composite|usb_f_|g_acm|u_serial|hid|mass' | strip
}
loaded() { cat "$R/proc/modules"; }
configfs() {
    grep configfs "$R/proc/mounts" && ls "$R/sys/kernel/config/usb_gadget"
}
udc() {
    for d in "$R"/sys/class/udc/*/; do
        [ -d "$d" ] && echo "$(basename "$d"): $(cat "$d/state")"
    done
}
gadget_script() { cat "$R/etc/init.d/usb-gadget"; }
gadget_callers() { grep -l usb-gadget "$R"/etc/init.d/* "$R/etc/inittab" | strip; }
parameters() {
    for f in "$R"/sys/module/g_acm_ms/parameters/*; do
        [ -f "$f" ] && echo "$(basename "$f")=$(cat "$f")"
    done
}
shell() {
    grep ttyGS "$R/etc/inittab"
    ls "$R"/dev/ttyGS* | strip
}
tools() {
    for t in insmod rmmod modprobe modinfo; do
        echo "$t: $(command -v "$t" || echo none)"
    done
}
space() { df -k "$R/media/scratch" "$R/media/data"; }
messages() { dmesg | grep -iE 'gadget|udc|ci_hdrc|acm|mass_storage|hid'; }
crcs() {
    n=$(grep -c __crc_ "$R/proc/kallsyms") && echo "$n, in kernel-crcs.txt"
}
section kernel kernel
section firmware firmware
section 'kernel config' config
section 'modules on the unit' on_disk
section 'modules loaded' loaded
section configfs configfs
section udc udc
section 'usb-gadget script' gadget_script
section 'usb-gadget callers' gadget_callers
section 'g_acm_ms parameters' parameters
section 'usb shell' shell
section 'module tools' tools
section space space
section dmesg messages
section 'kernel crcs' crcs
END

on_unit "grep __crc_ '$root/proc/kallsyms' || :" </dev/null >"$out.new/kernel-crcs.txt" ||
    fail "the unit stopped answering"

# The modules phase 1 builds against, copied back and checked whole.
release=$(on_unit "cat '$root/proc/sys/kernel/osrelease'" </dev/null) || lost $?
[ -n "$release" ] || fail "could not read the unit's kernel release"
mkdir "$out.new/modules"
echo "== modules copied ==" >>"$out.new/report.txt"
for m in libcomposite usb_f_acm u_serial usb_f_mass_storage; do
    copy=$out.new/modules/$m.ko
    path=$(on_unit "find '$root/lib/modules/$release' -name '$m.ko' 2>/dev/null | head -n 1" </dev/null) || lost $?
    if [ -z "$path" ]; then
        echo "$m: not on the unit"
        continue
    fi
    on_unit "cat '$path'" </dev/null >"$copy" || lost $?
    want=$(on_unit "md5sum <'$path'" </dev/null) || lost $?
    want=${want%% *}
    got=$(md5sum <"$copy" | cut -d' ' -f1)
    if [ -z "$want" ] || [ "$want" != "$got" ]; then
        rm -f "$copy"
        echo "$m: did not arrive whole"
        continue
    fi
    echo "$m: copied, $(grep -a -o 'vermagic=[^[:cntrl:]]*' "$copy" | head -n 1)"
done >>"$out.new/report.txt"

# The gadget's serial number, taken out wherever it shows, whatever it is called.
serial=$(on_unit "cat '$root/sys/module/g_acm_ms/parameters/iSerialNumber' 2>/dev/null" </dev/null) || lost $?
[ "${#serial}" -ge 4 ] || serial=

# literal TEXT: TEXT, escaped for a sed regular expression.
literal() { printf '%s' "$1" | sed 's/[][\.*^$|/+?(){}]/\\&/g'; }

# redact FILE: takes serial numbers, MAC addresses and the unit's address out,
# so the report can be pasted where others read it. The address is taken out
# only as a whole name, so "nest" leaves "nestlabs" alone.
redact() {
    names='i?[Ss]erial(_?[Nn]umber|_?[Nn]o)?|SERIAL(_?NUMBER|_?NO)?'
    sed -E \
        -e "s/(^|[^A-Za-z0-9_])($names)([=:][[:space:]]*)(\\\\?[\"']?)[^[:space:]\"'\\\\]+/\\1\\2\\5\\6<removed>/g" \
        -e 's/([0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}/<mac removed>/g' \
        -e "s/(^|[^A-Za-z0-9.-])$(literal "$unit")([^A-Za-z0-9.-]|\$)/\\1<unit address>\\2/g" \
        ${serial:+-e "s/$(literal "$serial")/<removed>/g"} \
        "$1" >"$1.redacted"
    echo "Serial numbers, MAC addresses and the unit's address were taken out." >>"$1.redacted"
    mv "$1.redacted" "$1"
}
redact "$out.new/report.txt"

rm -rf "$out"
mv "$out.new" "$out"
echo "wrote $out/report.txt"

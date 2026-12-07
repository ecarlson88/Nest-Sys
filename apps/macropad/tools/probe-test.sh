#!/bin/sh
# probe.sh's tests, with an ssh that runs its command here and folders
# standing in for the unit:
#
#     dash apps/macropad/tools/probe-test.sh
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/../../../crates/launcher/tests/boot/lib.sh"
probe=$here/probe.sh
top=$(mktemp -d) || exit 2
trap 'rm -rf "$top"' EXIT
mkdir "$top/bin"
# Fails, or cuts a copy short, when told to, as a bad connection might.
cat >"$top/bin/ssh" <<'END'
#!/bin/sh
[ -z "${NEST_FAKE_SSH_FAIL:-}" ] || exit 255
if [ -n "${NEST_FAKE_SSH_DROP_AFTER:-}" ]; then
    calls=$(($(cat "$NEST_FAKE_SSH_CALLS" 2>/dev/null || echo 0) + 1))
    echo "$calls" >"$NEST_FAKE_SSH_CALLS"
    [ "$calls" -le "$NEST_FAKE_SSH_DROP_AFTER" ] || exit 255
fi
for last in "$@"; do :; done
if [ -n "${NEST_FAKE_SSH_CUT:-}" ]; then
    case $last in *cat*"$NEST_FAKE_SSH_CUT"*) dash -c "$last" | head -c 3; exit ;; esac
fi
exec dash -c "$last"
END
printf '%s\n' '#!/bin/sh' 'echo "[    1.0] g_ether gadget: HOST MAC 18:b4:30:aa:bb:cc" "[    2.0] gadget: unit at 10.9.8.7 host nest" "[    3.0] gadget: unit SERIAL0123456789 ready"' >"$top/bin/dmesg"
chmod 755 "$top/bin/ssh" "$top/bin/dmesg"
PATH=$top/bin:$PATH
export PATH

# full: a unit with everything the probe looks for.
full=$top/full
mods=$full/lib/modules/4.1.15-test/kernel/drivers/usb/gadget
mkdir -p "$full/proc/sys/kernel" "$mods" "$full/sys/class/udc/ci_hdrc.0" \
    "$full/sys/module/g_acm_ms/parameters" "$full/etc/init.d" "$full/sys/kernel/config/usb_gadget"
echo 4.1.15-test >"$full/proc/sys/kernel/osrelease"
echo 'Linux version 4.1.15-test (builder@host) #1' >"$full/proc/version"
echo 'g_acm_ms 16384 0 - Live 0x00000000' >"$full/proc/modules"
echo 'configfs /sys/kernel/config configfs rw 0 0' >"$full/proc/mounts"
printf '%s\n' 'CONFIG_MODVERSIONS=y' '# CONFIG_USB_CONFIGFS_F_HID is not set' | gzip >"$full/proc/config.gz"
printf '%s\n' '1a2b3c4d A __crc_usb_ep_autoconfig' '5e6f7a8b A __crc_config_ep_by_speed' \
    'c0008000 T stext' >"$full/proc/kallsyms"
for m in libcomposite usb_f_acm u_serial usb_f_mass_storage; do
    printf 'ELF\0%s\0vermagic=4.1.15 test\0end\n' "$m" >"$mods/$m.ko"
done
echo configured >"$full/sys/class/udc/ci_hdrc.0/state"
echo /dev/x >"$full/sys/module/g_acm_ms/parameters/file"
echo SERIAL0123456789 >"$full/sys/module/g_acm_ms/parameters/iSerialNumber"
printf '%s\n' '#!/bin/sh' 'USB_GADGET_MOD=g_acm_ms' 'ARGS="file=/dev/x serial=SERIAL0123456789"' \
    'SN1="iSerialNumber=\"QUOTED0123456789\""' "SN2='serial_number=UNDER0123456789'" \
    '# from the nestlabs scripts' >"$full/etc/init.d/usb-gadget"
echo 'ttyGS0::respawn:/sbin/getty -L ttyGS0 115200 vt100' >"$full/etc/inittab"

# bare: a unit with almost nothing.
bare=$top/bare
mkdir -p "$bare/proc/sys/kernel"
echo 4.1.15-test >"$bare/proc/sys/kernel/osrelease"

sums() { (cd "$1" && find . -type f | sort | xargs md5sum); }

# run NAME ROOT [ADDRESS]: probes ROOT into $top/out-NAME; status in $status.
run() {
    NEST_UNIT_ROOT=$2 NEST_BUILD=$top/out-$1 sh "$probe" "${3:-unit.test}" >"$top/log-$1" 2>&1
    status=$?
}
# after FILE TITLE: the line after "== TITLE ==" in FILE.
after() { sed -n "/^== $2 ==\$/{n;p;q;}" "$1"; }

before=$(sums "$full")
run full "$full" 10.9.8.7
is 'full: exit status' "$status" 0
report=$top/out-full/macropad-probe/report.txt
ok 'full: report written' [ -f "$report" ]
is 'full: kernel section' "$(after "$report" kernel)" 4.1.15-test
ok 'full: kernel config read' grep -qx 'CONFIG_MODVERSIONS=y' "$report"
ok 'full: udc state read' grep -q 'ci_hdrc.0: configured' "$report"
ok 'full: usb-gadget script read' grep -qx 'USB_GADGET_MOD=g_acm_ms' "$report"
ok 'full: ttyGS0 line read' grep -q 'ttyGS0::respawn' "$report"
ok 'full: g_acm_ms parameter read' grep -qx 'file=/dev/x' "$report"
ok 'full: loaded modules read' grep -q '^g_acm_ms ' "$report"
ok 'full: modules on the unit listed' grep -q 'libcomposite.ko' "$report"
crcs=$top/out-full/macropad-probe/kernel-crcs.txt
is 'full: kernel crcs kept apart' "$(grep -c __crc_ "$crcs")" 2
is 'full: only crcs in kernel-crcs.txt' "$(wc -l <"$crcs" | tr -d ' ')" 2
no 'full: crcs left out of the report' grep -q __crc_usb_ep_autoconfig "$report"
ok 'full: the unit is unchanged' [ "$(sums "$full")" = "$before" ]

no 'full: serial number taken out' grep -q SERIAL0123456789 "$report"
no 'full: mac address taken out' grep -q 18:b4:30:aa:bb:cc "$report"
no 'full: unit address taken out' grep -q 10.9.8.7 "$report"
no 'full: quoted serial taken out' grep -q QUOTED0123456789 "$report"
no 'full: serial_number taken out' grep -q UNDER0123456789 "$report"
ok 'full: serial parameter still named' grep -q '^iSerialNumber=' "$report"
ok 'full: says what was taken out' grep -q 'were taken out' "$report"
ok 'full: dmesg read' grep -q 'g_ether gadget' "$report"
copied=$top/out-full/macropad-probe/modules
for m in libcomposite usb_f_acm u_serial usb_f_mass_storage; do
    ok "full: $m copied whole" cmp "$mods/$m.ko" "$copied/$m.ko"
done
ok 'full: vermagic reported' grep -qx 'libcomposite: copied, vermagic=4.1.15 test' "$report"

mv "$mods/usb_f_mass_storage.ko" "$top/kept.ko"
run no-mass "$full"
is 'no mass storage module: exit status' "$status" 0
ok 'no mass storage module: said so' grep -qx 'usb_f_mass_storage: not on the unit' \
    "$top/out-no-mass/macropad-probe/report.txt"
mv "$top/kept.ko" "$mods/usb_f_mass_storage.ko"

NEST_FAKE_SSH_CUT=u_serial run cut "$full"
no 'cut short: no partial copy kept' [ -e "$top/out-cut/macropad-probe/modules/u_serial.ko" ]
ok 'cut short: said so' grep -qx 'u_serial: did not arrive whole' "$top/out-cut/macropad-probe/report.txt"
ok 'cut short: others still copied' cmp "$mods/usb_f_acm.ko" "$top/out-cut/macropad-probe/modules/usb_f_acm.ko"

for n in 3 4 5 6; do
    rm -f "$top/calls"
    NEST_FAKE_SSH_DROP_AFTER=$n NEST_FAKE_SSH_CALLS=$top/calls run drop-$n "$full"
    is "dropped after $n calls: exit status" "$status" 1
    no "dropped after $n calls: no report" [ -e "$top/out-drop-$n/macropad-probe/report.txt" ]
done

run hostname "$full" nest
report=$top/out-hostname/macropad-probe/report.txt
ok 'hostname: words containing it kept' grep -q 'nestlabs scripts' "$report"
no 'hostname: the name itself taken out' grep -q 'host nest' "$report"

run full-again "$full"
mkdir -p "$top/out-full-again/macropad-probe/old"
run full-again "$full"
no 'a second run replaces the first' [ -e "$top/out-full-again/macropad-probe/old" ]

run bare "$bare"
is 'bare: exit status' "$status" 0
report=$top/out-bare/macropad-probe/report.txt
is 'bare: kernel config missing' "$(after "$report" 'kernel config')" missing
is 'bare: g_acm_ms parameters missing' "$(after "$report" 'g_acm_ms parameters')" missing
is 'bare: udc missing' "$(after "$report" udc)" missing

NEST_FAKE_SSH_FAIL=1 run unreachable "$full"
is 'unreachable: exit status' "$status" 1
no 'unreachable: no report' [ -e "$top/out-unreachable/macropad-probe/report.txt" ]
ok 'unreachable: says so' grep -q 'cannot reach' "$top/log-unreachable"

sh "$probe" >/dev/null 2>&1
is 'no address: exit status' "$?" 2

done_testing

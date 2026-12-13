#!/bin/sh
# Builds usb_f_hid.ko, the USB HID gadget function the macropad needs, for the
# gen 3's 4.1.15 kernel: OUT/usb_f_hid.ko from Nest's published kernel source
# (nest-learning-thermostat/RELEASE/linux-imx-4.1.15, default 6.1, the newest
# published), configured as Nest's release builds are (diamond3_defconfig and
# diamond3_release_fragment). The stock kernel has the source (f_hid.c) but
# leaves the module out.
#
# The kernel checks the CRC of every symbol a module uses. They come from
# genksyms over the sources that export them, so no kernel is built (the whole
# 4.1 tree does not build with gcc 9 or later). Given a folder of a unit's own
# modules (the probe's build/macropad-probe/modules, or all of the unit's), each
# CRC they know is checked against them, and the build fails on a difference.
#
# Needs git, make, bc, a host gcc and arm-none-eabi-gcc (Debian and Ubuntu:
# build-essential bc gcc-arm-none-eabi), and kmod's modprobe for the check.
#
#     apps/macropad/module/build.sh OUT [UNIT_MODULES]
#
# NEST_KERNEL_RELEASE picks the source release; NEST_KERNEL_TREE reuses a clone
# of it (configured and prepared in place) instead of cloning to a temporary
# folder.
set -eu

[ $# -ge 1 ] && [ $# -le 2 ] || {
    echo "usage: $0 OUT [UNIT_MODULES]" >&2
    exit 2
}
mkdir -p "$1"
out=$(CDPATH='' cd -- "$1" && pwd)
unit_modules=
if [ $# -eq 2 ]; then
    unit_modules=$(CDPATH='' cd -- "$2" && pwd)
fi
release=${NEST_KERNEL_RELEASE:-6.1}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export ARCH=arm

tree=${NEST_KERNEL_TREE:-$work/linux}
[ -d "$tree/.git" ] || git clone -q --depth 1 \
    "https://nest-open-source.googlesource.com/nest-learning-thermostat/$release/linux-imx-4.1.15" "$tree"
cd "$tree"

# 4.1 includes the header for the compiler's major version and has them up to
# GCC 5; later ones build it as 5 does. The host tools predate -fno-common being
# the default.
gcc_version=$(arm-none-eabi-gcc -dumpversion | cut -d. -f1)
[ -f "include/linux/compiler-gcc$gcc_version.h" ] ||
    cp include/linux/compiler-gcc5.h "include/linux/compiler-gcc$gcc_version.h"
m() { make -s CROSS_COMPILE=arm-none-eabi- HOSTCC="gcc -fcommon" LOCALVERSION= "$@"; }
scripts/kconfig/merge_config.sh -m arch/arm/configs/diamond3_defconfig \
    arch/arm/configs/diamond3_release_fragment >/dev/null
m olddefconfig
# vermagic says 4.1.15: with module versioning the kernel skips the release in
# it and checks the CRCs instead.
: >.scmversion
m modules_prepare

mod=$work/hidg
mkdir "$mod"
cp drivers/usb/gadget/function/f_hid.c drivers/usb/gadget/function/u_hid.h \
    drivers/usb/gadget/u_f.h "$mod/"
printf 'obj-m := usb_f_hid.o\nusb_f_hid-y := f_hid.o\n' >"$mod/Kbuild"
# 4.1's f_hid never ends a control reply shorter than the host asked for with
# a zero-length packet, so a report descriptor of a multiple of 64 bytes
# stalls Windows (Code 10). Later kernels end it as composite.c does.
sed -i 's/^respond:$/respond:\n\treq->zero = length < __le16_to_cpu(ctrl->wLength);/; /^\treq->zero = 0;$/d' \
    "$mod/f_hid.c"
[ "$(grep -c 'req->zero = length < __le16_to_cpu(ctrl->wLength);' "$mod/f_hid.c")" -eq 1 ] &&
    [ "$(grep -c 'req->zero' "$mod/f_hid.c")" -eq 2 ] || {
    echo "f_hid.c is not as expected; its zero-length packet is not patched" >&2
    exit 1
}

# A first build, without CRCs, to learn what the module uses. module_layout is
# checked as the module loads, though nothing calls it.
: >Module.symvers
m KBUILD_MODPOST_WARN=1 M="$mod" modules 2>/dev/null
{
    arm-none-eabi-nm -u "$mod/usb_f_hid.o" | awk '$2 != "__this_module" { print $2 }'
    echo module_layout
} | sort -u >"$work/imports"

# The sources that export each symbol: the generic ones and ARM's.
grep -rlE 'EXPORT_SYMBOL(_GPL)?\(' --include='*.c' \
    arch/arm block crypto drivers fs init ipc kernel lib mm net security sound virt |
    sort >"$work/exporting"
pattern=$(paste -sd'|' "$work/imports")
# shellcheck disable=SC2046 # one file per word
grep -lE "EXPORT_SYMBOL(_GPL)?\(($pattern)\)" $(cat "$work/exporting") >"$work/candidates"
# Only those this configuration compiles: slab.c, slub.c and slob.c all export
# kmem_cache_alloc, and one is built. kbuild's dry run of each folder says
# which.
# shellcheck disable=SC2013 # the folders are words
for dir in $(sed 's|/[^/]*$||' "$work/candidates" | sort -u); do
    m -n -B "$dir/" 2>/dev/null | grep -oE '[A-Za-z0-9_./-]+\.c' || true
done | sort -u >"$work/compiled"
comm -12 "$work/candidates" "$work/compiled" >"$work/exporters"

# genksyms as kbuild runs it for each exporter, keeping the CRCs it prints. A
# source whose export the configuration leaves out prints none.
: >"$work/computed"
while read -r c; do
    rm -f "${c%.c}.symtypes"
    cmd=$(m -n V=1 "${c%.c}.symtypes" 2>/dev/null |
        sed -n 's/.*\(arm-none-eabi-gcc -E -D__GENKSYMS__.*-r \/dev\/null\).*/\1/p' | tail -n 1)
    [ -n "$cmd" ] || {
        echo "no genksyms command for $c" >&2
        exit 1
    }
    sh -c "$cmd" 2>/dev/null |
        sed -nE 's/^__crc_([A-Za-z0-9_]+) = 0x([0-9a-f]+) *;.*/\1 \2/p' >>"$work/computed"
done <"$work/exporters"
sort -u -o "$work/computed" "$work/computed"

: >Module.symvers
while read -r sym; do
    crcs=$(awk -v s="$sym" '$1 == s { print $2 }' "$work/computed")
    case $crcs in
        "")
            echo "no CRC for $sym" >&2
            exit 1
            ;;
        *[!0-9a-f]*)
            echo "more than one CRC for $sym: $crcs" >&2
            exit 1
            ;;
    esac
    printf '0x%08x\t%s\tvmlinux\tEXPORT_SYMBOL\n' "0x$crcs" "$sym" >>Module.symvers
done <"$work/imports"

rm -f "$mod/usb_f_hid.ko" "$mod/usb_f_hid.mod.c"
m M="$mod" modules
# The module holds exactly the CRCs written above.
/sbin/modprobe --dump-modversions "$mod/usb_f_hid.ko" |
    sort -k2 >"$work/built"
cut -f1,2 Module.symvers | sort -k2 | diff - "$work/built" >/dev/null || {
    echo "usb_f_hid.ko does not hold the CRCs it was built with" >&2
    exit 1
}

if [ -n "$unit_modules" ]; then
    # What the unit's own modules know: the CRCs of what they import, and of
    # what they export.
    find "$unit_modules" -name '*.ko' | while read -r ko; do
        /sbin/modprobe --dump-modversions "$ko"
        arm-none-eabi-nm "$ko" | sed -nE 's/^([0-9a-f]+) A __crc_(.*)$/0x\1\t\2/p'
    done | sort -u >"$work/unit"
    awk -F'\t' '
        NR == FNR { unit[$2] = unit[$2] " " $1; next }
        ($2 in unit) {
            known++
            if (unit[$2] != " " $1) { print "CRC of " $2 ": unit" unit[$2] ", built " $1; bad++ }
        }
        END {
            print known " of " FNR " CRCs checked against the unit modules" > "/dev/stderr"
            exit (bad > 0)
        }' "$work/unit" "$work/built" >&2 || {
        echo "usb_f_hid.ko would be refused by that unit" >&2
        exit 1
    }
fi

cp "$mod/usb_f_hid.ko" "$out/usb_f_hid.ko"
echo "built $out/usb_f_hid.ko from $release, $(wc -l <Module.symvers) CRCs"

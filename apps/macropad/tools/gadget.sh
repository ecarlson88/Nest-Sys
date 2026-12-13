#!/bin/sh
# Phase 2 of DESIGN.md, by hand, run on the unit over SSH (never the USB shell,
# which drops): swaps the stock g_acm_ms gadget for a configfs one of the same
# identity with the root shell's ACM port, a HID function (keyboard, consumer
# control and a Windows wheel) and a removable drive.
#
#     sh gadget.sh USB_F_HID_KO [IMAGE]
#
# There is no way back but a reboot: removing the ACM function waits for
# ttyGS0 to close, init's shell keeps it open, and the unit hangs until the
# watchdog resets it.
set -u
cfg=/sys/kernel/config
g=$cfg/usb_gadget/nest
p=/sys/module/g_acm_ms/parameters
udc=ci_hdrc.0

# Keyboard (1): modifiers, reserved, 6 keys. Consumer control (2): one 16-bit
# usage. Radial controller (3): a button and a relative 15-bit dial in tenths
# of a degree, as Microsoft documents it. 128 bytes.
desc() {
    printf '\005\001\011\006\241\001\205\001'
    printf '\005\007\031\340\051\347\025\000\045\001\165\001\225\010\201\002'
    printf '\225\001\165\010\201\001'
    printf '\225\006\165\010\025\000\045\145\005\007\031\000\051\145\201\000'
    printf '\300'
    printf '\005\014\011\001\241\001\205\002'
    printf '\025\000\046\377\003\031\000\052\377\003\165\020\225\001\201\000'
    printf '\300'
    printf '\005\001\011\016\241\001\205\003'
    printf '\005\015\011\041\241\000'
    printf '\005\011\011\001\225\001\165\001\025\000\045\001\201\002'
    printf '\005\001\011\067\225\001\165\017\125\017\145\024'
    printf '\066\360\361\106\020\016\026\360\361\046\020\016\201\006'
    printf '\300\300'
}

fail() {
    echo "gadget: failed: $*" >&2
    exit 1
}

# Once g_acm_ms is gone, nothing can be undone safely.
broken() {
    echo "gadget: failed: $*; reboot the unit to get the stock gadget back" >&2
    exit 1
}

# put FILE VALUE: one configfs attribute, in one write.
put() {
    printf '%s\n' "$2" >"$1" || broken "writing $1"
}

hid_ko=${1:?usage: gadget.sh USB_F_HID_KO [IMAGE]}
image=${2:-}
[ -d "$g" ] && {
    echo "gadget: already set up"
    exit 0
}
[ -d "$p" ] || fail "g_acm_ms is not loaded; nothing to copy the identity from"
idVendor=$(cat "$p/idVendor")
idProduct=$(cat "$p/idProduct")
bcdDevice=$(cat "$p/bcdDevice")
iManufacturer=$(cat "$p/iManufacturer")
iProduct=$(cat "$p/iProduct")
iSerialNumber=$(cat "$p/iSerialNumber")
grep -q " $cfg configfs" /proc/mounts || mount -t configfs none "$cfg" || fail "mount configfs"
grep -q '^usb_f_hid ' /proc/modules || insmod "$hid_ko" || fail "insmod $hid_ko"
rmmod g_acm_ms || fail "rmmod g_acm_ms"
echo "gadget: g_acm_ms unloaded"

mkdir "$g" || broken "mkdir $g"
put "$g/idVendor" "$(printf '0x%04x' "$idVendor")"
put "$g/idProduct" "$(printf '0x%04x' "$idProduct")"
# One higher, so Windows reads the new interfaces instead of its cache.
put "$g/bcdDevice" "$(printf '0x%04x' $((bcdDevice + 1)))"
put "$g/bcdUSB" 0x0200
# As g_acm_ms: a composite device with interface associations.
put "$g/bDeviceClass" 0xEF
put "$g/bDeviceSubClass" 2
put "$g/bDeviceProtocol" 1
mkdir "$g/strings/0x409" || broken "strings"
put "$g/strings/0x409/manufacturer" "$iManufacturer"
put "$g/strings/0x409/product" "$iProduct"
put "$g/strings/0x409/serialnumber" "$iSerialNumber"
mkdir "$g/configs/c.1" "$g/configs/c.1/strings/0x409" || broken "configuration"
put "$g/configs/c.1/strings/0x409/configuration" Macropad
put "$g/configs/c.1/bmAttributes" 0xC0
put "$g/configs/c.1/MaxPower" 500

# The shell's port first, so its interfaces stay 0 and 1 as with g_acm_ms.
mkdir "$g/functions/acm.usb0" || broken "acm function"
f=$g/functions/hid.usb0
mkdir "$f" || broken "hid function"
put "$f/protocol" 0
put "$f/subclass" 0
# The longest report with its ID: the keyboard's.
put "$f/report_length" 9
# configfs takes each write() as the whole value: one write.
tmp=$(mktemp)
desc >"$tmp"
cat "$tmp" >"$f/report_desc" || broken "report_desc"
rm -f "$tmp"
f=$g/functions/mass_storage.usb0
mkdir "$f" || broken "mass_storage function"
put "$f/lun.0/removable" 1
put "$f/lun.0/ro" 0
put "$f/lun.0/cdrom" 0
[ -z "$image" ] || put "$f/lun.0/file" "$image"
for f in acm hid mass_storage; do
    ln -s "$g/functions/$f.usb0" "$g/configs/c.1/" || broken "link $f"
done
put "$g/UDC" "$udc"
echo "gadget: macropad gadget bound to $udc"

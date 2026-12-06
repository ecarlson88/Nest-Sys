#!/bin/sh
# Prints the launcher's zone table (crates/launcher/src/zones.tsv): every
# zone in the tz database's zone1970.tab, plus the few Settings offers that
# it lists under another name, each with its POSIX rule, the footer of its
# TZif file.
#
#     sh tools/launcher/zones.sh > crates/launcher/src/zones.tsv
set -eu
db=${ZONEINFO:-/usr/share/zoneinfo}
extra="America/Phoenix Pacific/Honolulu Asia/Dubai Asia/Kolkata Asia/Singapore Europe/Dublin"
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
{
    grep -v '^#' "$db/zone1970.tab" | cut -f 3
    for z in $extra; do echo "$z"; done
} | sort -u | while read -r name; do
    rule=$(tail -n 1 "$db/$name")
    case $rule in
        '' | *[!A-Za-z0-9.,:/+\<\>-]*)
            echo "zones.sh: no rule for $name" >&2
            exit 1
            ;;
    esac
    printf '%s\t%s\n' "$name" "$rule"
done >"$tmp"
cat "$tmp"

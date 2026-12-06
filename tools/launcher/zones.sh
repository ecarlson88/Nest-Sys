#!/bin/sh
# Prints the launcher's zone table (crates/launcher/src/zones.tsv): every
# zone and link of the tz database with a region in its name (tzdata.zi's
# Z and L lines, as the IP lookup may name any of them), each with its
# POSIX rule, the footer of its TZif file.
#
#     sh tools/launcher/zones.sh > crates/launcher/src/zones.tsv
set -eu
db=${ZONEINFO:-/usr/share/zoneinfo}
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
awk '$1 == "Z" { print $2 } $1 == "L" { print $3 }' "$db/tzdata.zi" |
    grep / | grep -v -e '^Etc/' -e '^SystemV/' | sort -u | while read -r name; do
    [ -f "$db/$name" ] || continue
    case $name in
        # The footer is Morocco's Ramadan time, which the file's own
        # transitions use only for a month a year; the rest is +01.
        Africa/Casablanca | Africa/El_Aaiun) rule='<+01>-1' ;;
        *) rule=$(tail -n 1 "$db/$name") ;;
    esac
    case $rule in
        '' | *[!A-Za-z0-9.,:/+\<\>-]*)
            echo "zones.sh: no rule for $name" >&2
            exit 1
            ;;
    esac
    printf '%s\t%s\n' "$name" "$rule"
done >"$tmp"
cat "$tmp"

#!/bin/sh
# Puts an app on a unit that has the launcher (tools/launcher/APPS.md): its
# program, its app.json, and its icon.png if it has one. FOLDER holds those
# two, and its name is the app's id. Whatever else the app keeps on the unit
# stays, and no other app is touched.
#
#     sh crates/launcher/install-app.sh UNIT_ADDRESS FOLDER PROGRAM
#
# It restarts nothing: a new program is used the next time the app is
# started, and a new app is listed the next time the launcher is.
#
# SSH_OPTS adds options for ssh. NEST_UNIT_ROOT is the tests'.
set -eu
[ $# -eq 3 ] || {
    echo "usage: $0 UNIT_ADDRESS FOLDER PROGRAM" >&2
    exit 2
}
unit=$1
folder=$2
program=$3
root=${NEST_UNIT_ROOT:-}
programs=/media/scratch/.nest-apps
bin=$root$programs

refuse() {
    echo "$1; nothing installed" >&2
    exit 1
}

[ -f "$folder/app.json" ] || refuse "$folder has no app.json"
[ -f "$program" ] || refuse "$program is not there: build it first"
id=$(basename -- "$(CDPATH= cd -- "$folder" && pwd)")
case $id in
    '' | .* | -* | *[!a-z0-9-]*) refuse "$id: an app's folder is named in a-z, 0-9 and -" ;;
esac
# exec, from a manifest on one line or several.
exec_of() { tr -d '\n' | sed -n 's|.*"exec" *: *"\([^"]*\)".*|\1|p'; }
exec=$(exec_of <"$folder/app.json")
name=${exec#"$programs"/}
[ "$exec" != "$name" ] || refuse "app.json: exec should be $programs/PROGRAM, not '$exec'"
case $name in
    '' | .* | -* | *[!A-Za-z0-9._-]*) refuse "app.json: '$name' is no name for a program" ;;
    nest-launcher | *.new) refuse "app.json: '$name' is taken" ;;
esac
app=$root/media/data/apps/$id

# SSH_OPTS splits into options; the command is meant to expand here.
# shellcheck disable=SC2086,SC2029
on_unit() { ssh ${SSH_OPTS:-} "root@$unit" "$@"; }

# put LOCAL REMOTE: copies it, and makes sure it arrived whole.
put() {
    on_unit "cat >'$2'" <"$1"
    want=$(md5sum <"$1" | cut -d' ' -f1)
    got=$(on_unit "md5sum <'$2'" </dev/null | cut -d' ' -f1)
    if [ "$want" != "$got" ]; then
        on_unit "rm -f '$2'" </dev/null
        refuse "$1 did not arrive whole"
    fi
}

on_unit "[ -e '$bin/nest-launcher' ]" </dev/null || refuse "$unit has no launcher (crates/launcher/install-unit.sh)"
# One program, one app: another that runs it would change unasked.
others=$(on_unit "for f in '$root'/media/data/apps/*/app.json; do [ ! -f \"\$f\" ] || [ \"\$f\" = '$app/app.json' ] || ! grep -q '\"$exec\"' \"\$f\" || echo \"\$f\"; done" </dev/null)
[ -z "$others" ] || refuse "$name is the program of another app ($others)"
new=$(on_unit "[ -e '$app/app.json' ] || echo new" </dev/null)

on_unit "mkdir -p '$app'" </dev/null
put "$program" "$bin/$name.new"
put "$folder/app.json" "$app/app.json.new"
[ ! -f "$folder/icon.png" ] || put "$folder/icon.png" "$app/icon.png.new"
on_unit "chmod 755 '$bin/$name.new' && sync && mv '$bin/$name.new' '$bin/$name' && mv '$app/app.json.new' '$app/app.json'" </dev/null
[ ! -f "$folder/icon.png" ] || on_unit "mv '$app/icon.png.new' '$app/icon.png'" </dev/null
on_unit sync </dev/null

echo "Installed $id on $unit. It is used the next time the app is started."
if [ -n "$new" ]; then
    echo "It is new: restart the launcher to have it listed, when no app is in use:"
    echo "    ssh root@$unit /etc/init.d/nest-launcher restart"
fi

#!/bin/sh
# install-app.sh's tests, with an ssh that runs its command here and a folder
# standing in for the unit (nothing is removed):
#
#     dash crates/launcher/tests/boot/app.sh
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/lib.sh"
crate=$here/../..
top=$(mktemp -d) || exit 2
mkdir "$top/bin"
# Notes each call, and corrupts what it is sent when told to.
cat >"$top/bin/ssh" <<'END'
#!/bin/sh
for last in "$@"; do :; done
echo "$last" >>"$NEST_TEST_CALLS"
if [ -n "${NEST_TEST_CORRUPT:-}" ]; then
    case $last in *"cat >"*"$NEST_TEST_CORRUPT"*) sed 's/new/bad/' | dash -c "$last"; exit ;; esac
fi
exec dash -c "$last"
END
chmod 755 "$top/bin/ssh"
PATH=$top/bin:$PATH
NEST_TEST_CALLS=$top/calls
export PATH NEST_TEST_CALLS
n=0
# A unit with the launcher, and an app on this computer.
fresh() {
    n=$((n + 1))
    NEST_UNIT_ROOT=$top/$n/unit
    export NEST_UNIT_ROOT
    root=$NEST_UNIT_ROOT
    bin=$root/media/scratch/.nest-apps
    apps=$root/media/data/apps
    local=$top/$n/hello
    program=$top/$n/hello-armv7
    mkdir -p "$bin" "$apps/other" "$local"
    echo '#!/bin/sh launcher' >"$bin/nest-launcher"
    echo mine >"$apps/other/app.json"
    echo '#!/bin/sh new hello' >"$program"
    printf '%s\n' '{ "name": "Hello", "exec": "/media/scratch/.nest-apps/hello" }' >"$local/app.json"
    : >"$NEST_TEST_CALLS"
}
install() { dash "$crate/install-app.sh" a-unit "$local" "$program"; }
refuses() { # refuses WHAT: it fails, and the unit is as it was
    cp -r "$root" "$top/$n/was"
    no "$1 is refused" install
    ok "and changes nothing ($1)" diff -r "$root" "$top/$n/was"
}

fresh
ok install_exits_0 install
is the_program_is_there "$(cat "$bin/hello")" '#!/bin/sh new hello'
ok and_can_be_run [ -x "$bin/hello" ]
ok the_manifest_is_there cmp "$local/app.json" "$apps/hello/app.json"
no no_icon_is_made_up [ -e "$apps/hello/icon.png" ]
is other_apps_are_left_alone "$(cat "$apps/other/app.json")" mine
is the_launcher_is_left_alone "$(cat "$bin/nest-launcher")" '#!/bin/sh launcher'
no nothing_is_left_half_written [ -e "$bin/hello.new" ]
no the_launcher_is_not_restarted grep -q 'nest-launcher.*restart\|reboot' "$NEST_TEST_CALLS"
said=$(install 2>&1)
no an_app_there_before_needs_no_restart sh -c "echo '$said' | grep -qi 'restart'"
fresh
said=$(install 2>&1)
ok a_new_app_needs_one sh -c "echo '$said' | grep -qi 'restart'"

fresh
echo png >"$local/icon.png"
ok install_with_an_icon install
is the_icon_is_there "$(cat "$apps/hello/icon.png")" png

# What the app keeps is its own, and so is an icon put there by hand.
fresh
mkdir "$apps/hello"
echo kept >"$apps/hello/settings.json"
echo kept >"$apps/hello/icon.png"
echo old >"$apps/hello/app.json"
install >/dev/null 2>&1
is settings_are_kept "$(cat "$apps/hello/settings.json")" kept
is an_icon_is_kept_when_none_is_given "$(cat "$apps/hello/icon.png")" kept
ok the_manifest_is_the_new_one cmp "$local/app.json" "$apps/hello/app.json"

for part in hello.new app.json.new; do
    fresh
    echo '#!/bin/sh old hello' >"$bin/hello"
    mkdir "$apps/hello"
    echo old >"$apps/hello/app.json"
    [ "$part" = hello.new ] || echo '{ "name": "new", "exec": "/media/scratch/.nest-apps/hello" }' >"$local/app.json"
    NEST_TEST_CORRUPT=$part dash "$crate/install-app.sh" a-unit "$local" "$program" >/dev/null 2>&1
    is "a bad copy of $part does not replace the program" "$(cat "$bin/hello")" '#!/bin/sh old hello'
    is "nor the manifest ($part)" "$(cat "$apps/hello/app.json")" old
done

fresh
printf '%s\n' '{ "name": "Hello", "exec": "/nestlabs/sbin/hello" }' >"$local/app.json"
refuses "a program outside .nest-apps"
fresh
printf '%s\n' '{ "name": "Hello", "exec": "/media/scratch/.nest-apps/other" }' >"$local/app.json"
echo '#!/bin/sh other' >"$bin/other"
ok the_program_is_named_by_the_manifest install
is and_replaces_that_one "$(cat "$bin/other")" '#!/bin/sh new hello'
fresh
printf '%s\n' '{ "name": "Hello", "exec": "/media/scratch/.nest-apps/nest-launcher" }' >"$local/app.json"
refuses "the launcher's own name"
fresh
printf '%s\n' '{ "name": "Hello", "exec": "/media/scratch/.nest-apps/../../x" }' >"$local/app.json"
refuses "a path that climbs out"
fresh
printf '%s\n' '{ "name": "Hello", "exec": "/media/scratch/.nest-apps/a b" }' >"$local/app.json"
refuses "a program with a space in its name"
fresh
printf '%s\n' '{ "name": "Hello" }' >"$local/app.json"
refuses "a manifest without exec"
fresh
mv "$local/app.json" "$local/away"
refuses "a folder without a manifest"
fresh
mv "$program" "$program.away"
refuses "a program that is not built"
for name in .boot Hello 'a b' 'a;b'; do
    fresh
    mv "$local" "$top/$n/$name"
    local=$top/$n/$name
    refuses "an app called '$name'"
done
fresh
mv "$bin" "$root/media/scratch/away"
refuses "a unit without the launcher"
no no_arguments_is_a_usage_error dash "$crate/install-app.sh"

# Beside another's program: an app already using that name is not replaced.
fresh
printf '%s\n' '{ "name": "Other", "exec": "/media/scratch/.nest-apps/hello" }' >"$apps/other/app.json"
refuses "a program that is another app's"
echo "folders left in $top"
done_testing

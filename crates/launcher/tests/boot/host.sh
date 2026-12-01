#!/bin/sh
# install-unit.sh's and uninstall-unit.sh's tests, with an ssh that runs its
# command here and a folder standing in for the unit (nothing is removed):
#
#     dash crates/launcher/tests/boot/host.sh
# The unit's files hold ${...} of their own, written here as they are.
# shellcheck disable=SC2016
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/lib.sh"
crate=$here/../..
top=$(mktemp -d) || exit 2
mkdir "$top/bin" "$top/build"
# Corrupts what it is sent when told to, as a bad connection might.
cat >"$top/bin/ssh" <<'END'
#!/bin/sh
for last in "$@"; do :; done
if [ -n "${NEST_TEST_CORRUPT:-}" ]; then
    case $last in *"cat >"*"$NEST_TEST_CORRUPT"*) sed 's/new/bad/; s/launcher/lawn/' | dash -c "$last"; exit ;; esac
fi
exec dash -c "$last"
END
chmod 755 "$top/bin/ssh"
PATH=$top/bin:$PATH
NEST_BUILD=$top/build
export PATH NEST_BUILD
echo '#!/bin/sh new launcher' >"$top/build/nest-launcher-armv7"
n=0
unit() {
    n=$((n + 1))
    NEST_UNIT_ROOT=$top/$n
    export NEST_UNIT_ROOT
    root=$NEST_UNIT_ROOT
    mkdir -p "$root/etc/init.d" "$root/etc/monit.d" "$root/media/data" "$root/media/scratch" "$root/tmp"
    printf '%s\n' '#!/bin/sh' '${INITDIR}/nestlocal start' '${INITDIR}/nestlabs start' >"$root/etc/init.d/rcS"
    printf '%s\n' '#!/bin/sh' '${INITDIR}/nestlabs stop' >"$root/etc/init.d/rcH"
    printf '%s\n' '#!/bin/sh' ' ${STARTDAEMON} -b -a "${NLCLIENTAPP}" -- x' >"$root/etc/init.d/nestlabs"
    printf '%s\n' 'include /etc/monit.d/nlclient.monitrc' >"$root/etc/monitrc"
    printf '%s\n' 'check process nlclient matching x' >"$root/etc/monit.d/nlclient.monitrc"
}
install() { dash "$crate/install-unit.sh" a-unit; }
uninstall() { dash "$crate/uninstall-unit.sh" a-unit; }
apps=media/scratch/.nest-apps
hooked() { grep -q nest-apps "$root/etc/init.d/nestlabs"; }

unit
ok install_exits_0 install
is launcher_is_copied "$(cat "$root/$apps/nest-launcher")" '#!/bin/sh new launcher'
no it_brings_no_app [ -e "$root/media/data/apps/qsys" ]
ok the_program_is_executable [ -x "$root/$apps/nest-launcher" ]
ok the_boot_edits_are_made hooked
ok uninstall_exits_0 uninstall
no uninstall_takes_the_edits_out hooked
ok uninstall_keeps_programs [ -e "$root/$apps/nest-launcher" ]

for f in nest-launcher.init nlclient.monitrc boot-unit.sh; do
    unit
    NEST_TEST_CORRUPT=nest-boot/$f dash "$crate/install-unit.sh" a-unit >/dev/null 2>&1
    no "a_bad_copy_of_$f makes no edits" hooked
    no "and copies no programs ($f)" [ -e "$root/$apps" ]
done

unit
mkdir -p "$root/media/data/apps/qsys" "$root/$apps"
echo mine >"$root/media/data/apps/qsys/app.json"
echo mine >"$root/media/data/apps/qsys/icon.png"
echo mine >"$root/media/data/apps/qsys/config.json"
install >/dev/null 2>&1
is an_existing_app_json_is_kept "$(cat "$root/media/data/apps/qsys/app.json")" mine
is an_existing_icon_is_kept "$(cat "$root/media/data/apps/qsys/icon.png")" mine
is an_existing_config_is_kept "$(cat "$root/media/data/apps/qsys/config.json")" mine

unit
echo '#p0 broken' >"$root/etc/init.d/rcS"
no a_refusal_fails install
no a_refusal_copies_nothing [ -e "$root/$apps" ]
no a_refusal_makes_no_app_folder [ -e "$root/media/data/apps" ]
no a_refusal_makes_no_edits hooked

unit
mkdir -p "$root/$apps"
echo old >"$root/$apps/nest-launcher"
NEST_TEST_CORRUPT=nest-launcher.new dash "$crate/install-unit.sh" a-unit >/dev/null 2>&1
is "a_bad_copy_is_not_moved_into_place (nest-launcher)" "$(cat "$root/$apps/nest-launcher")" old
no "a_bad_copy_makes_no_edits (nest-launcher)" hooked

unit
no no_unit_is_a_usage_error dash "$crate/install-unit.sh"
mkdir "$top/empty"
NEST_BUILD=$top/empty
no unbuilt_programs_are_refused install
no and_copy_nothing [ -e "$root/$apps" ]
echo "folders left in $top"
done_testing

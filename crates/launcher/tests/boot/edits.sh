#!/bin/sh
# boot-unit.sh's tests, on made-up stand-ins for the unit's files, each case
# in a new folder of a new temporary one (nothing is removed):
#
#     dash crates/launcher/tests/boot/edits.sh
# The unit's files hold ${...} of their own, written here as they are.
# shellcheck disable=SC2016
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/lib.sh"
boot=$here/../../rootfs/boot-unit.sh
top=$(mktemp -d) || exit 2
n=0
run() { dash "$boot" "$@" "$root"; }
snapshot() { # $was: the tree as it is now
    n=$((n + 1))
    was=$top/$n
    cp -r "$root" "$was"
}
stock() {
    n=$((n + 1))
    root=$top/$n
    mkdir -p "$root/etc/init.d" "$root/etc/monit.d" "$root/media/data/apps/qsys" "$root/media/scratch/.nest-apps"
    printf '%s\n' '#!/bin/sh' '${INITDIR}/sshd start' '${INITDIR}/nestlocal start' \
        '${INITDIR}/nestlabs start' '${INITDIR}/monit start' >"$root/etc/init.d/rcS"
    printf '%s\n' '#!/bin/sh' '${INITDIR}/monit stop' '${INITDIR}/nestlabs stop' >"$root/etc/init.d/rcH"
    printf '%s\n' '#!/bin/sh' '# a stand-in' "'monit_start')" \
        ' LD_PRELOAD=/x.so ${STARTDAEMON} -q -b -p "${NLCLIENTPIDFILE}" -a "${NLCLIENTAPP}" -- x' ' ;;' >"$root/etc/init.d/nestlabs"
    chmod 750 "$root/etc/init.d/nestlabs"
    printf '%s\n' 'set daemon 5' 'include /etc/monit.d/nlclient.monitrc' \
        'include /etc/monit.d/nestlocal.monitrc' >"$root/etc/monitrc"
    printf '%s\n' 'check process nlclient matching x' \
        '  if 5 restarts within 100 cycles then exec "client_recovery"' >"$root/etc/monit.d/nlclient.monitrc"
    echo mine >"$root/media/data/apps/qsys/settings.json"
    echo program >"$root/media/scratch/.nest-apps/nest-launcher"
    snapshot
    stock=$was
}
same() { cmp "$root/$1" "$stock/$1"; }
refuses() { # refuses WHAT: install refuses with 3, and nothing changed
    snapshot
    run install >/dev/null 2>&1
    is "$1: exit status" $? 3
    ok "$1: nothing changed" diff -r "$root" "$was"
    run check >/dev/null 2>&1
    is "$1: check says so too" $? 3
}
# Whole: Nest's rule, with nestlabs' own lines there (a hook waits for our
# rule), or our rule with the hook and the init script both there.
rule_is_safe() {
    if grep -q client_recovery "$root/etc/monit.d/nlclient.monitrc"; then
        grep -q NLCLIENTAPP "$root/etc/init.d/nestlabs"
    else
        [ -x "$root/etc/init.d/nest-launcher" ] &&
            grep -q 'check process nest-launcher' "$root/etc/monit.d/nlclient.monitrc" &&
            grep -q nest-apps "$root/etc/init.d/nestlabs"
    fi
}
half_written() { find "$root" -name '*.new' | grep .; }

stock
ok check_accepts_stock run check
ok check_changes_nothing diff -r "$root" "$stock"
ok install_exits_0 run install
for f in etc/init.d/rcS etc/init.d/rcH etc/monitrc; do ok "install_leaves $f" same "$f"; done
is install_keeps_the_start_line "$(grep -c '${NLCLIENTAPP}' "$root/etc/init.d/nestlabs")" 1
is the_block_is_after_line_1 "$(sed -n 2,4p "$root/etc/init.d/nestlabs")" '# nest-apps: begin
if [ -x /etc/init.d/nest-launcher ] && grep -qs "^check process nest-launcher " /etc/monit.d/nlclient.monitrc; then exec /etc/init.d/nest-launcher "$@"; fi
# nest-apps: end'
no the_recovery_rule_is_gone grep client_recovery "$root/etc/monit.d/nlclient.monitrc"
no no_rule_is_named_nlclient grep 'check process nlclient' "$root/etc/monit.d/nlclient.monitrc"
ok the_rule_watches_the_launcher grep 'check process nest-launcher' "$root/etc/monit.d/nlclient.monitrc"
ok the_init_script_is_there [ -x "$root/etc/init.d/nest-launcher" ]
ok the_original_is_kept cmp "$root/media/data/apps/.boot/nlclient.monitrc" "$stock/etc/monit.d/nlclient.monitrc"
no nothing_is_left_half_written half_written
snapshot
installed=$was
ok install_twice_exits_0 run install
ok install_twice_changes_nothing diff -r "$root" "$installed"
ok uninstall_exits_0 run uninstall
for f in etc/init.d/nestlabs etc/monit.d/nlclient.monitrc etc/init.d/rcS etc/monitrc; do ok "uninstall_restores $f" same "$f"; done
no uninstall_removes_the_init_script [ -e "$root/etc/init.d/nest-launcher" ]
ok uninstall_keeps_settings same media/data/apps/qsys/settings.json
ok uninstall_keeps_programs same media/scratch/.nest-apps/nest-launcher
ok uninstall_twice_exits_0 run uninstall

stock
mkdir -p "$root/media/data/apps/.boot"
echo 'check process nlclient first' >"$root/media/data/apps/.boot/nlclient.monitrc"
run install >/dev/null 2>&1
is originals_are_not_overwritten "$(cat "$root/media/data/apps/.boot/nlclient.monitrc")" 'check process nlclient first'

for k in 1 2 3 4 5 6 7; do
    stock
    NEST_STOP_AFTER=$k dash "$boot" install "$root" >/dev/null 2>&1
    ok "install cut off after write $k: the rule is safe" rule_is_safe
    ok "install completes after $k" run install
    ok "and is whole after $k" diff -r "$root" "$installed"
done
for k in 1 2 3; do
    stock
    run install >/dev/null 2>&1
    NEST_STOP_AFTER=$k dash "$boot" uninstall "$root" >/dev/null 2>&1
    ok "uninstall cut off after write $k: the rule is safe" rule_is_safe
    run uninstall >/dev/null 2>&1
    ok "uninstall completes after $k" same etc/init.d/nestlabs
    ok "and the rule is back after $k" same etc/monit.d/nlclient.monitrc
done

stock
echo ' LD_PRELOAD=/x.so ${STARTDAEMON} -q -b -p "${NLCLIENTPIDFILE}" -a "${NLCLIENTAPP}" -- y' >>"$root/etc/init.d/nestlabs"
refuses refuses_two_start_lines
stock
sed 's/^.*NLCLIENTAPP.*$/# gone/' "$stock/etc/init.d/nestlabs" >"$root/etc/init.d/nestlabs"
refuses refuses_no_start_line
stock
sed '/nestlabs/s/^/#p0 /' "$stock/etc/init.d/rcS" >"$root/etc/init.d/rcS"
refuses refuses_a_commented_rcs
stock
sed '/nestlabs/i echo hi' "$stock/etc/init.d/rcS" >"$root/etc/init.d/rcS"
refuses refuses_an_rcs_with_lines_between
stock
grep -v nestlabs "$stock/etc/init.d/rcH" >"$root/etc/init.d/rcH"
refuses refuses_an_rch_without_its_stop
stock
sed '/nlclient/s/^/#p0 /' "$stock/etc/monitrc" >"$root/etc/monitrc"
refuses refuses_a_monitrc_without_the_include
stock
echo 'something else' >"$root/etc/monit.d/nlclient.monitrc"
refuses refuses_an_unknown_rule
stock
sed '1s/.*/#!\/bin\/bash/' "$stock/etc/init.d/nestlabs" >"$root/etc/init.d/nestlabs"
refuses refuses_another_first_line
# A rule emptied by a power cut is repaired from the original kept.
for verb in install uninstall; do
    stock
    run install >/dev/null 2>&1
    : >"$root/etc/monit.d/nlclient.monitrc"
    ok "$verb repairs an empty rule" run "$verb"
    ok "and the rule is whole ($verb)" rule_is_safe
done
# An emptied or erased original on /media/data: the one on / serves.
for how in empty gone; do
    stock
    run install >/dev/null 2>&1
    if [ "$how" = empty ]; then
        : >"$root/media/data/apps/.boot/nlclient.monitrc"
    else
        mv "$root/media/data/apps/.boot" "$root/media/data/apps/away"
    fi
    ok "uninstall with the data original $how" run uninstall
    ok "puts Nest's rule back ($how)" same etc/monit.d/nlclient.monitrc
done
stock
cat "$here/../../rootfs/nlclient.monitrc" >"$root/etc/monit.d/nlclient.monitrc"
refuses refuses_our_rule_with_no_original_kept
# Staged files that did not arrive whole.
for f in nest-launcher.init nlclient.monitrc; do
    stock
    n=$((n + 1))
    stage=$top/$n
    mkdir "$stage"
    cp "$here/../../rootfs/boot-unit.sh" "$here/../../rootfs/nest-launcher.init" "$here/../../rootfs/nlclient.monitrc" "$stage/"
    : >"$stage/$f"
    dash "$stage/boot-unit.sh" install "$root" >/dev/null 2>&1
    is "refuses an empty staged $f" $? 3
    ok "and changes nothing ($f)" diff -r "$root" "$stock"
done

# What monit holds in memory is stood down before the switch.
monit_is() { # monit_is RULE...: a made-up monit with these rules running
    n=$((n + 1))
    mem=$top/$n
    mkdir "$mem"
    for r in "$@"; do echo Running >"$mem/$r"; done
    NEST_MONIT=$mem/monit
    ROOT_RULE=$root/etc/monit.d/nlclient.monitrc
    export NEST_MONIT ROOT_RULE
    cat >"$NEST_MONIT" <<'END'
#!/bin/sh
d=$(dirname "$0")
case $1 in
    summary)
        echo "The Monit daemon 5.4 uptime: 1m"
        for f in "$d/nlclient" "$d/limits-check" "$d/nest-launcher"; do
            [ ! -e "$f" ] || echo "Process '${f##*/}'   $(cat "$f")"
        done
        ;;
    unmonitor)
        cat "$ROOT_RULE" >"$d/rule-when-told"
        [ -e "$d/deaf" ] || echo 'Not monitored' >"$d/$2"
        ;;
esac
END
    chmod 755 "$NEST_MONIT"
}
stock
monit_is nlclient limits-check
ok install_with_monit_running run install
is nlclient_is_stood_down "$(cat "$mem/nlclient")" 'Not monitored'
is limits_check_is_stood_down "$(cat "$mem/limits-check")" 'Not monitored'
ok before_the_switch cmp "$mem/rule-when-told" "$stock/etc/monit.d/nlclient.monitrc"
stock
monit_is nlclient
: >"$mem/deaf"
NEST_WAIT=1 dash "$boot" install "$root" >/dev/null 2>&1
is refuses_when_monit_does_not_stand_down $? 3
ok and_changes_nothing diff -r "$root" "$stock"
stock
monit_is
ok install_with_no_rule_in_memory run install
no and_tells_monit_nothing [ -e "$mem/rule-when-told" ]
stock
unset NEST_MONIT
run install >/dev/null 2>&1
monit_is nest-launcher
ok uninstall_with_monit_running run uninstall
is the_launchers_rule_is_stood_down "$(cat "$mem/nest-launcher")" 'Not monitored'
unset NEST_MONIT
echo "folders left in $top"
done_testing

#!/bin/sh
# Makes the unit boot into the launcher in place of nlclient, or undoes it
# (tools/launcher/BOOT.md). Runs on the unit, beside nest-launcher.init and
# nlclient.monitrc; ROOT, for the tests, is a folder standing in for /.
#
#     sh boot-unit.sh {check|install|uninstall} [ROOT]
#
# Exit status 0: done, or already so; 3: refused, nothing changed, and why.
#
# One file is the switch: monit's rule, /etc/monit.d/nlclient.monitrc. The
# hook in nestlabs does nothing until that rule is ours. Install writes it
# last and uninstall first, so that at every moment the unit's disk is
# either wholly Nest's or wholly ours. Nest's own rule can factory reset a
# unit whose nlclient keeps failing: what monit holds of it in memory is
# stood down before the switch. Reboot after either.
#
# The unit's files hold ${...} of their own, matched here as they are.
# shellcheck disable=SC2016
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
what=${1:-}
root=${2:-}
rcs=$root/etc/init.d/rcS
rch=$root/etc/init.d/rcH
nestlabs=$root/etc/init.d/nestlabs
init=$root/etc/init.d/nest-launcher
monitrc=$root/etc/monitrc
rule=$root/etc/monit.d/nlclient.monitrc
# The originals are kept twice: a factory reset erases /media/data.
kept="$root/etc/nest-apps $root/media/data/apps/.boot"
begin='# nest-apps: begin'
hook='if [ -x /etc/init.d/nest-launcher ] && grep -qs "^check process nest-launcher " /etc/monit.d/nlclient.monitrc; then exec /etc/init.d/nest-launcher "$@"; fi'
end='# nest-apps: end'
# The monit to stand down: the unit's, or for the tests one of their own.
monit=${NEST_MONIT:-}
[ -n "$root" ] || monit=${monit:-/usr/sbin/monit}

refuse() {
    echo "boot-unit: $1; nothing changed" >&2
    exit 3
}

# The tests cut a run off after its NEST_STOP_AFTER'th write.
writes=0
wrote() {
    sync
    writes=$((writes + 1))
    [ "$writes" != "${NEST_STOP_AFTER:-0}" ] || exit 9
}

# put FILE MODE_FROM: standard input becomes FILE, with MODE_FROM's mode and
# owner, whole or not at all: on UBIFS a rename can reach the flash before
# the data, so the data goes first.
put() {
    cp -p "$2" "$1.new"
    cat >"$1.new"
    sync
    mv "$1.new" "$1"
    wrote
}

count() { # count FILE PATTERN: the lines of FILE that match
    grep -c -- "$2" "$1" || true
}

nests() { grep -qs '^check process nlclient ' "$1"; } # is it Nest's rule?
ours() { grep -qs '^check process nest-launcher ' "$1"; }
hooked() { [ "$(count "$nestlabs" "^$begin\$")" != 0 ]; }
kept_rule() { # the first original of the rule that is whole
    for d in $kept; do
        if nests "$d/nlclient.monitrc"; then
            echo "$d/nlclient.monitrc"
            return 0
        fi
    done
    return 1
}

check() {
    for f in "$rcs" "$rch" "$nestlabs" "$monitrc" "$rule"; do
        [ -f "$f" ] || refuse "$f is missing"
    done
    [ "$(count "$rcs" '^${INITDIR}/nestlabs start$')" = 1 ] || refuse "rcS does not start nestlabs on one line of its own"
    if grep -q 'nestlocal start' "$rcs"; then
        before=$(grep -B1 '^${INITDIR}/nestlabs start$' "$rcs" | head -n 1)
        [ "$before" = '${INITDIR}/nestlocal start' ] || refuse "rcS does not start nestlabs right after nestlocal"
    fi
    [ "$(count "$rch" '^${INITDIR}/nestlabs stop$')" = 1 ] || refuse "rcH does not stop nestlabs on one line of its own"
    [ "$(count "$monitrc" '^include /etc/monit.d/nlclient.monitrc$')" = 1 ] || refuse "monitrc does not include nlclient's rule once"
    [ "$(count "$nestlabs" '${STARTDAEMON} .*-a "${NLCLIENTAPP}"')" = 1 ] || refuse "nestlabs does not start nlclient on one line"
    [ "$(sed -n 1p "$nestlabs")" = '#!/bin/sh' ] || refuse "nestlabs does not begin with #!/bin/sh"
    if hooked; then
        [ "$(count "$nestlabs" '^# nest-apps: ')" = 2 ] &&
            [ "$(sed -n 2p "$nestlabs")" = "$begin" ] && [ "$(sed -n 4p "$nestlabs")" = "$end" ] ||
            refuse "nestlabs has a nest-apps block this script did not write"
    fi
    if ! nests "$rule"; then
        ours "$rule" || [ ! -s "$rule" ] || refuse "nlclient's rule is neither Nest's nor ours"
        kept_rule >/dev/null || refuse "Nest's own rule is not there, nor an original of it to put back"
    fi
}

state() { "$monit" summary 2>/dev/null | grep "'$1'" || true; }

# stand_down RULE...: monit leaves each alone, if it has it.
stand_down() {
    [ -n "$monit" ] || return 0
    for name in "$@"; do
        case $(state "$name") in '' | *'Not monitored'*) continue ;; esac
        "$monit" unmonitor "$name" || true
        tries=0
        while :; do
            case $(state "$name") in *'Not monitored'*) break ;; esac
            [ "$tries" -lt "${NEST_WAIT:-30}" ] || refuse "monit does not leave $name alone"
            tries=$((tries + 1))
            sleep 1
        done
    done
}

# A monit that runs but does not answer could hold the rule without our
# knowing.
monit_answers() {
    [ -n "$monit" ] || return 0
    [ -n "${NEST_MONIT:-}" ] || pidof monit >/dev/null || return 0
    "$monit" summary >/dev/null 2>&1 || refuse "monit does not answer"
}

# put reads the file it takes the mode from, and writes another.
# shellcheck disable=SC2094
install() {
    check
    ours "$here/nlclient.monitrc" || refuse "$here/nlclient.monitrc did not arrive whole"
    [ "$(tail -n 1 "$here/nest-launcher.init")" = "esac" ] || refuse "$here/nest-launcher.init did not arrive whole"
    monit_answers
    stand_down nlclient limits-check
    for d in $kept; do
        mkdir -p "$d"
        if ! nests "$d/nlclient.monitrc" && nests "$rule"; then
            put "$d/nlclient.monitrc" "$rule" <"$rule"
        fi
        if [ ! -s "$d/nestlabs" ] && ! hooked; then
            put "$d/nestlabs" "$nestlabs" <"$nestlabs"
        fi
    done
    if ! cmp -s "$init" "$here/nest-launcher.init" || [ ! -x "$init" ]; then
        put "$init" "$nestlabs" <"$here/nest-launcher.init"
    fi
    if [ "$(sed -n 3p "$nestlabs")" != "$hook" ]; then
        {
            sed -n 1p "$nestlabs"
            printf '%s\n' "$begin" "$hook" "$end"
            if hooked; then sed 1,4d "$nestlabs"; else sed 1d "$nestlabs"; fi
        } >"$nestlabs.hooked"
        put "$nestlabs" "$nestlabs" <"$nestlabs.hooked"
    fi
    rm -f "$nestlabs.hooked"
    cmp -s "$rule" "$here/nlclient.monitrc" || put "$rule" "$rule" <"$here/nlclient.monitrc"
}

uninstall() {
    check
    monit_answers
    stand_down nest-launcher
    if ! nests "$rule"; then
        original=$(kept_rule)
        put "$rule" "$rule" <"$original"
    fi
    # monit has let go of it, and the stock nestlabs would not end it.
    if [ -z "$root" ] && [ -x "$init" ]; then "$init" stop; fi
    if hooked; then
        sed 2,4d "$nestlabs" >"$nestlabs.unhooked"
        put "$nestlabs" "$nestlabs" <"$nestlabs.unhooked"
    fi
    rm -f "$nestlabs.unhooked"
    if [ -e "$init" ]; then
        rm -f "$init"
        wrote
    fi
}

case $what in
    check) check ;;
    install) install ;;
    uninstall) uninstall ;;
    *)
        echo "usage: $0 {check|install|uninstall} [ROOT]" >&2
        exit 2
        ;;
esac

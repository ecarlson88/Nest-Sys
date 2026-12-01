#!/bin/sh
# The init script's tests. They need Linux's /proc and a folder programs run
# from, so they run on the unit (or any Linux). Each case makes a folder of
# its own in EMPTY_FOLDER; nothing is removed.
#
#     sh init.sh INIT_SCRIPT LIB_SH EMPTY_FOLDER
set -u
init=${1:?}
# shellcheck disable=SC1090
. "${2:?}"
base=${3:?an empty folder to work in}
case $base in
    /*/*/*) ;;
    *)
        echo "$base: not deep enough to be a test folder" >&2
        exit 2
        ;;
esac
if [ ! -d "$base" ] || [ -n "$(ls -A "$base")" ]; then
    echo "$base: not an empty folder" >&2
    exit 2
fi
n=0
run() { sh "$init" "$@"; }
fresh() {
    [ "$n" = 0 ] || run stop >/dev/null 2>&1
    n=$((n + 1))
    NEST_ROOT=$base/$n
    NEST_TEST_ARGS=$NEST_ROOT/work.sh
    export NEST_ROOT NEST_TEST_ARGS
    bin=$NEST_ROOT/media/scratch/.nest-apps
    pidfile=$NEST_ROOT/var/run/nest-launcher.pid
    mkdir -p "$bin" "$NEST_ROOT/var/run" "$NEST_ROOT/tmp"
    # Copies of sh, so that /proc/PID/exe names them, running this script.
    cp "$(readlink -f /bin/sh)" "$bin/nest-launcher"
    cp "$(readlink -f /bin/sh)" "$bin/nest-app"
    echo 'trap "exit 0" TERM; while :; do sleep 1; done' >"$NEST_TEST_ARGS"
}
alive() { [ -n "$1" ] && [ -d "/proc/$1" ] && ! grep -q '^State:.*Z' "/proc/$1/status"; }
gone() { [ -n "$1" ] && ! alive "$1"; }
pid() { cat "$pidfile" 2>/dev/null; }

fresh
ok start_exits_0 run start
first=$(pid)
ok start_runs_it_and_writes_its_pid alive "$first"
is it_is_the_launcher "$(readlink "/proc/$first/exe")" "$bin/nest-launcher"
ok start_twice_exits_0 run monit_start
is start_twice_keeps_one "$(pid)" "$first"
mv "$pidfile" "$pidfile.away"
ok start_without_pid_file_exits_0 run start
is start_finds_a_running_one_without_its_pid_file "$(pid)" "$first"
ok stop_exits_0 run stop
ok stop_ends_it_within_10_s gone "$first"
no stop_removes_the_pid_file [ -e "$pidfile" ]
ok stop_with_none_running_exits_0 run stop

fresh
echo 'trap "" TERM; while :; do sleep 1; done' >"$NEST_TEST_ARGS"
run start >/dev/null 2>&1
stubborn=$(pid)
ok stop_kills_one_that_ignores_term run stop
ok stubborn_is_gone gone "$stubborn"

fresh
"$bin/nest-app" "$NEST_TEST_ARGS" </dev/null >/dev/null 2>&1 &
app=$!
sleep 1
run start >/dev/null 2>&1
ok start_stops_a_leftover_app gone "$app"
ok and_then_runs alive "$(pid)"
now=$(pid)
cp "$bin/nest-launcher" "$bin/nest-launcher.new"
mv "$bin/nest-launcher.new" "$bin/nest-launcher"
ok a_replaced_program_still_stops run stop
ok replaced_is_gone gone "$now"

fresh
sleep 300 >/dev/null 2>&1 &
other=$!
echo "$other" >"$pidfile"
run start >/dev/null 2>&1
ok a_stale_pid_is_left_alone_by_start alive "$other"
no and_a_new_one_is_written [ "$(pid)" = "$other" ]
run stop >/dev/null 2>&1
echo "$other" >"$pidfile"
run stop >/dev/null 2>&1
ok a_stale_pid_is_left_alone_by_stop alive "$other"
kill "$other"

fresh
mkdir -p "$NEST_ROOT/nestlabs/sbin"
nl=$NEST_ROOT/nestlabs/sbin/nlclient
cp "$(readlink -f /bin/sh)" "$nl"
echo 'trap "" TERM; while :; do sleep 1; done' >"$NEST_ROOT/nl.sh"
"$nl" "$NEST_ROOT/nl.sh" </dev/null >/dev/null 2>&1 &
client=$!
sleep 1
run start >/dev/null 2>&1
ok start_ends_nlclient gone "$client"
"$nl" "$NEST_ROOT/nl.sh" </dev/null >/dev/null 2>&1 &
client=$!
sleep 1
run stop >/dev/null 2>&1
ok stop_ends_nlclient gone "$client"

# Starts at once, held up by a leftover app that ignores TERM.
fresh
echo 'trap "" TERM; while :; do sleep 1; done' >"$NEST_ROOT/stuck.sh"
"$bin/nest-app" "$NEST_ROOT/stuck.sh" </dev/null >/dev/null 2>&1 &
sleep 1
run start >/dev/null 2>&1 &
one=$!
run monit_start >/dev/null 2>&1 &
two=$!
run monit_start >/dev/null 2>&1
wait "$one" "$two"
sleep 1
found=0
for p in /proc/[0-9]*; do
    [ "$(readlink "$p/exe" 2>/dev/null)" != "$bin/nest-launcher" ] || found=$((found + 1))
done
is starts_at_once_make_one "$found" 1
echo 999999 >"$NEST_ROOT/var/run/nest-launcher.lock"
began=$(date +%s)
run stop >/dev/null 2>&1
took=$(($(date +%s) - began))
ok "a_dead_scripts_lock_holds_nothing_up ($took s)" [ "$took" -lt 15 ]
no and_is_taken_down [ -e "$NEST_ROOT/var/run/nest-launcher.lock" ]

fresh
echo 'trap "" TERM; while :; do sleep 1; done' >"$NEST_TEST_ARGS"
run start >/dev/null 2>&1
"$bin/nest-app" "$NEST_TEST_ARGS" </dev/null >/dev/null 2>&1 &
sleep 1
began=$(date +%s)
run stop >/dev/null 2>&1
took=$(($(date +%s) - began))
ok "a_stuck_launcher_and_app_stop_in_25_s ($took s)" [ "$took" -lt 25 ]

fresh
mv "$bin/nest-launcher" "$bin/away"
no a_missing_program_exits_1 run start
said=$(run start 2>&1)
is and_says_so "${said##*: }" "not installed"
no an_unknown_verb_exits_1 run frobnicate
run stop >/dev/null 2>&1
done_testing

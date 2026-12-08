#!/bin/sh
# Starts a program as the apps' host simulator (no NEST_APP_DIR), checks it is
# still running after NEST_START_WAIT seconds (default 3), sends it SIGTERM and
# checks it has exited NEST_STOP_WAIT seconds (default 3) later, killing it if
# not. One line on stderr says which check failed.
#
#     sh crates/launcher/start-check.sh target/debug/timer
set -u
if [ $# -ne 1 ]; then
    echo "usage: start-check.sh PROGRAM" >&2
    exit 2
fi
program=$1
unset NEST_APP_DIR
"$program" >/dev/null 2>&1 &
pid=$!
sleep "${NEST_START_WAIT:-3}"
if ! kill -0 "$pid" 2>/dev/null; then
    wait "$pid" 2>/dev/null
    echo "start-check: $program exited at start" >&2
    exit 1
fi
kill -TERM "$pid" 2>/dev/null
sleep "${NEST_STOP_WAIT:-3}"
if kill -0 "$pid" 2>/dev/null; then
    kill -KILL "$pid" 2>/dev/null
    echo "start-check: $program did not stop on SIGTERM" >&2
    exit 1
fi
wait "$pid" 2>/dev/null
echo "start-check: $program started and stopped" >&2

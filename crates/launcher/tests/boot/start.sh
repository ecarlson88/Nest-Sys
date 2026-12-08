#!/bin/sh
# start-check.sh's tests, with stand-in programs and 1 s waits:
#
#     dash crates/launcher/tests/boot/start.sh
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/lib.sh"
check=$here/../../start-check.sh
top=$(mktemp -d) || exit 2
trap 'rm -rf "$top"' EXIT
NEST_START_WAIT=1
NEST_STOP_WAIT=1
export NEST_START_WAIT NEST_STOP_WAIT
prog() { # prog NAME BODY: a stand-in program
    printf '#!/bin/sh\n%s\n' "$2" >"$top/$1"
    chmod 755 "$top/$1"
}
prog good "trap 'exit 0' TERM; while :; do sleep 0.1; done"
prog early 'exit 1'
prog stubborn "trap '' TERM; while :; do sleep 0.1; done"
ok "a program that runs and stops on TERM passes" sh "$check" "$top/good"
no "a program that exits at start fails" sh "$check" "$top/early"
no "a program that ignores TERM fails" sh "$check" "$top/stubborn"
no "a missing program fails" sh "$check" "$top/none"
no "no argument fails" sh "$check"
is "early says it exited" "$(sh "$check" "$top/early" 2>&1 | grep -c 'exited at start')" 1
is "stubborn says it did not stop" "$(sh "$check" "$top/stubborn" 2>&1 | grep -c 'did not stop')" 1
sleep 1
is "stubborn was killed" "$(pgrep -f "$top/stubborn" | wc -l | tr -d ' ')" 0
done_testing

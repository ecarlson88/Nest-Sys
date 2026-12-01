# shellcheck shell=sh
# What the boot tests share (crates/launcher/tests/boot/*.sh).
fails=0
ran=0
ok() { # ok WHAT COMMAND...: the command should succeed
    ran=$((ran + 1))
    what=$1
    shift
    if "$@" >/dev/null 2>&1; then
        echo "ok   $what"
    else
        fails=$((fails + 1))
        echo "FAIL $what"
    fi
}
no() { # no WHAT COMMAND...: the command should fail
    ran=$((ran + 1))
    what=$1
    shift
    if "$@" >/dev/null 2>&1; then
        fails=$((fails + 1))
        echo "FAIL $what"
    else
        echo "ok   $what"
    fi
}
is() { # is WHAT GOT WANT
    ok "$1 (got '$2', want '$3')" [ "$2" = "$3" ]
}
done_testing() {
    echo "$ran checks, $fails failed"
    [ "$fails" = 0 ]
}

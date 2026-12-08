#!/bin/sh
# Publishes the apps that changed since they were last published, as CI does
# after every merge to main. Run from the repository root:
#
#     NEST_SIGNING_KEY=... NEST_BUILD=417 sh crates/launcher/publish-apps.sh [ID...]
#     sh crates/launcher/publish-apps.sh --build-only OUT [ID...]
#     NEST_SIGNING_KEY=... NEST_BUILD=417 sh crates/launcher/publish-apps.sh --publish-only OUT
#
# With IDs, those apps, each published whether it changed or not; without,
# every apps/*/ folder whose package/app.json `nest-app meta` takes and whose
# crate (apps/ID/Cargo.toml) is there. An app has changed when the catalog has
# no beta of it, or git finds changes to apps/ID, crates/nest-ui,
# crates/launcher/src/package or Cargo.lock since the commit its beta was
# packed from, or (for a stable app) the catalog's stable is older than
# app.json's version; never when that commit comes after this one. A changed
# app is built for the unit and for here, checked to start and stop
# (start-check.sh) unless app.json turns that off, packed with NEST_BUILD as
# the version's fourth number (after writing the version out to three:
# 1.2 becomes 1.2.0.417) and published as a beta, unless the catalog's beta
# is that version already (a re-run); a stable app is then packed without it
# and published as a stable. Then the packages no entry names are pruned.
#
# The builds and checks run the apps' code, which could read the key from
# this script's environment as it started (/proc/PID/environ keeps it after
# unset). So CI splits the work: --build-only, without the key, builds and
# checks the changed apps and writes to OUT each one's program for the unit
# (OUT/ID/PROGRAM), their ids (OUT/list) and the commit (OUT/commit);
# --publish-only, given OUT on another machine with the key, packs and
# publishes those programs and prunes, running nest-app and nothing else:
# no build, no check, no program of an app. It refuses an OUT built from
# another commit. With neither, the script does both, for use by hand.
#
# NEST_SIGNING_KEY is the key file's text, which goes to nest-app on stdin
# only; --build-only refuses to run with it set. GH_TOKEN, when set, is given
# to nest-app alone. NEST_BUILD is the build number. NEST_APP is the nest-app
# program (default nest-app). NEST_PUBLISH_FOLDER publishes to a folder
# instead of the release, NEST_TRUST names a public key file catalog and
# prune trust besides the built-in ones, and NEST_SKIP_BUILD takes
# build/PROGRAM-armv7 and target/debug/PROGRAM as built (both for the tests).
#
# Prints one line per app (also to $GITHUB_STEP_SUMMARY when set) and exits 1
# if any changed app failed; the others are still built or published.
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
nest_app=${NEST_APP:-nest-app}
mode=all
case ${1:-} in
    --build-only | --publish-only)
        if [ $# -lt 2 ] || [ -z "$2" ]; then
            echo "publish-apps: $1 needs a folder" >&2
            exit 2
        fi
        mode=${1#--}
        mode=${mode%-only}
        dir=$2
        shift 2
        ;;
esac
if [ "$mode" = publish ] && [ $# != 0 ]; then
    echo "publish-apps: --publish-only takes the apps from its folder's list, not as arguments" >&2
    exit 2
fi
if [ "$mode" = build ]; then
    if [ -n "${NEST_SIGNING_KEY:-}" ]; then
        echo "publish-apps: --build-only runs the apps' code, so it refuses to run with NEST_SIGNING_KEY set" >&2
        exit 2
    fi
    key=
else
    if [ -z "${NEST_SIGNING_KEY:-}" ]; then
        echo "publish-apps: NEST_SIGNING_KEY is not set" >&2
        exit 2
    fi
    key=$NEST_SIGNING_KEY
    unset NEST_SIGNING_KEY
    case ${NEST_BUILD:-} in
        '' | *[!0-9]*)
            echo "publish-apps: NEST_BUILD is not a number" >&2
            exit 2
            ;;
    esac
fi
token=${GH_TOKEN:-}
unset GH_TOKEN
work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
tab=$(printf '\t')

released() { # released COMMAND ARG...: nest-app on the release, or the folder
    if [ -n "${NEST_PUBLISH_FOLDER:-}" ]; then
        set -- "$@" --folder "$NEST_PUBLISH_FOLDER"
    fi
    if [ -n "$token" ]; then
        GH_TOKEN=$token "$nest_app" "$@"
    else
        "$nest_app" "$@"
    fi
}
trusting() { # trusting COMMAND ARG...: released, also trusting NEST_TRUST
    if [ -n "${NEST_TRUST:-}" ]; then
        set -- "$@" --trust "$NEST_TRUST"
    fi
    released "$@"
}
keyed() { # keyed COMMAND ARG...: nest-app COMMAND, given the key on stdin
    printf '%s\n' "$key" | "$@" --sign -
}
reason() { # the first line of the last error, without nest-app's name
    sed -n '1{s/^nest-app: //;s/^start-check: //;p;}' "$work/error"
}
entry() { # entry ID CHANNEL FIELD: a field of the catalog's entry
    awk -F '\t' -v id="$1" -v channel="$2" -v field="$3" '$1 == id && $3 == channel { print $field }' "$work/catalog"
}
padded() { # padded VERSION: written out to three numbers, as pack does before the build number
    awk -v v="$1" 'BEGIN { n = split(v, x, "."); printf "%d.%d.%d\n", x[1], (n > 1 ? x[2] : 0), (n > 2 ? x[3] : 0) }'
}
older() { # older A B: version A comes before version B, a missing number counting as 0
    awk -v a="$1" -v b="$2" 'BEGIN {
        split(a, x, "."); split(b, y, ".")
        for (i = 1; i <= 4; i++) if (x[i] + 0 != y[i] + 0) exit !(x[i] + 0 < y[i] + 0)
        exit 1
    }'
}
commit_of() { # commit_of ID: the full commit the catalog's beta of ID was packed from
    set -- "$(entry "$1" beta 6)"
    set -- "${1##* }"
    case $1 in
        '' | *[!0-9a-f]*) return 1 ;;
    esac
    git rev-parse --verify --quiet --end-of-options "$1^{commit}"
}
note() {
    echo "$1" >>"$work/summary"
}
failed=0
fail() {
    note "$id: failed ($1)"
    failed=1
}
skip() { # skip REASON: an app that does not fit; a failure for one --build-only listed
    if [ "$mode" = publish ]; then
        fail "$1"
    else
        note "$id: skipped ($1)"
    fi
}

if ! trusting catalog >"$work/catalog" 2>"$work/error"; then
    if [ "$(reason)" = "nothing is published" ]; then
        : >"$work/catalog"
    else
        echo "publish-apps: the catalog: $(reason)" >&2
        exit 1
    fi
fi
named=$#
if [ "$mode" = publish ]; then
    if [ "$(cat "$dir/commit" 2>/dev/null)" != "$(git rev-parse HEAD)" ]; then
        echo "publish-apps: $dir was not built from this commit" >&2
        exit 2
    fi
    if [ ! -f "$dir/list" ]; then
        echo "publish-apps: $dir has no list" >&2
        exit 2
    fi
    while read -r id; do
        set -- "$@" "$id"
    done <"$dir/list"
elif [ $# = 0 ]; then
    for folder in apps/*/; do
        [ -d "$folder" ] || continue
        folder=${folder%/}
        set -- "$@" "${folder#apps/}"
    done
fi
if [ "$mode" = build ]; then
    mkdir -p "$dir" && git rev-parse HEAD >"$dir/commit" && : >"$dir/list" || exit 2
fi
: >"$work/summary"
for id; do
    folder=apps/$id
    case $id in
        '' | -* | *[!a-z0-9-]*)
            skip "not an app id"
            continue
            ;;
    esac
    if ! line=$("$nest_app" meta "$folder/package" 2>"$work/error"); then
        skip "$(reason)"
        continue
    fi
    IFS=$tab read -r meta_id version channel program check <<END
$line
END
    if [ "$meta_id" != "$id" ]; then
        skip "app.json's id is $meta_id"
        continue
    fi
    stable=$(entry "$id" stable 4)
    stable_due=
    if [ "$channel" = stable ] && { [ -z "$stable" ] || older "$stable" "$version"; }; then
        stable_due=1
    fi
    if [ "$mode" = publish ]; then
        # Built and checked by --build-only; packed as bin/PROGRAM, the name
        # app.json's exec gives.
        built=$dir/$id/$program
        if [ ! -f "$built" ]; then
            fail "no $built"
            continue
        fi
    else
        crate=
        if [ -f "$folder/Cargo.toml" ]; then
            crate=$(sed -n 's/^name *= *"\(.*\)".*/\1/p' "$folder/Cargo.toml" | head -n 1)
        fi
        if [ -z "$crate" ]; then
            skip "no crate in $folder"
            continue
        fi
        commit=
        if [ "$named" = 0 ]; then
            commit=$(commit_of "$id") || commit=
        fi
        # A beta packed from a later commit than this one: publishing would put
        # older code out as the newest version.
        if [ -n "$commit" ] && [ "$commit" != "$(git rev-parse HEAD)" ] &&
            git merge-base --is-ancestor HEAD "$commit" 2>/dev/null; then
            note "$id: unchanged"
            continue
        fi
        if [ -n "$commit" ] && [ -z "$stable_due" ] && git diff --quiet "$commit" HEAD -- "$folder" \
            crates/nest-ui crates/launcher/src/package Cargo.lock 2>/dev/null; then
            note "$id: unchanged"
            continue
        fi

        unit=build/$program-armv7
        host=${CARGO_TARGET_DIR:-target}/debug/$program
        if [ -z "${NEST_SKIP_BUILD:-}" ]; then
            if ! sh "$here/build-unit.sh" "$crate" "$program" >/dev/null; then
                fail "the build for the unit failed"
                continue
            fi
            if [ "$check" = check ] && ! cargo build --locked -p "$crate" --bin "$program"; then
                fail "the build for here failed"
                continue
            fi
        fi
        if [ "$check" = check ] && ! sh "$here/start-check.sh" "$host" 2>"$work/error"; then
            fail "$(reason)"
            continue
        fi
        # Packed as bin/PROGRAM, the name app.json's exec gives.
        if [ "$mode" = build ]; then
            built=$dir/$id/$program
        else
            built=$work/$id/$program
        fi
        mkdir -p "${built%/*}"
        if ! cp "$unit" "$built" 2>"$work/error"; then
            fail "$(reason)"
            continue
        fi
        if [ "$mode" = build ]; then
            echo "$id" >>"$dir/list"
            note "$id: built"
            continue
        fi
    fi
    beta=$(padded "$version").$NEST_BUILD
    # A re-run of a run whose beta was published and whose stable was not
    # has the same build number: the beta is there, the stable is still due.
    done_beta=
    if [ "$(entry "$id" beta 4)" = "$beta" ]; then
        done_beta=1
    else
        file=$work/$id-$beta.nestapp
        if ! keyed "$nest_app" pack "$folder/package" --program "$built" --build "$NEST_BUILD" \
            -o "$file" >/dev/null 2>"$work/error"; then
            fail "pack: $(reason)"
            continue
        fi
        if ! keyed released publish "$file" --channel beta >/dev/null 2>"$work/error"; then
            fail "publish $beta: $(reason)"
            continue
        fi
    fi
    if [ -z "$stable_due" ]; then
        if [ -n "$done_beta" ]; then
            note "$id: $beta beta already published"
        else
            note "$id: published $beta beta"
        fi
        continue
    fi
    if [ -n "$done_beta" ]; then
        published="$beta beta already"
    else
        published="published $beta beta"
    fi
    file=$work/$id-$version.nestapp
    if ! keyed "$nest_app" pack "$folder/package" --program "$built" -o "$file" \
        >/dev/null 2>"$work/error"; then
        fail "$published; pack $version: $(reason)"
        continue
    fi
    if ! keyed released publish "$file" --channel stable >/dev/null 2>"$work/error"; then
        fail "$published; publish $version stable: $(reason)"
        continue
    fi
    if [ -n "$done_beta" ]; then
        note "$id: published $version stable ($published)"
    else
        note "$id: published $beta beta, $version stable"
    fi
done

if [ "$mode" != build ] && ! trusting prune >/dev/null 2>"$work/error" &&
    [ "$(reason)" != "nothing is published" ]; then
    note "prune: failed ($(reason))"
    failed=1
fi
cat "$work/summary"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    cat "$work/summary" >>"$GITHUB_STEP_SUMMARY"
fi
exit "$failed"

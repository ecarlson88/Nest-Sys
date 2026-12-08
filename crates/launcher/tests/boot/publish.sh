#!/bin/sh
# publish-apps.sh's tests, in a git repository of stand-in apps whose
# programs are shell scripts, publishing to a folder with a key made here.
# The stand-in programs note their environment variables when they run; that
# the key is not among them does not keep it from them (/proc/PID/environ),
# which is why CI publishes with --build-only and --publish-only.
# They need nest-app built first:
#
#     cargo build -p launcher --bin nest-app
#     dash crates/launcher/tests/boot/publish.sh
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$here/lib.sh"
script=$here/../../publish-apps.sh
nest_app=$(CDPATH= cd -- "$here/../../../.." && pwd)/target/debug/nest-app
if [ ! -x "$nest_app" ]; then
    echo "no $nest_app: cargo build -p launcher --bin nest-app" >&2
    exit 2
fi
top=$(mktemp -d) || exit 2
trap 'rm -rf "$top"' EXIT
repo=$top/repo
mkdir -p "$top/key" "$top/out" "$top/bin"
"$nest_app" keygen "$top/key/key" >/dev/null || exit 2
NEST_SIGNING_KEY=$(cat "$top/key/key")
NEST_TRUST=$top/key/key.pub
NEST_PUBLISH_FOLDER=$top/site
NEST_APP=$nest_app
NEST_SKIP_BUILD=1
NEST_START_WAIT=1
NEST_STOP_WAIT=1
TMPDIR=$top/tmp
mkdir "$TMPDIR"
GH_TOKEN=gh-token-for-the-test
export NEST_SIGNING_KEY NEST_TRUST NEST_PUBLISH_FOLDER NEST_APP NEST_SKIP_BUILD NEST_START_WAIT NEST_STOP_WAIT TMPDIR GH_TOKEN
# A nest-app whose publish notes the GH_TOKEN it was given, copies the package
# into the folder and then fails.
cat >"$top/bin/failing-nest-app" <<'END'
#!/bin/sh
if [ "$1" = publish ]; then
    echo "${GH_TOKEN:-}" >>"$NEST_TEST_TOKEN_SEEN"
    cp "$2" "$NEST_PUBLISH_FOLDER/"
    exit 1
fi
exec "$NEST_TEST_REAL" "$@"
END
chmod 755 "$top/bin/failing-nest-app"
# A nest-app whose publish fails for the stable channel only.
cat >"$top/bin/stable-failing-nest-app" <<'END'
#!/bin/sh
if [ "$1" = publish ]; then
    for arg; do
        if [ "$arg" = stable ]; then
            echo "nest-app: no stable today" >&2
            exit 1
        fi
    done
fi
exec "$NEST_TEST_REAL" "$@"
END
chmod 755 "$top/bin/stable-failing-nest-app"
# A cargo that notes it was run, to show --publish-only builds nothing.
printf '#!/bin/sh\necho "$*" >>"%s"\nexit 1\n' "$top/out/cargo" >"$top/bin/cargo"
chmod 755 "$top/bin/cargo"
NEST_TEST_REAL=$nest_app
NEST_TEST_TOKEN_SEEN=$top/token-seen
export NEST_TEST_REAL NEST_TEST_TOKEN_SEEN

app() { # app ID APP_JSON: a crate under apps/ID with package/app.json
    mkdir -p "$repo/apps/$1/src" "$repo/apps/$1/package"
    printf '[package]\nname = "%s"\nversion = "0.1.0"\n' "$1" >"$repo/apps/$1/Cargo.toml"
    echo 'fn main() {}' >"$repo/apps/$1/src/main.rs"
    [ -z "$2" ] || echo "$2" >"$repo/apps/$1/package/app.json"
}
program() { # program NAME: the stand-in for the unit's build and the host's, noting its environment
    mkdir -p "$repo/build" "$repo/target/debug"
    for file in "$repo/build/$1-armv7" "$repo/target/debug/$1"; do
        printf '#!/bin/sh\nenv >>"%s"\n%s\n' "$top/out/env" "trap 'exit 0' TERM; while :; do sleep 0.1; done" >"$file"
        chmod 755 "$file"
    done
}
commit() { # commit MESSAGE
    git -C "$repo" add -A apps && git -C "$repo" -c user.name=t -c user.email=t@t commit -qm "$1"
}
change() { # change ID: commits a change to the app's code
    echo "// $NEST_BUILD" >>"$repo/apps/$1/src/main.rs"
    commit "change $1"
}
runs=0
publish() { # publish [ID...]: runs the script in the repository, notes its output and exit
    runs=$((runs + 1))
    out=$top/out/$runs
    (cd "$repo" && sh "$script" "$@") >"$out" 2>&1
    status=$?
}
entry() { # entry ID CHANNEL: the published version
    "$nest_app" catalog --trust "$NEST_TRUST" --folder "$NEST_PUBLISH_FOLDER" 2>/dev/null |
        awk -F '\t' -v id="$1" -v channel="$2" '$1 == id && $3 == channel { print $4 }'
}
serial() {
    "$nest_app" catalog --trust "$NEST_TRUST" --folder "$NEST_PUBLISH_FOLDER" 2>/dev/null | sed -n 's/^serial //p'
}
said() { # said LINE: the last run's output has the line
    grep -qxF -- "$1" "$out"
}

mkdir -p "$repo"
git -C "$repo" init -q -b main
printf 'build/\ntarget/\n' >"$repo/.gitignore"
git -C "$repo" add .gitignore
app one '{ "id": "one", "name": "One", "version": "0.1.0", "exec": "bin/one" }'
app two '{ "id": "two", "name": "Two", "version": "0.2.0", "exec": "bin/two", "channel": "stable",
  "ci": { "start_check": false } }'
app three '{ "id": "three", "name": "Three", "version": "0.3", "exec": "bin/three", "channel": "stable",
  "ci": { "start_check": false } }'
app odd '{ "id": "odd", "name": "Odd", "version": "0.1.0", "exec": "lib/odd" }'
app empty ''
program one
program two
program three
commit apps

first_run_publishes_every_app_that_fits() {
    GITHUB_STEP_SUMMARY=$top/summary NEST_BUILD=1 publish
    is "first run exits 0" "$status" 0
    is "one is a beta" "$(entry one beta)" 0.1.0.1
    is "one is no stable" "$(entry one stable)" ""
    is "two is a beta" "$(entry two beta)" 0.2.0.1
    is "two is a stable" "$(entry two stable)" 0.2.0
    ok "the summary says one was published" said "one: published 0.1.0.1 beta"
    ok "the summary says two was published" said "two: published 0.2.0.1 beta, 0.2.0 stable"
    is "a two-number version is written out to three before the build" "$(entry three beta)" 0.3.0.1
    is "three is a stable as written" "$(entry three stable)" 0.3
    ok "the summary gives three's beta as published" said "three: published 0.3.0.1 beta, 0.3 stable"
    ok "the summary goes to the step summary" grep -qF "two: published 0.2.0.1 beta, 0.2.0 stable" "$top/summary"
}

an_app_that_does_not_fit_is_skipped() {
    is "odd is not published" "$(entry odd beta)" ""
    ok "odd is skipped" grep -q '^odd: skipped (.*exec' "$out"
    ok "empty is skipped" grep -q '^empty: skipped (' "$out"
}

an_unchanged_app_is_not_published_again() {
    before=$(serial)
    NEST_BUILD=2 publish
    is "an unchanged run exits 0" "$status" 0
    ok "one is unchanged" said "one: unchanged"
    ok "two is unchanged" said "two: unchanged"
    is "the catalog is untouched" "$(serial)" "$before"
}

a_change_publishes_a_new_beta() {
    NEST_BUILD=3 change one
    NEST_BUILD=3 publish
    is "a run with a change exits 0" "$status" 0
    is "one is the new beta" "$(entry one beta)" 0.1.0.3
    ok "two is still unchanged" said "two: unchanged"
    is "two's beta stays" "$(entry two beta)" 0.2.0.1
}

a_missing_version_number_counts_as_0() {
    sed 's/"0\.3"/"0.3.0"/' "$repo/apps/three/package/app.json" >"$top/app.json"
    mv "$top/app.json" "$repo/apps/three/package/app.json"
    commit "three at 0.3.0"
    NEST_BUILD=3 publish
    is "a run with the stable's version written longer exits 0" "$status" 0
    ok "three's stable 0.3 is not older than 0.3.0" said "three: published 0.3.0.3 beta"
    is "three's stable stays" "$(entry three stable)" 0.3
}

a_failed_run_is_caught_up_by_the_next() {
    NEST_BUILD=4 change one
    NEST_BUILD=4 NEST_APP=$top/bin/failing-nest-app publish
    is "a failed publish exits 1" "$status" 1
    ok "the summary says one failed" grep -q '^one: failed (' "$out"
    is "one's beta stays" "$(entry one beta)" 0.1.0.3
    ok "nest-app's publish was given GH_TOKEN" grep -qxF "$GH_TOKEN" "$NEST_TEST_TOKEN_SEEN"
    NEST_BUILD=5 publish
    is "the next run exits 0" "$status" 0
    is "the next run publishes one" "$(entry one beta)" 0.1.0.5
}

named_apps_are_published_unchanged_or_not() {
    NEST_BUILD=6 publish one
    is "a named run exits 0" "$status" 0
    is "one is published again" "$(entry one beta)" 0.1.0.6
    no "two is not looked at" grep -q '^two:' "$out"
}

an_older_commit_is_not_published_over_a_newer_one() {
    NEST_BUILD=7 change one
    NEST_BUILD=7 publish
    is "one is published at the newer commit" "$(entry one beta)" 0.1.0.7
    before=$(serial)
    git -C "$repo" checkout -q HEAD~1
    NEST_BUILD=8 publish
    git -C "$repo" checkout -q main
    is "a run at an older commit exits 0" "$status" 0
    ok "one is unchanged at the older commit" said "one: unchanged"
    is "one's newer beta stays" "$(entry one beta)" 0.1.0.7
    is "the catalog is untouched at the older commit" "$(serial)" "$before"
}

a_rerun_publishes_the_stable_its_first_run_did_not() {
    sed 's/"0\.2\.0"/"0.2.1"/' "$repo/apps/two/package/app.json" >"$top/app.json"
    mv "$top/app.json" "$repo/apps/two/package/app.json"
    commit "two at 0.2.1"
    NEST_BUILD=9 NEST_APP=$top/bin/stable-failing-nest-app publish
    is "a run whose stable fails exits 1" "$status" 1
    is "its beta is published" "$(entry two beta)" 0.2.1.9
    is "its stable is not" "$(entry two stable)" 0.2.0
    NEST_BUILD=9 publish
    is "the re-run, with the same build number, exits 0" "$status" 0
    ok "the re-run says it published the stable only" said "two: published 0.2.1 stable (0.2.1.9 beta already)"
    is "the re-run publishes the stable" "$(entry two stable)" 0.2.1
    is "the beta stays" "$(entry two beta)" 0.2.1.9
}

build_only_publishes_nothing_and_lists_what_it_built() {
    NEST_BUILD=10 change one
    before=$(serial)
    NEST_SIGNING_KEY= publish --build-only "$top/built"
    is "a build-only run exits 0" "$status" 0
    ok "it says one was built" said "one: built"
    ok "it says two is unchanged" said "two: unchanged"
    is "it lists the changed app alone" "$(cat "$top/built/list")" one
    ok "it keeps one's program for the unit" test -x "$top/built/one/one"
    is "it notes the commit" "$(cat "$top/built/commit")" "$(git -C "$repo" rev-parse HEAD)"
    is "it publishes nothing" "$(serial)" "$before"
}

build_only_refuses_to_run_with_the_key() {
    publish --build-only "$top/keyed"
    is "a build-only run given the key exits 2" "$status" 2
    no "it builds nothing" test -e "$top/keyed"
}

publish_only_runs_no_build_and_no_app() {
    lines=$(wc -l <"$top/out/env")
    PATH=$top/bin:$PATH NEST_SKIP_BUILD= NEST_BUILD=10 publish --publish-only "$top/built"
    is "a publish-only run exits 0" "$status" 0
    is "it publishes the built app's beta" "$(entry one beta)" 0.1.0.10
    ok "it says so" said "one: published 0.1.0.10 beta"
    no "it looks at no other app" grep -q '^two:' "$out"
    is "it runs no app's program" "$(wc -l <"$top/out/env")" "$lines"
    no "it runs no build" test -e "$top/out/cargo"
}

publish_only_refuses_another_commits_build() {
    NEST_BUILD=11 change one
    before=$(serial)
    NEST_BUILD=11 publish --publish-only "$top/built"
    is "a publish-only run of another commit's build exits 2" "$status" 2
    is "it publishes nothing" "$(serial)" "$before"
}

the_key_is_never_written_or_printed() {
    ok "an app's check ran" test -s "$top/out/env"
    no "no output and no app's environment variables hold the key" grep -rqF -- "$NEST_SIGNING_KEY" "$top/out"
    no "no app's environment variables hold GH_TOKEN" grep -qF -- "$GH_TOKEN" "$top/out/env"
    no "no file holds the key" grep -rqF --exclude-dir=key -- "$NEST_SIGNING_KEY" "$top"
    is "the temporary folder is left empty" "$(find "$TMPDIR" -mindepth 1 | wc -l | tr -d ' ')" 0
}

first_run_publishes_every_app_that_fits
an_app_that_does_not_fit_is_skipped
an_unchanged_app_is_not_published_again
a_change_publishes_a_new_beta
a_missing_version_number_counts_as_0
a_failed_run_is_caught_up_by_the_next
named_apps_are_published_unchanged_or_not
an_older_commit_is_not_published_over_a_newer_one
a_rerun_publishes_the_stable_its_first_run_did_not
build_only_publishes_nothing_and_lists_what_it_built
build_only_refuses_to_run_with_the_key
publish_only_runs_no_build_and_no_app
publish_only_refuses_another_commits_build
the_key_is_never_written_or_printed
done_testing

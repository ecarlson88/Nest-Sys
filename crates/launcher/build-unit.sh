#!/bin/sh
# The launcher for the thermostat: a static ARMv7 binary into
# build/nest-launcher-armv7, built as nestlocal is (cargo-zigbuild, the
# thermostat profile; BUILDING.md lists the tools). Without cargo-zigbuild,
# plain cargo links it with Rust's own lld, and ring (its TLS) then needs a C
# compiler for the target in CC_armv7_unknown_linux_musleabihf.
#
#     sh crates/launcher/build-unit.sh
#
# With a package and a program, builds that app instead, into
# build/PROGRAM-armv7:
#
#     sh crates/launcher/build-unit.sh timer timer
set -eu
package=${1:-launcher}
program=${2:-nest-launcher}
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
target=armv7-unknown-linux-musleabihf
target_dir=${SURFACE_TARGET_DIR:-.work/surface-target}
build=build
if command -v cargo-zigbuild >/dev/null; then
    build=zigbuild
else
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
fi
cargo $build --locked -p "$package" --bin "$program" --profile thermostat --target "$target" --target-dir "$target_dir"
mkdir -p build
cp "$target_dir/$target/thermostat/$program" "build/$program-armv7"
echo "build/$program-armv7"

#!/bin/sh
# nest-surface for the thermostat: a static ARMv7 binary into
# build/nest-surface-armv7, built as nestlocal is (cargo-zigbuild, the
# thermostat profile; BUILDING.md lists the tools). Without cargo-zigbuild,
# plain cargo links it with Rust's own lld (as on Windows).
#
#     sh apps/qsys/surface/build-unit.sh
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
cd "$root"
target=armv7-unknown-linux-musleabihf
target_dir=${SURFACE_TARGET_DIR:-.work/surface-target}
command -v rustup >/dev/null && rustup target add "$target" >/dev/null 2>&1 || true
build=build
if command -v cargo-zigbuild >/dev/null; then
    build=zigbuild
else
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
    export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="-Clinker-flavor=ld.lld -Clink-self-contained=yes"
fi
cargo $build --locked -p surface --bin nest-surface --profile thermostat --target "$target" --target-dir "$target_dir"
mkdir -p build
cp "$target_dir/$target/thermostat/nest-surface" build/nest-surface-armv7
echo "build/nest-surface-armv7"

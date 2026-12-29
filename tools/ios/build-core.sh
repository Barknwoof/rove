#!/usr/bin/env bash
# Builds the Rust core for iPhone and simulator and its Swift bindings into target/uniffi/ios, where
# apps/ios/project.yml expects them: RoveCore.xcframework and RoveBindings.swift. Needs a Mac with Xcode.
# Usage: tools/ios/build-core.sh [--debug] [--simulator-only]
# Rust targets: rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
# The deployment target of apps/ios/project.yml. SQLite is C and reads it as well.
export IPHONEOS_DEPLOYMENT_TARGET=17.0
out=target/uniffi/ios
cargo_target="${CARGO_TARGET_DIR:-target}"

profile=release
device=(aarch64-apple-ios)
for argument in "$@"; do
  case "$argument" in
    --debug) profile=debug ;;
    --simulator-only) device=() ;;
    *) echo "unknown option: $argument" >&2 && exit 2 ;;
  esac
done
simulators=(aarch64-apple-ios-sim x86_64-apple-ios)

options=(--locked -p rove-ffi)
[[ "$profile" == debug ]] || options+=(--release)
# The older Bash of macOS takes an empty array for an unset variable, hence the `+`.
for target in ${device[@]+"${device[@]}"} "${simulators[@]}"; do
  cargo rustc --lib --crate-type staticlib "${options[@]}" --target "$target"
done

rm -rf "$out"
mkdir -p "$out/generated" "$out/headers" "$out/simulator"
library() { echo "$cargo_target/$1/$profile/librove_ffi.a"; }

cargo run --locked -p rove-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --language swift --no-format --out-dir "$out/generated" "$(library "${simulators[0]}")"
mv "$out/generated/RoveBindings.swift" "$out/"
mv "$out/generated/RoveBindingsFFI.h" "$out/headers/"
# Xcode looks for a module map of exactly this name.
mv "$out/generated/RoveBindingsFFI.modulemap" "$out/headers/module.modulemap"
rmdir "$out/generated"

# An XCFramework holds one library for each platform, and the simulator is one platform with two processors.
lipo -create "$(library "${simulators[0]}")" "$(library "${simulators[1]}")" -output "$out/simulator/librove_ffi.a"
arguments=(-library "$out/simulator/librove_ffi.a" -headers "$out/headers")
for target in ${device[@]+"${device[@]}"}; do
  arguments+=(-library "$(library "$target")" -headers "$out/headers")
done
xcodebuild -create-xcframework "${arguments[@]}" -output "$out/RoveCore.xcframework"
rm -r "$out/simulator" "$out/headers"
echo "The core ($profile) is in $out"

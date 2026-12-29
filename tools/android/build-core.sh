#!/usr/bin/env bash
# Builds the Rust core for Android and its Kotlin bindings into target/uniffi/android, where apps/android expects them.
# Usage: tools/android/build-core.sh [--debug] [abi ...]      The default is arm64-v8a and x86_64.
# Needs an NDK, from ANDROID_NDK_HOME, ANDROID_NDK_LATEST_HOME or the newest one below ANDROID_HOME/ndk, and the Rust
# targets: rustup target add aarch64-linux-android x86_64-linux-android
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
# The minSdk of apps/android.
api=26
out=target/uniffi/android

profile=release
abis=()
for argument in "$@"; do
  case "$argument" in
    --debug) profile=debug ;;
    -*) echo "unknown option: $argument" >&2 && exit 2 ;;
    *) abis+=("$argument") ;;
  esac
done
((${#abis[@]})) || abis=(arm64-v8a x86_64)

ndk="${ANDROID_NDK_HOME:-${ANDROID_NDK_LATEST_HOME:-}}"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$ndk" && -d "$sdk/ndk" ]]; then
  ndk="$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)"
fi
[[ -d "$ndk/toolchains/llvm/prebuilt" ]] || { echo "no Android NDK found, set ANDROID_NDK_HOME" >&2 && exit 1; }
# There is one directory, named after the system that the NDK is for.
tools="$(find "$ndk/toolchains/llvm/prebuilt" -mindepth 1 -maxdepth 1 -type d | head -n 1)/bin"

options=(--locked -p rove-ffi)
[[ "$profile" == debug ]] || options+=(--release)
cargo_target="${CARGO_TARGET_DIR:-target}"
rm -rf "$out"

library=
for abi in "${abis[@]}"; do
  case "$abi" in
    arm64-v8a) target=aarch64-linux-android clang=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android clang=x86_64-linux-android ;;
    armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
    *) echo "unknown ABI: $abi" >&2 && exit 2 ;;
  esac
  variable="${target//-/_}"
  # Not ${variable^^}, which the older Bash of macOS does not know.
  upper="$(tr '[:lower:]' '[:upper:]' <<<"$variable")"
  linker="$tools/$clang$api-clang"
  # On Windows the NDK has a script beside the shell version.
  [[ ! -f "$linker.cmd" ]] || linker="$linker.cmd"
  # Android 15 devices can use pages of 16 KiB. NDKs before r28 do not align for them on their own.
  env "CC_$variable=$linker" "AR_$variable=$tools/llvm-ar" \
    "CARGO_TARGET_${upper}_LINKER=$linker" \
    "CARGO_TARGET_${upper}_RUSTFLAGS=-Clink-arg=-Wl,-z,max-page-size=16384" \
    cargo rustc --lib --crate-type cdylib "${options[@]}" --target "$target"
  library="$cargo_target/$target/$profile/librove_ffi.so"
  mkdir -p "$out/jniLibs/$abi"
  cp "$library" "$out/jniLibs/$abi/"
done

# The interface is the same in every library. Debug, because this tool runs only once.
cargo run --locked -p rove-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --language kotlin --no-format --out-dir "$out/kotlin" "$library"
echo "The core for ${abis[*]} ($profile) is in $out"

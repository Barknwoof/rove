#!/usr/bin/env bash
# Builds Rove.app for Apple silicon and Intel, and a disk image with it, into target/packages. Not signed by a
# developer: it has only the ad-hoc signature without which Apple silicon refuses to run a program. Needs Xcode's
# command line tools, CMake and the notices from packaging/notices/generate.sh.
# Usage: packaging/macos/build.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
[[ -f target/notices/THIRD-PARTY-NOTICES.txt ]] || { echo "run packaging/notices/generate.sh first" >&2 && exit 1; }
eval "$(packaging/version.sh)"
# The same as LSMinimumSystemVersion.
export MACOSX_DEPLOYMENT_TARGET=11.0

targets=(aarch64-apple-darwin x86_64-apple-darwin)
binaries=()
rustup target add "${targets[@]}"
for target in "${targets[@]}"; do
  cargo build --release --locked -p rove-desktop --target "$target"
  binaries+=("target/$target/release/rove-desktop")
done

out=target/packages
work=target/macos-package
app="$work/image/Rove.app"
rm -rf "$work" "$out"/Rove*
mkdir -p "$out" "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/Rove"
strip -x "$app/Contents/MacOS/Rove"
cp target/notices/* "$app/Contents/Resources/"

plist="$app/Contents/Info.plist"
cp packaging/macos/Info.plist "$plist"
plutil -replace CFBundleShortVersionString -string "$ROVE_VERSION" "$plist"
plutil -replace CFBundleVersion -string "$ROVE_BUILD" "$plist"
plutil -lint "$plist"

icons="$work/Rove.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" packaging/icon/rove-macos-1024.png --out "$icons/icon_${size}x$size.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" packaging/icon/rove-macos-1024.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil --convert icns --output "$app/Contents/Resources/Rove.icns" "$icons"

codesign --force --sign - "$app"
codesign --verify --strict --verbose=2 "$app"

ln -s /Applications "$work/image/Applications"
image="$out/Rove-$ROVE_VERSION-build$ROVE_BUILD-macos-universal.dmg"
# hdiutil sometimes reports "Resource busy" on the build machines and succeeds when asked again.
for attempt in 1 2 3; do
  hdiutil create -volname Rove -srcfolder "$work/image" -fs HFS+ -format UDZO -ov "$image" && break
  [[ "$attempt" != 3 ]] || exit 1
  sleep 5
done
ls -l "$out"

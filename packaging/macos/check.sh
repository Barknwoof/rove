#!/usr/bin/env bash
# Installs Rove from the disk image into /Applications, starts it, quits it and removes it. Made for a throwaway Mac,
# such as a GitHub runner: it stops if Rove is already there.
# Usage: packaging/macos/check.sh <image.dmg> <folder for the screenshot>
set -euo pipefail

image="$1"
shots="$2"
app=/Applications/Rove.app
[[ ! -e "$app" ]] || { echo "$app exists already, so nothing was done" >&2 && exit 2; }
data="$(mktemp -d)"
mount="$(mktemp -d)"

hdiutil attach "$image" -nobrowse -readonly -mountpoint "$mount"
ditto "$mount/Rove.app" "$app"
hdiutil detach "$mount"
codesign --verify --strict "$app"
lipo "$app/Contents/MacOS/Rove" -verify_arch arm64 x86_64
[[ -s "$app/Contents/Resources/THIRD-PARTY-NOTICES.txt" ]] || { echo "the notices are missing" >&2 && exit 1; }
# Nothing from Homebrew or the build machine.
if otool -L "$app/Contents/MacOS/Rove" | grep '^\s' | grep -v -E '^\s+(/usr/lib/|/System/Library/)'; then
  echo "the program needs a library that is not part of macOS" >&2
  exit 1
fi

open -n --env ROVE_DATA_DIR="$data" "$app"
for _ in {1..30}; do
  [[ -f "$data/rove.db" ]] && pgrep -x Rove >/dev/null && break
  sleep 1
done
[[ -f "$data/rove.db" ]] || { echo "no library after 30 seconds" >&2 && exit 1; }

# Window titles need a permission, but the owner and the size do not.
cat >"$data/window.swift" <<'SWIFT'
import CoreGraphics
import Foundation
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
let found = windows.contains { window in
    let bounds = window[kCGWindowBounds as String] as? [String: Double] ?? [:]
    return window[kCGWindowOwnerName as String] as? String == "Rove" && (bounds["Height"] ?? 0) > 200
}
exit(found ? 0 : 1)
SWIFT
swiftc -o "$data/window" "$data/window.swift"
sleep 3
"$data/window" || { echo "Rove shows no window" >&2 && exit 1; }
screencapture -x "$shots/macos-$(uname -m).png" || echo "no screenshot"

pkill -x Rove
for _ in {1..10}; do
  pgrep -x Rove >/dev/null || break
  sleep 1
done
rm -r "$app"
[[ -f "$data/rove.db" ]] || { echo "the library is gone" >&2 && exit 1; }
echo "installed, started and removed on macOS $(sw_vers -productVersion), $(uname -m)"

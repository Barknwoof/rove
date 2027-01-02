#!/usr/bin/env bash
# Draws the icon files again from rove.svg. Run it after a change to the drawing and commit what it writes.
# Needs rsvg-convert (librsvg) and ImageMagick.
# Usage: packaging/icon/render.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

rsvg-convert --width 256 --height 256 rove.svg --output rove-256.png
# macOS expects a margin around the tile, so that all icons in the Dock have one size.
sed 's/viewBox="[^"]*"/viewBox="0 0 1024 1024"/' rove.svg >"$scratch/macos.svg"
rsvg-convert --width 1024 --height 1024 "$scratch/macos.svg" --output rove-macos-1024.png

images=()
for size in 16 24 32 48 64 256; do
  rsvg-convert --width "$size" --height "$size" rove.svg --output "$scratch/$size.png"
  images+=("$scratch/$size.png")
done
convert "${images[@]}" rove.ico

#!/usr/bin/env bash
# Installs a package on a clean system, starts Rove in a virtual display, and removes the package again.
# Made for a throwaway container with Debian, Ubuntu or Fedora, as root.
# Usage: packaging/linux/check.sh <package.deb or package.rpm> <folder for the screenshot>
set -euo pipefail

package="$(realpath "$1")"
shots="$(realpath "$2")"
data="$(mktemp -d)"

case "$package" in
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    apt-get install -y -q --no-install-recommends "$package"
    ;;
  *.rpm) dnf install -y -q --setopt=install_weak_deps=False "$package" ;;
  *) echo "not a package: $package" >&2 && exit 2 ;;
esac

# Before anything else is installed, which could bring what the package forgot to ask for.
if ldd /usr/bin/rove | grep 'not found'; then exit 1; fi
libraries="$(ldconfig -p)"
for soname in libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6 libxkbcommon.so.0 libxkbcommon-x11.so.0 \
  libwayland-client.so.0 libEGL.so.1 libGL.so.1; do
  grep -q "$soname" <<<"$libraries" || { echo "the package does not bring $soname" >&2 && exit 1; }
done
[[ -s /usr/share/doc/rove/THIRD-PARTY-NOTICES.txt ]] || { echo "the notices are missing" >&2 && exit 1; }

case "$package" in
  *.deb) apt-get install -y -q --no-install-recommends xvfb xauth xdotool imagemagick desktop-file-utils fonts-dejavu-core ;;
  *.rpm) dnf install -y -q xorg-x11-server-Xvfb xdotool ImageMagick desktop-file-utils dejavu-sans-fonts ;;
esac
desktop-file-validate /usr/share/applications/app.rove.Rove.desktop

export DISPLAY=:99 ROVE_DATA_DIR="$data"
Xvfb "$DISPLAY" -screen 0 1280x800x24 >/dev/null 2>&1 &
display=$!
trap 'kill "$display" 2>/dev/null || true' EXIT
sleep 2
rove &
rove=$!
window=''
for _ in {1..30}; do
  kill -0 "$rove" 2>/dev/null || { echo "Rove ended by itself" >&2 && exit 1; }
  window="$(xdotool search --onlyvisible --name '^Rove' 2>/dev/null | head -n 1)" || true
  [[ -n "$window" && -f "$data/rove.db" ]] && break
  sleep 1
done
[[ -n "$window" ]] || { echo "no window after 30 seconds" >&2 && exit 1; }
[[ -f "$data/rove.db" ]] || { echo "no library after 30 seconds" >&2 && exit 1; }
sleep 3
import -window root "$shots/$(basename "$package").png"
kill -0 "$rove" || { echo "Rove ended by itself" >&2 && exit 1; }
kill "$rove"
wait "$rove" || true

case "$package" in
  *.deb) apt-get remove -y -q rove ;;
  *.rpm) dnf remove -y -q rove ;;
esac
left="$(find /usr \( -name rove -o -name 'app.rove.Rove*' \))"
[[ -z "$left" ]] || { echo "left behind: $left" >&2 && exit 1; }
[[ -f "$data/rove.db" ]] || { echo "removing the package took the library with it" >&2 && exit 1; }
echo "installed, started and removed: $(basename "$package")"

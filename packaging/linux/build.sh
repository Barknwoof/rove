#!/usr/bin/env bash
# Packs the release build as .deb, .rpm and .tar.gz into target/packages. Run it on the oldest Linux that the packages
# should work on, because the program needs at least the C library it was linked with.
# Needs dpkg-dev and rpm, and the notices from packaging/notices/generate.sh.
# Usage: packaging/linux/build.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
root="$PWD"
here="$root/packaging/linux"
id=app.rove.Rove
[[ -f target/notices/THIRD-PARTY-NOTICES.txt ]] || { echo "run packaging/notices/generate.sh first" >&2 && exit 1; }
eval "$(packaging/version.sh)"
# The tilde sorts before the release of the same version, in both formats.
version="$ROVE_VERSION~build$ROVE_BUILD"
summary='Music player for local files and self-hosted servers'
description='Plays local music and music from Navidrome and other OpenSubsonic servers.
This is an unsigned test build.'

cargo build --release --locked -p rove-desktop

out="$root/target/packages"
work="$root/target/linux-packages"
rm -rf "$work"
mkdir -p "$out" "$work"
rm -f "$out"/rove*

# The files as they are installed, the same in every format.
tree="$work/tree"
install -D -m 755 target/release/rove-desktop "$tree/usr/bin/rove"
strip --strip-unneeded "$tree/usr/bin/rove"
install -D -m 644 "$here/$id.desktop" "$tree/usr/share/applications/$id.desktop"
install -D -m 644 packaging/icon/rove.svg "$tree/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -D -m 644 packaging/icon/rove-256.png "$tree/usr/share/icons/hicolor/256x256/apps/$id.png"
install -D -m 644 -t "$tree/usr/share/doc/rove" target/notices/*

# Libraries that the program opens while running, so that no tool finds them in it.
needed_debs='libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libwayland-cursor0, libegl1, libgl1'
needed_sonames=(libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 libXi.so.6 libxkbcommon.so.0 libxkbcommon-x11.so.0
  libwayland-client.so.0 libwayland-egl.so.1 libwayland-cursor.so.0 libEGL.so.1 libGL.so.1)

make_deb() {
  local stage="$work/deb" arch linked
  arch="$(dpkg --print-architecture)"
  cp -a "$tree" "$stage"
  mkdir -p "$stage/DEBIAN" "$work/shlibs/debian"
  # dpkg-shlibdeps refuses to run without this file.
  printf 'Source: rove\n\nPackage: rove\nArchitecture: any\n' >"$work/shlibs/debian/control"
  linked="$(cd "$work/shlibs" && dpkg-shlibdeps -O "$stage/usr/bin/rove" | sed -n 's/^shlibs:Depends=//p')"
  [[ -n "$linked" ]] || { echo "dpkg-shlibdeps found no libraries" >&2 && return 1; }
  {
    echo "Package: rove"
    echo "Version: $version"
    echo "Architecture: $arch"
    echo "Maintainer: Rove test build <root@localhost>"
    echo "Installed-Size: $(du -k -s "$tree" | cut -f 1)"
    echo "Depends: $linked, $needed_debs"
    echo "Recommends: xdg-desktop-portal, gnome-keyring | kwalletmanager"
    echo "Section: sound"
    echo "Priority: optional"
    echo "Homepage: https://github.com/Barknwoof/rove"
    echo "Description: $summary"
    while IFS= read -r line; do echo " $line"; done <<<"$description"
  } >"$stage/DEBIAN/control"
  dpkg-deb --root-owner-group --build "$stage" "$out/rove_${version}_$arch.deb"
}

make_rpm() {
  local soname
  {
    echo "Name: rove"
    echo "Version: $version"
    echo "Release: 1"
    echo "Summary: $summary"
    echo "License: LicenseRef-Not-Chosen"
    echo "URL: https://github.com/Barknwoof/rove"
    # rpm adds the libraries the program is linked with.
    for soname in "${needed_sonames[@]}"; do echo "Requires: $soname()(64bit)"; done
    echo "Recommends: xdg-desktop-portal"
    printf '%%description\n%s\n' "$description"
    printf '%%install\ncp -a %q/. %%{buildroot}/\n' "$tree"
    printf '%%files\n%%defattr(-,root,root,-)\n'
    (cd "$tree" && find . -type f ! -path './usr/share/doc/*' | sed 's/^\.//')
    echo '%dir /usr/share/doc/rove'
    echo '%doc /usr/share/doc/rove/*'
  } >"$work/rove.spec"
  # Ubuntu's rpm compresses with zstd too, which every current distribution with rpm reads.
  rpmbuild -bb --define "_topdir $work/rpm" --define '_build_id_links none' --define 'debug_package %{nil}' \
    --define '_binary_payload w19.zstdio' "$work/rove.spec"
  find "$work/rpm/RPMS" -name '*.rpm' -exec mv {} "$out/" ';'
}

make_tarball() {
  local name
  name="rove-$ROVE_VERSION-build$ROVE_BUILD-linux-$(uname -m)"
  mkdir "$work/$name"
  cp -a "$tree/usr/bin" "$tree/usr/share" "$work/$name/"
  cp "$here/INSTALL.txt" "$work/$name/"
  tar --create --gzip --owner=0 --group=0 --numeric-owner --directory "$work" --file "$out/$name.tar.gz" "$name"
}

make_deb
make_rpm
make_tarball
ls -l "$out"

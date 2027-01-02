#!/usr/bin/env bash
# Prints what identifies a test build, as lines for a shell or for $GITHUB_ENV:
#   ROVE_VERSION  the version in Cargo.toml
#   ROVE_BUILD    how many commits led here, so that a later build of the main branch has a higher number
#   ROVE_COMMIT   the short commit
# Usage: packaging/version.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [[ "$(git rev-parse --is-shallow-repository)" == true ]]; then
  echo "the build number needs the whole history: git fetch --unshallow" >&2
  exit 1
fi
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "no usable version in Cargo.toml: '$version'" >&2 && exit 1; }
echo "ROVE_VERSION=$version"
echo "ROVE_BUILD=$(git rev-list --count HEAD)"
echo "ROVE_COMMIT=$(git rev-parse --short=9 HEAD)"

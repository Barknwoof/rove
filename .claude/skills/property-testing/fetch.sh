#!/bin/sh
# Fetches the Trail of Bits property-based-testing skill at a reviewed commit.
# To update: read the upstream changes, then change `commit`.
set -eu
commit=c8b882174a4a67ef0ff56ea9eb1f02fd62e764e5
skill=plugins/property-based-testing/skills/property-based-testing
root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
dest="$root/target/agent-skills/property-testing"
if [ "$(git -C "$dest" rev-parse --verify -q "$commit^{commit}" 2>/dev/null || true)" != "$commit" ]; then
    mkdir -p "$dest"
    git init -q "$dest"
    git -C "$dest" fetch -q --depth 1 https://github.com/trailofbits/skills "$commit"
fi
# Only this skill and the licence are written to disk.
git -C "$dest" sparse-checkout set --no-cone "/$skill/" /LICENSE
git -C "$dest" checkout -q --detach "$commit"
echo "$dest/$skill/SKILL.md"

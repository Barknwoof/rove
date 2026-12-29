#!/bin/sh
# Fetches the official Slint agent skill at a reviewed commit.
# To update: read the upstream changes, then change `commit`.
set -eu
commit=c2991ef3275c01ff92e74e44fecd623ec6aca621
root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
dest="$root/target/agent-skills/slint"
if [ "$(git -C "$dest" rev-parse --verify -q "$commit^{commit}" 2>/dev/null || true)" != "$commit" ]; then
    mkdir -p "$dest"
    git init -q "$dest"
    git -C "$dest" fetch -q --depth 1 https://github.com/slint-ui/ai-plugins "$commit"
fi
git -C "$dest" checkout -q --detach "$commit"
echo "$dest/skills/slint/SKILL.md"

#!/bin/sh
# Fetches the apple-design skill at a reviewed commit, without Apple's own guideline pages.
# To update: read the upstream changes, then change `commit`.
set -eu
commit=1a49b2289d23e34be196334786c8d176827586a5
skill=plugin/skills/apple-design
root=$(CDPATH= cd -- "$(dirname -- "$0")/../../.." && pwd)
dest="$root/target/agent-skills/ios-design"
if [ "$(git -C "$dest" rev-parse --verify -q "$commit^{commit}" 2>/dev/null || true)" != "$commit" ]; then
    mkdir -p "$dest"
    git init -q "$dest"
    git -C "$dest" fetch -q --depth 1 https://github.com/dickwu/apple-design-skill "$commit"
fi
# Only the files that serve a native iPhone app are written to disk, with the licence.
git -C "$dest" sparse-checkout set --no-cone /LICENSE "/$skill/SKILL.md" \
    "/$skill/references/code-audit.md" "/$skill/references/tokens.md" "/$skill/references/hig/liquid-glass.md"
git -C "$dest" checkout -q --detach "$commit"
echo "$dest/$skill/SKILL.md"

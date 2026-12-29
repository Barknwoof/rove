#!/bin/sh
# Runs a read-only CodeGraph query on this repository. See SKILL.md.
# The version and its checksums are pinned in package-lock.json.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../../.." && pwd)
tool="$root/target/agent-tools/codegraph"

case "${1:-}" in
explore | node | query | callers | callees | impact | implementations | affected | files | status) ;;
*)
    echo "usage: codegraph.sh explore|node|query|callers|callees|impact|implementations|affected|files|status ..." >&2
    exit 2
    ;;
esac

# No usage statistics, no update check, no download outside npm.
export DO_NOT_TRACK=1 CODEGRAPH_TELEMETRY=0 CODEGRAPH_NO_UPDATE_CHECK=1 CODEGRAPH_NO_DOWNLOAD=1

if ! cmp -s "$here/package-lock.json" "$tool/installed-lock.json"; then
    mkdir -p "$tool"
    cp "$here/package.json" "$here/package-lock.json" "$tool/"
    (cd "$tool" && npm ci --ignore-scripts --no-audit --no-fund --silent) >&2
    cp "$tool/package-lock.json" "$tool/installed-lock.json"
fi
bin="$tool/node_modules/.bin/codegraph"

cd "$root"
# The index goes stale after edits, so refresh it before every query.
if [ -f .codegraph/codegraph.db ]; then
    "$bin" sync --quiet >&2
else
    "$bin" init . >&2
fi
exec "$bin" "$@"

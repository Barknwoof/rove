#!/usr/bin/env bash
# Prints the measurements of spike S1 as Markdown, for the summary of a CI job.
# Usage: tools/bench-summary.sh <output of the phone tests> <output of page_bench> <where the phone tests ran>
set -euo pipefail

rows="$(sed -n 's/^\(ROVE-BENCH \)\{0,1\}\(| .* |\)$/\2/p' "$1")"
# A run without measurements must not look like a result.
[[ "$(wc -l <<<"$rows")" -eq 6 ]] || { echo "$1 does not hold the six measurements" >&2 && exit 1; }

cat <<EOF
### Spike S1: $3
Shared CI machine, debug build of the tests, release build of the core. A page is one call that returns 200 rows.

| Microseconds | Median | 95% | Worst |
|---|--:|--:|--:|
$rows

The Rust half alone, on the same machine:
\`\`\`text
$(cat "$2")
\`\`\`
EOF

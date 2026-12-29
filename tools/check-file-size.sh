#!/usr/bin/env bash
# Fails when a source file is longer than 800 lines (ARCHITECTURE.md section 3).
# Usage: tools/check-file-size.sh [repository root]
set -euo pipefail

limit=800
root="${1:-$(dirname "${BASH_SOURCE[0]}")/..}"
cd "$root"

# Tracked files and new files that are not ignored, so target/ and build/ are left out by .gitignore as well.
# A separate assignment, so that a git failure stops the script instead of checking nothing.
files="$(git -c core.quotePath=off ls-files --cached --others --exclude-standard -- '*.rs' '*.kt' '*.swift' '*.slint')"

failed=0
while IFS= read -r file; do
  [[ -f "$file" ]] || continue # deleted, but still in the index
  case "/$file" in
    */target/* | */generated/* | *.generated.*) continue ;;
  esac
  lines="$(awk 'END { print NR }' <"$file")"
  if ((lines > limit)); then
    echo "$file: $lines lines, the limit is $limit" >&2
    failed=1
  fi
done <<<"$files"
exit "$failed"

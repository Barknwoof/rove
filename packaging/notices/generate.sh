#!/usr/bin/env bash
# Writes the licence notices that every package carries (docs/LICENSING.md section 6) into target/notices.
# They cover all desktop systems at once. Fails if a dependency has a licence that is not accepted.
# Needs cargo-about: cargo install cargo-about --locked --version 0.9.3
# Usage: packaging/notices/generate.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
here=packaging/notices
out=target/notices
rm -rf "$out"
mkdir -p "$out"
text="$out/THIRD-PARTY-NOTICES.txt"

cargo about generate --manifest-path apps/desktop/Cargo.toml --config "$here/about.toml" --locked --fail \
  --output-file "$text" "$here/notices.hbs"

section() {
  printf -- '--------------------------------------------------------------------------------\n%s\n\n' "$1"
  cat "$2"
  printf '\n'
}

# cargo-about does not find Slint's own licence, which lies in a folder of each Slint package.
slint="$(cargo metadata --locked --format-version 1 |
  python3 -c 'import json, sys; print(*(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "slint"))')"
{
  section 'Slint, https://slint.dev, and its packages named slint and i-slint' \
    "$(dirname "$slint")/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md"
  section 'Lucide icons, https://lucide.dev' design/icons/LICENSE
} >>"$text"

# The standard library is part of the program too. Rust ships its notices ready to use.
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$out/THIRD-PARTY-NOTICES-RUST.html"

for expected in 'Xiph.Org' 'Slint Royalty-free' 'Lucide Icons and Contributors' 'Mozilla Public License'; do
  grep -qi -- "$expected" "$text" || { echo "the notices do not mention: $expected" >&2 && exit 1; }
done
echo "$out"

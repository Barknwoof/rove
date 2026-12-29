#!/usr/bin/env bash
# Builds an unsigned IPA into target/ios. A tool for sideloading signs it later. Needs a Mac with Xcode and XcodeGen,
# and the core from tools/ios/build-core.sh.
# Usage: tools/ios/build-ipa.sh
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
[[ -d target/uniffi/ios/RoveCore.xcframework ]] || { echo "run tools/ios/build-core.sh first" >&2 && exit 1; }
out="$PWD/target/ios"

xcodegen generate --spec apps/ios/project.yml
xcodebuild build -project apps/ios/Rove.xcodeproj -scheme Rove -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath "$out/derived" \
  CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY=

app="$out/derived/Build/Products/Release-iphoneos/Rove.app"
# Without it an upload to the App Store is refused, so its loss should show now.
[[ -f "$app/PrivacyInfo.xcprivacy" ]] || { echo "the app has no privacy manifest" >&2 && exit 1; }

rm -rf "$out/package" "$out/Rove-unsigned.ipa"
mkdir -p "$out/package/Payload"
ditto "$app" "$out/package/Payload/Rove.app"
ditto -c -k --norsrc --keepParent "$out/package/Payload" "$out/Rove-unsigned.ipa"
rm -r "$out/package"
echo "$out/Rove-unsigned.ipa"

# Run `just --list` for the recipes. On Windows they need Git Bash.
set windows-shell := ["bash", "-cu"]

# Format all Rust code
fmt:
    cargo fmt --all

# Clippy, with warnings as errors
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# All tests, including the crate dependency rules
test:
    cargo test --workspace --locked

# Licences, advisories, bans and sources (needs `cargo install cargo-deny --locked`)
deny:
    cargo deny --workspace check

# Design tokens: the generated files are current, and the generator's own tests
tokens:
    python3 tools/tokens/tokens.py --check
    python3 tools/tokens/test_tokens.py

# Everything CI checks on one machine
check: && tokens lint test deny
    cargo fmt --all --check
    bash tools/check-file-size.sh

# The core for Android, into target/uniffi/android (needs an NDK)
android-core *arguments:
    tools/android/build-core.sh {{ arguments }}

# The debug APK
android: android-core
    cd apps/android && ./gradlew :app:assembleDebug

# The core for iPhone and simulator, into target/uniffi/ios (needs a Mac with Xcode)
ios-core *arguments:
    tools/ios/build-core.sh {{ arguments }}

# An unsigned IPA in target/ios (needs XcodeGen as well)
ipa: ios-core
    tools/ios/build-ipa.sh

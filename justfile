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

# Everything CI checks on one machine
check: && lint test deny
    cargo fmt --all --check
    bash tools/check-file-size.sh

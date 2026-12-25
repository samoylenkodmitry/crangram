nightly := `sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain-nightly.toml`

default:
    @just --list --unsorted

fmt:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all

fmt-check:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all -- --check

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

ast-grep:
    ast-grep scan

check-targets:
    cargo check --workspace --target x86_64-unknown-linux-gnu
    cargo check --workspace --target aarch64-apple-ios-sim
    cargo check --workspace --target aarch64-linux-android

precommit: fmt-check ast-grep clippy

nightly := `sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain-nightly.toml`

default:
    @just --list --unsorted

fmt:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all

fmt-check:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all -- --check

ast-grep:
    ast-grep scan --error

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

clippy-preview:
    cargo clippy -p crangram-ui --features preview,video --all-targets -- -D warnings

check-targets:
    cargo check --workspace --all-targets
    cargo check -p crangram-ui --target aarch64-linux-android
    @if [ "$(uname -s)" = "Darwin" ]; then \
        cargo check -p crangram-app --no-default-features --features ios --target aarch64-apple-ios-sim && \
        cargo check -p crangram-app --no-default-features --features ios --target aarch64-apple-ios; \
    fi

verify-version tag:
    ./scripts/verify-release-version.sh {{tag}}

precommit: fmt-check ast-grep clippy clippy-preview

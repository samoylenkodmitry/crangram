nightly := `sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain-nightly.toml`

default:
    @just --list --unsorted

fmt:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all

fmt-check:
    RUSTUP_TOOLCHAIN={{nightly}} cargo fmt --all -- --check

ast-grep:
    ast-grep scan --error

manifests:
    @cargo metadata --no-deps --offline --locked --format-version 1 > /dev/null

# One requested app artifact. The deadline includes Cargo and all its children.
build platform="desktop":
    python3 -B scripts/build-app.py {{quote(platform)}}

verify-version tag:
    ./scripts/verify-release-version.sh {{tag}}

precommit: manifests fmt-check ast-grep

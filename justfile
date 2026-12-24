set shell := ["bash", "-uc"]

# List the available recipes.
_default:
    @just --list

# Build every target with every feature.
build:
    cargo build --workspace --all-targets --all-features

# Type-check every target with every feature.
check:
    cargo check --workspace --all-targets --all-features

# The CARGO_FEATURE_* variables keep blake3 from wanting a C compiler for the target.
# Type-check macOS and Windows with every feature, from any host.
check-targets:
    rustup target add aarch64-apple-darwin x86_64-pc-windows-msvc
    CARGO_FEATURE_PURE=1 CARGO_FEATURE_NO_NEON=1 cargo check --workspace --all-targets --all-features --locked --target aarch64-apple-darwin --target x86_64-pc-windows-msvc

# Run unit, integration and doc tests.
test:
    cargo test --quiet --workspace --exclude app_features --all-targets --all-features
    cargo test --quiet --workspace --exclude app_features --all-features --doc
    cargo test --quiet -p app_features

# Doc tests need the toolchain's libstd on the loader path.
# Test with Bevy linked dynamically, for quick rebuilds; takes `cargo test` arguments.
[positional-arguments]
quick *args:
    libdir="$(rustc --print target-libdir)" \
        && LD_LIBRARY_PATH="$libdir${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
        DYLD_FALLBACK_LIBRARY_PATH="$libdir:${DYLD_FALLBACK_LIBRARY_PATH:-$HOME/lib:/usr/local/lib:/usr/lib}" \
        cargo test --quiet --workspace --exclude app_features --all-features --features bevy/dynamic_linking "$@"

# Format, clippy and rustdoc, all with warnings denied.
lint: fmt-check
    cargo clippy --workspace --all-targets --all-features -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --document-private-items

# Format the code in place.
fmt:
    cargo fmt --all

# Fail if the code is not formatted.
fmt-check:
    cargo fmt --all -- --check

# Build the documentation, warnings denied.
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --document-private-items

# Remove build artifacts.
clean:
    cargo clean

# Fail on dependencies that are declared but unused.
unused-deps:
    cargo machete --with-metadata

# Check licenses, advisories and bans (see deny.toml).
deny:
    cargo deny check

# Build each feature combination that matters: none, record, gallery, all; warnings denied.
features:
    CARGO_BUILD_WARNINGS=deny cargo check --workspace --all-targets --no-default-features
    CARGO_BUILD_WARNINGS=deny cargo check --workspace --all-targets --no-default-features --features record
    CARGO_BUILD_WARNINGS=deny cargo check --workspace --all-targets --no-default-features --features gallery
    CARGO_BUILD_WARNINGS=deny cargo check --workspace --all-targets --all-features

# Run the GPU tests on whatever backend wgpu picks. Needs a display.
test-gpu:
    cargo test --quiet --workspace --exclude app_features --features record gpu -- --include-ignored

# The same on a software GPU (lavapipe), forcing Vulkan.
test-gpu-headless:
    WGPU_BACKEND=vulkan cargo test --quiet --workspace --exclude app_features --features record gpu -- --include-ignored --test-threads=1

# Play every gallery scenario in a real window; exits non-zero if any failed.
# Needs a display.
gallery-test:
    cargo run --quiet -p bevy_stagecraft --example gallery --features gallery -- --run-all

# The same on a virtual display and a software GPU (lavapipe), as CI does.
gallery-test-headless:
    WGPU_BACKEND=vulkan xvfb-run -a -s "-screen 0 1700x1000x24" just gallery-test

# Check the docs' size budgets and links (also part of `test`).
docs:
    cargo test --quiet -p bevy_stagecraft --test docs

# Mutation-test files or directories; flags after them go to cargo-mutants. Not in `ci`.
[positional-arguments]
mutants +args:
    #!/usr/bin/env bash
    set -euo pipefail
    root=$(pwd -P)
    files=()
    while (($#)) && [[ "$1" != -* ]]; do
        if [[ -d "$1" ]]; then
            path=$(cd "$1" && pwd -P)
        elif [[ -f "$1" ]]; then
            path=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
        else
            echo "no such file or directory: $1" >&2
            exit 1
        fi
        # cargo-mutants matches only paths relative to the root, and passes when none match.
        path=${path#"$root"}
        path=${path#/}
        if [[ -d "$1" ]]; then
            path=${path:+$path/}'**/*.rs'
        fi
        found=$(cargo mutants --list --file "$path")
        if [[ -z "$found" ]]; then
            echo "nothing to mutate in: $1" >&2
            exit 1
        fi
        files+=(--file "$path")
        shift
    done
    if ((${#files[@]} == 0)); then
        echo "name a file or directory before the flags" >&2
        exit 1
    fi
    cargo mutants --all-features "${files[@]}" "$@"

# Everything CI runs.
ci: lint test features check-targets unused-deps deny

# A command runner, not a build system: cargo already knows what is stale, and
# a second layer of timestamps would only be another thing that can be wrong.
#
# Every command CI runs lives here, and CI calls these recipes rather than
# spelling the flags out again, so a green local run and a green pipeline
# cannot mean two different things.

# list what there is to run
default:
    @just --list --unsorted

# build the player; TARGET is optional (e.g. x86_64-unknown-linux-gnu)
build target="":
    #!/bin/sh
    set -eu
    # The release workflow needs an explicit target triple; a local build does
    # not. Both go through here so the profile cannot differ between them.
    if [ -n "{{ target }}" ]; then
        cargo build --release --target "{{ target }}"
    else
        cargo build --release
    fi

# everything CI runs
check: fmt lint web test deps

# check formatting
fmt:
    cargo fmt --all -- --check

# lint with the crate's own strict lint set
lint:
    cargo clippy --all-targets -- -D warnings

# lint and link the browser build, which no other recipe compiles
web:
    cargo clippy --lib --examples --target wasm32-wasip1 -- -D warnings
    # Clippy never links, and a dependency missing a feature only fails there.
    cargo build --example web --target wasm32-wasip1

# run the tests (see CONTRIBUTING.md for why there are so few)
test:
    cargo test --verbose

# check for unused dependencies
deps:
    cargo shear

# throw away everything built
clean:
    cargo clean

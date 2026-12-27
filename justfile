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

# lint and link the browser build, and check it asks a page for nothing new
web:
    #!/bin/sh
    set -eu
    cargo clippy --lib --examples --target wasm32-wasip1 -- -D warnings
    # Clippy never links, and a dependency missing a feature only fails there.
    # In release, as a page would build it: a debug build keeps the calls that
    # the standard library has and audium never makes.
    cargo build --release --example web --target wasm32-wasip1
    # Every WASI call audium makes. A page has to provide each one, and a
    # browser refuses to start a program that wants one more, so a new name
    # here breaks whoever embeds audium. README.md has the same list.
    allowed="clock_time_get environ_get environ_sizes_get fd_write proc_exit random_get sched_yield"
    # An import is the module's name, a length byte and its own. Ten letters
    # makes that byte a newline, which grep would stop at.
    built="${CARGO_TARGET_DIR:-target}/wasm32-wasip1/release/examples/web.wasm"
    wanted=$(tr '\n' ' ' < "$built" | LC_ALL=C grep -aoE 'wasi_snapshot_preview1.[a-z0-9_]+' | cut -c24- | sort -u)
    if [ -z "$wanted" ]; then
        echo "found no WASI calls in $built, so nothing was checked" >&2
        exit 1
    fi
    for call in $wanted; do
        case " $allowed " in
          *" $call "*) ;;
          *) echo "audium now asks a page for $call, which it may not have" >&2; exit 1 ;;
        esac
    done

# run the tests (see CONTRIBUTING.md for why there are so few)
test:
    cargo test --verbose

# check for unused dependencies
deps:
    cargo shear

# throw away everything built
clean:
    cargo clean

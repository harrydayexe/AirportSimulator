# Airport Simulator: everyday commands. Run `just` to list them.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Must match the `wasm-bindgen` version pinned in Cargo.toml and .github/workflows/ci.yml.
wasm_bindgen_version := "0.2.130"
wasm_target := "wasm32-unknown-unknown"
wasm_out := "web/src/wasm"

# List available commands
[private]
default:
    @just --list

# Install the tools this repo needs (wasm target, wasm-bindgen CLI, web deps)
[group("setup")]
setup:
    rustup target add {{ wasm_target }}
    cargo install wasm-bindgen-cli --version {{ wasm_bindgen_version }} --locked
    cd web && bun install

# Build everything: Rust workspace, WebAssembly and the web app
[group("build")]
build: build-rust web-build

# Build the native Rust workspace
[group("build")]
build-rust:
    cargo build --workspace

# Compile both wasm crates (replicas and the live session) and generate JS bindings into web/src/wasm
[group("build")]
wasm: (wasm-with "")

# The same, with the deliberate mistakes of spec ticket E4 in it (never for a release)
[group("build")]
wasm-mistakes: (wasm-with "--features mistakes")

[private]
wasm-with features:
    cargo build -p airport-sim-wasm --target {{ wasm_target }} --release {{ features }}
    wasm-bindgen --target web --out-dir {{ wasm_out }} \
        target/{{ wasm_target }}/release/airport_sim_wasm.wasm
    cargo build -p airport-play-wasm --target {{ wasm_target }} --release
    wasm-bindgen --target web --out-dir {{ wasm_out }} \
        target/{{ wasm_target }}/release/airport_play_wasm.wasm
    bun web/licences.ts {{ wasm_target }} > {{ wasm_out }}/licences.txt

# Production build of the web app into web/dist
[group("build")]
web-build: wasm
    cd web && bun run build

# The same with only the airport page: no runway timeline, replica view or debug page (what the image serves)
[group("build")]
web-build-demo: wasm
    cd web && bun run build:demo

# Remove build outputs
[group("build")]
clean:
    cargo clean
    rm -rf {{ wasm_out }} web/dist

# Run the web app dev server on http://localhost:3000
[group("run")]
dev: wasm
    cd web && bun run dev

# The same, with the switches of spec ticket E4 offered on the replica view
[group("run")]
dev-mistakes: wasm-mistakes
    cd web && bun run dev

# Build the production image and serve it on http://localhost:8080
[group("run")]
docker:
    docker build -t airport-simulator .
    docker run --rm --init -p 8080:8080 airport-simulator

# Run the CLI, e.g. `just run demo --seed 7`
[group("run")]
[positional-arguments]
run *args:
    cargo run -p airport-sim -- "$@"

# Run the quick tests, as CI does (`just sims` runs the simulations)
[group("test")]
test: test-rust test-web

# Run the quick Rust tests
[group("test")]
test-rust:
    cargo test --workspace

# Run web tests (exercises the real wasm build)
[group("test")]
test-web: wasm
    cd web && bun test

# Run every simulation: the slow tests, every web seed and the seed sweeps (minutes, not seconds)
[group("test")]
sims: sims-rust sims-web seeds (play-seeds "300" "24" "invented") (play-seeds "10" "3" "real")

# Run the Rust tests marked `#[ignore]`: simulations of hours of traffic, and exhaustive sweeps
[group("test")]
sims-rust:
    cargo test --release --workspace --lib --bins --tests -- --ignored

# Run the web tests with every seed, not one of each
[group("test")]
sims-web: wasm
    cd web && SIMS=1 bun test

# Every seed sweep has the whole-state invariant scans on (`paranoid`).

# Play a few hundred seeds under faults at each level, stopping at the first failure
[group("test")]
seeds count="300" levels="calm rough hostile":
    cargo build --release -p airport-sim --features paranoid
    for level in {{ levels }}; do \
        target/release/airport-sim seeds --level "$level" --seeds "0..{{ count }}"; \
    done

# Play live sessions seed after seed, a day each, each by the minute and in one stride to the same fingerprint; stops at the first failure
[group("test")]
play-seeds count="1000" hours="24" airports="all":
    cargo build --release -p airport-sim --features paranoid
    target/release/airport-sim play --seeds "0..{{ count }}" --hours {{ hours }} --airports {{ airports }}

# Check motion invariants M1 to M6 every 250 ms over many seeds, each on every preset, through a disrupted day
[group("test")]
play-motion seeds="0..1000" hours="24":
    PLAY_MOTION_SEEDS="{{ seeds }}" PLAY_MOTION_HOURS={{ hours }} \
        cargo test --release -p play --features paranoid --test motion_seeds -- --ignored

# Press the airport page's buttons at random over many seeds, on every preset, to see that nothing stops the session
[group("test")]
play-buttons seeds="0..500" hours="10":
    PLAY_BUTTON_SEEDS="{{ seeds }}" PLAY_BUTTON_HOURS={{ hours }} \
        cargo test --release -p play --features paranoid --test buttons -- --ignored

# Play seeds under faults until one fails or you stop it (Ctrl-C), e.g. overnight
[group("test")]
seeds-overnight level="hostile" from="0":
    cargo run --release -p airport-sim --features paranoid -- seeds --level {{ level }} --seeds "{{ from }}.."

# With 3 replicas, the first few seeds catch switches 1, 2, 3, 5 and 9; an
# assertion, not a checker, stops 10; 7 needs 5 replicas (`cargo run --release
# -p airport-sim --features mistakes -- seeds --mistake 7 --replicas 5`); random
# faults catch 4, 6 and 8 rarely or never, so for those this may run on until
# stopped: `cargo test -p host --test mistakes switch_N -- --ignored` catches them in steered runs.

# Play seeds with switch N of spec ticket E4 on until one fails or Ctrl-C, e.g. `just seeds-mistake 2 rough`
[group("test")]
seeds-mistake switch level="hostile" from="0":
    cargo run --release -p airport-sim --features mistakes,paranoid -- \
        seeds --mistake {{ switch }} --level {{ level }} --seeds "{{ from }}.."

# Formatting, lints (incl. the determinism ban) and type checks
[group("check")]
check: wasm check-ban check-layers check-no-mistakes
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p airport-sim-wasm --target {{ wasm_target }} -- -D warnings
    cargo clippy -p airport-sim-wasm --target {{ wasm_target }} --features mistakes -- -D warnings
    cargo clippy -p airport-play-wasm --target {{ wasm_target }} -- -D warnings
    cd web && bun run typecheck

# Check the determinism ban still catches one of each banned item
[group("check")]
[script("bash")]
check-ban:
    set -euo pipefail
    output=$(CLIPPY_CONF_DIR="$PWD" cargo clippy --quiet \
        --manifest-path tests/ban-canary/Cargo.toml --target-dir target/ban-canary \
        -- -D clippy::disallowed_methods -D clippy::disallowed_types -D clippy::float_arithmetic \
        2>&1 || true)
    status=0
    for expected in \
        'disallowed method `std::time::Instant::now`' \
        'disallowed type `std::collections::HashMap`' \
        'disallowed method `std::thread::spawn`' \
        'disallowed type `std::sync::Mutex`' \
        'floating-point arithmetic detected'; do
        if ! grep -qF "$expected" <<<"$output"; then
            echo "the ban no longer reports: $expected" >&2
            status=1
        fi
    done
    exit "$status"

# Check that det, airport, raft, node and play never depend on host
[group("check")]
[script("bash")]
check-layers:
    set -euo pipefail
    # Capture first so a cargo error (such as a cycle through host) fails the check.
    tree=$(cargo tree -p det -p airport -p raft -p node -p play -e normal,build --prefix none)
    if grep -q '^host ' <<<"$tree"; then
        echo "det, airport, raft, node or play depends on host; see AGENTS.md" >&2
        exit 1
    fi

# Check that a normal build of the command line and both wasm crates has none of E4's mistakes
[group("check")]
[script("bash")]
check-no-mistakes:
    set -euo pipefail
    # Without dev-dependencies: what `cargo build` and `just wasm` compile.
    # Each package with the features it is built with.
    tree=$(cargo tree -p airport-sim -p airport-sim-wasm -p airport-play-wasm --target all \
        -e normal,build --prefix none --format '{p} [{f}]')
    if grep -E '\[([^]]*,)?mistakes(,[^]]*)?\]' <<<"$tree"; then
        echo "a normal build turns on the mistakes of spec ticket E4; only tests and" >&2
        echo "builds made on purpose (--features mistakes) may" >&2
        exit 1
    fi

# Format Rust code
[group("check")]
fmt:
    cargo fmt --all

# Run what CI runs
[group("check")]
ci: check test web-build

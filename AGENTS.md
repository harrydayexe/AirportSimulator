# AGENTS.md

Airport Simulator is a deterministic, replicated airport simulator. It is built as a set of
nodes that could each run on their own machine. Every node sits behind a host, and in practice
all of them run in one Rust program on simulated hosts that share a fake network and clock,
natively for seeded tests and as WebAssembly for the React demo. The full plan is in
`design/design-proposal.md`. Airports that people design are in
`design/phase-4-2-custom-airports.md`, and what was decided while building them in
`design/phase-4-2-notes.md`. The plans of earlier phases were removed once they were built:
`git log --diff-filter=D --name-only -- design` finds them.

## Vocabulary

- **Node**: one participant in the protocol. It has a `NodeId`, takes inputs through `step`
  and returns effects, and never touches a clock, network, disk or another node directly.
- **Replica**: a node holding one copy of an airport: the `Airport`, a Raft member and its log.
  It is the only node of the system in Phase 2.
- **Raft member** (`raft::Member`): the agreement logic inside a replica. Not a node.
- **Host**: what runs one node: delivers its messages, wakes it, tells it the time, keeps its
  durable state. `SimHost` is the simulated kind. A production host (one node per machine,
  real sockets and clock) is optional ticket H6.
- **`Sim`**: what the simulated hosts share: the one clock, the event queue, the fake network,
  faults and checkers. It stands where the real network stands in production.
- **Group client**: numbers commands, finds the leader, resends. Not a node; held by whatever
  node commands an airport (the scenario driver now; any client in production).

There is one implementation of every node; only the host differs between the demo and a
real deployment. Never add a browser-only or simulation-only variant of anything in `raft` or
`node`, and never make those crates (or `det`, `airport`, `play`) depend on `host`.

## Structure

A Cargo workspace (`crates/`) plus a Bun/React app (`web/`). Each crate depends only on
those listed before it: `det` holds the deterministic tools everything shares (the seeded
`Rng`, the fingerprint, identifier types such as `NodeId`, `Term` and `Index`, and the
values a Raft member exchanges with its replica, such as `Durable`, `Input` and `Effect`); `airport`
is the pure state machine and knows nothing of replicas,
networks or browsers; `raft` is the hand-written agreement logic (`Member`); `node` holds the
`Node` trait and, as Phase 2 lands, the replica and the group client; `play` wraps one `Airport`
in a live session with endless seeded traffic, surprises (random, or triggered by the user), a sim
clock, user commands, aircraft motion and every word of status, and depends only on `det`,
`airport` and serde; `host` holds the
simulated hosts (`SimHost` per node, `Sim` for the fake network, disk and clock they share); `cli` (binary `airport-sim`) and `wasm` are thin
wrappers around `host` for bulk seeded runs and for the browser, and `cli` also plays `play`
sessions (`airport-sim play`, with `--preset` or `--design`); `play-wasm` (package `airport-play-wasm`) is the browser's
thin wrapper around `play`. There are two wasm crates: `just wasm` compiles both and writes
their JS bindings to `web/src/wasm/` (generated, not committed): `airport_sim_wasm`, which
`web/src/sim.ts` loads, and `airport_play_wasm`, which `web/src/live.ts` loads.

A `Preset` is an invented airport (`Preset::INVENTED`, for tests and the debug page) or a real one
(`Preset::REAL`, the ten of the airport page). A real one is data and nothing else, in `play`'s
`airports` module, in metres on the airport's own grid: `layouts.rs` says where everything stands,
`operations.rs` how it is run (runway plans, winds, traffic, surprises), `surroundings.rs` what is
round it, and `places.rs` works out stands and buildings from the first. To move a building or
change an airport's day, change its data, not the code.

A `Site` (`site.rs`) is what a session plays: a `Preset` or a `Design`. A `Design` (`design.rs`) is an
airport someone drew: one of six terminals and one to four parallel runways, kept from north to south,
with a code such as `medium-wide/0.670.3000/-300.-680.2800` that is also its address (for each runway,
how far east and north its middle is and its length, in metres). Everything else is worked out from
those by `Drawing`, which makes the same data as a real airport's tables, and `Field` does the rest.
Changing a design (`drawn`, `moved`, `stretched`, `without`, `with_terminal`) returns another one or a
sentence saying why not. Every `Design` must open and play, whatever its code: after changing how one is
laid out, run `just play-designs`.

In `play`, a `Scene` is one of three kinds. The three oldest presets have hand-placed taxi routes;
`Preset::MidfieldTerminal` has a `TaxiGraph` (`taxi.rs`) of east-west and north-south lanes; and a
real or designed airport has a `Field` (`field.rs`), whose taxiways are lines at any angle that join where they
touch or cross. On the last two, every route on the ground is the shortest way along the taxiways.
Where a landing leaves its runway is worked out in one place, `airport::layout::exit_point`, for
the airport and the scene alike. Planes waiting to land share one ring round the airport
(`Scene::ring`), at eight heights, and `approach.rs` plans the way down from it.
`demand.rs` gives each airport its traffic: a real one's own day, types and airlines, as much as an
invented one can take, or a designed one's by its terminal alone. `feed.rs` sends it hour by hour. `plans.rs` picks a real airport's runway plan
for the wind and gives it to the airport as `Command::UseRunways`. `stops.rs` works out how long a
plane stands on the runway after a mayday, `disruptions.rs` keeps the panel's list, and
`catalogue.rs` writes the cards the airports are chosen from. `view::Layout` is everything fixed that
the browser draws; `Site::scene` makes one without measuring how far planes taxi, which only a session
needs.

The web app only draws. TypeScript calls the wasm methods, stores what they return and turns
decimetres and tenths of a degree into pixels; it does no geometry, timing or rules of its own,
and writes no words about what is happening. Anything that works something out belongs in Rust
(`play`), and TS imports the API's types from the generated bindings rather than writing its own.
These drawing jobs do belong in TS: the camera and its glides, which end of a runway a pointer holds, the shapes of planes and buildings
and where their shadows fall, scattering houses and trees, picking the plane nearest the pointer,
placing labels, and easing light, rain and haze.

`web/src/useSession.ts` runs a session and its frame loop for both pages that show one: the
airport page (`#airport`, the default, in `web/src/airport/`) and the debug page (`#live`,
`LiveView.tsx`). It hands each frame to the page outside React, and updates React state four times
a second. The airport page starts at `AirportPicker.tsx`, where each card links to an airport's own
address, such as `#airport/lhr` (`pages.ts` reads them). Its first card, Custom, leads to the drawing
page (`#airport/draw`, or `#airport/draw/` and a design's code), and a designed airport plays at
`#airport/custom/` and its code. `AirportPage.tsx` pauses its session while the picker or the drawing
page shows, and starts another only when the address names another airport. `DrawPage.tsx` is the
drawing page: it holds the design's code, asks Rust for every change to it, and rewrites the address
0.3 s after the last one. `DrawPlan.tsx` is its SVG plan, with the pointer and the keyboard, and
`plan.ts` turns pixels into decimetres for it. In `web/src/airport/`, `scene.ts` is the three.js scene, which knows nothing of React or the session;
`ground.ts` builds its fixed shapes from the layout, `surroundings.ts` the land round the airport,
`models.ts` the planes, `planes.ts` draws every plane as instances of them, and `camera.ts` moves the
view. `previews.ts` draws the picker's pictures with the same scene and one renderer. A page that
isn't showing neither ticks nor draws, and each wasm bundle loads when a page first needs it.
Keep the scene within 40 draw calls and 100,000 triangles with 110 planes, 25,000 of them for the
land round the airport: open `/?debug` to see what a frame costs.

## The airport crate

`Airport::apply(&Command) -> Vec<Output>` is the whole interface; time only moves through
`Command::AdvanceTime`. Every aviation number lives in `data.rs`, not in the logic. Tests in
`crates/airport/tests/rules.rs` show their hand-worked arithmetic; `tests/invariants.rs` feeds
random commands to random airports and checks the rules of design section 8
(`AIRPORT_SEEDS=0..5000 cargo test --release -p airport --test invariants -- --ignored` for more seeds).
`web/src/sim.test.ts` runs the same scenario natively and as WebAssembly and requires identical
output, so anything added to `Airport` must derive `Hash` to stay in the fingerprint.

## Invariants

`design/invariants.md` lists the assertions and the IDs (A7, N20, ...) the code cites. Anything a
`Command`, scenario file or CLI argument can cause is rejected, never asserted: a panic in
`Airport::apply` would stop every replica at the same log position. O(1) checks use `assert!`
(not `debug_assert!`, so native and browser builds stop at the same step), and release builds keep
overflow checks on. Whole-state scans (`Airport::check_invariants`, `Member::check_invariants`)
run after every `apply`/`step` in debug builds and tests, or in release with the `paranoid` feature.

In the deterministic crates (`det`, `airport`, `raft`, `node`, `play`), trap illegal states as close to
where they arise as possible: aim for an average of at least two assertions per function. An
assertion checks a condition that should never happen in a real execution, is a side-effect-free
Boolean test, and is neither provably always true nor provably always false (a static checker
must not be able to discharge it). A failing check takes an explicit action: return an error to
the caller where the function has one, otherwise `assert!` stops the node.

The deliberate mistakes of spec ticket E4 (`raft::mistakes`, `node::mistakes`, numbered as
switches in `host::mistakes`) exist only with the `mistakes` feature: the host's tests, and
builds made on purpose to show one (`just seeds-mistake N`, `just dev-mistakes`). A normal
build, native or wasm, must never turn it on; `just check-no-mistakes` and `web/src/sim.test.ts`
check that.

## Determinism rules

Simulation code must be deterministic. `clippy.toml` and `[workspace.lints]` in `Cargo.toml`
ban the real clock, `HashMap`/`HashSet`, threads, locks and float arithmetic; use `BTreeMap`,
integer milliseconds, and avoid `usize` in saved state. Don't silence these lints; extend the
ban list in `clippy.toml` instead. Rust is pinned in `rust-toolchain.toml`.

`missing_docs` is on and clippy's `pedantic` group warns, so every public item, field and
variant needs a doc comment, and `just check` (which denies warnings) fails without one.

## Commands

| Command | What it does |
|---|---|
| `just setup` | Install the wasm target, the pinned `wasm-bindgen` CLI and web deps |
| `just build` | Build the Rust workspace, the wasm bundle and the web app |
| `just test` | The quick tests, as CI runs them (`just test-rust`, `just test-web`) |
| `just sims` | Every simulation, in release builds: the tests marked `#[ignore]` (`just sims-rust`), every web seed (`just sims-web`), `seeds`, and `play-seeds` on the invented and the real airports. CI runs them only when started by hand |
| `just check` | `rustfmt --check`, clippy (native + wasm32), TypeScript typecheck, `check-ban`, `check-layers`, `check-no-mistakes` |
| `just check-ban` | Clippy on `tests/ban-canary/`, which must report every banned item |
| `just check-layers` | Fails if `det`, `airport`, `raft`, `node` or `play` depends on `host` |
| `just check-no-mistakes` | Fails if a normal build of the CLI or either wasm crate turns on E4's `mistakes` feature |
| `just ci` | Everything CI runs on a pull request: `check`, `test`, `web-build` |
| `just dev` | Rebuild wasm, then serve the web app at http://localhost:3000 |
| `just wasm` | Rebuild only the bindings of both wasm crates (rerun after Rust changes) |
| `just dev-mistakes` | Like `just dev`, with E4's switches compiled in and offered on the replica view (never for a release) |
| `just wasm-mistakes` | Rebuild only the wasm bindings, with E4's switches; `just wasm` puts the normal ones back |
| `just run ARGS` | Run the CLI, e.g. `just run demo --seed 7` (`just run` alone prints usage) |
| `just seeds` | Play 300 seeds under faults at each level in a release build with the `paranoid` scans on (`just seeds 1000 hostile` for others); stops at the first failure and prints the command that replays it |
| `just play-seeds` | Play 1,000 live sessions of 24 sim hours each (`just play-seeds 300 6` for others, and `just play-seeds 10 3 real` for only the real airports, or `invented`) in a release build with the `paranoid` scans on, presets in turn; each must have no request refused and must reach the same fingerprint by the minute and in one stride. `airport-sim play --seed S --preset heathrow` prints one session's summary |
| `just play-motion` | Check the motion invariants M1 to M6 every 250 ms over 1,000 seeds on each preset (`just play-motion 0..20 24` for fewer: a seed of all 14 takes minutes of processor time) |
| `just play-buttons` | Press the airport page's buttons at random over 500 seeds on each preset and on ten random designs a seed, 10 sim hours each (`just play-buttons 0..50 6` for fewer), to see that nothing a person does stops the session |
| `just play-designs` | Check the motion invariants over 200 random designs for a disrupted day each (`just play-designs 20 3` for fewer and shorter) |
| `just seeds-overnight` | Play hostile seeds until one fails or you press Ctrl-C |
| `just seeds-mistake N` | Play seeds with E4's switch N on until one fails or Ctrl-C (`just seeds-mistake 3 rough 1000` starts at seed 1000); prints the failing seed, how to replay it, and what to type into `just dev-mistakes`. With 3 replicas the first few seeds catch 1, 2, 3, 5 and 9; an assertion stops 10; 7 needs `--replicas 5`; 4, 6 and 8 need the steered runs of `cargo test -p host --test mistakes switch_N -- --ignored` |
| `just fmt` / `just clean` | Format Rust / remove build outputs |

Run `just --list` for everything, grouped by setup, build, run, test and check.

Bump `wasm-bindgen` in three places together: `Cargo.toml`, `justfile`, `.github/workflows/ci.yml`.

## Quick tests and simulations

CI on a pull request runs quick unit tests only, and must stay at a few minutes. A test that plays
hours of traffic, sweeps seeds or takes more than about a second in a debug build is a simulation:
mark it ``#[ignore = "simulation: run by `just sims`"]``. `cargo test` then skips it and
`just sims` runs it. Run `just sims` before merging a change to the simulation's behaviour.

## Commits

Always write commit messages in [Conventional Commits](https://www.conventionalcommits.org/)
style (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `ci:`, `chore:`, optional scope such as
`feat(raft):`). Versions are derived from them, so semver depends on getting the type right:
`fix` is a patch, `feat` is a minor, and a `!` after the type (or a `BREAKING CHANGE:` footer)
is a major.

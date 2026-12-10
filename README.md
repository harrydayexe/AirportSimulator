# Airport Simulator

A deterministic, replicated airport simulator in Rust, running on a simulated network
inside the browser. See [`design/design-proposal.md`](design/design-proposal.md) for the plan
and [`AGENTS.md`](AGENTS.md) for layout and commands.

```sh
just setup   # one-off: wasm target, wasm-bindgen CLI, web deps
just dev     # http://localhost:3000
just ci      # check + test + build
```

Phase 1 is in place: one airport as a pure state machine (`crates/airport`), a traffic
generator, a command-line runner and a web page that draws a timeline for each runway.

```sh
just run demo --seed 7          # run the demonstration and print what happened
just run gen --seed 7 > s.json  # the same scenario as JSON: an airport and its commands
just run run s.json --json      # run any scenario file
```

Phase 2 replicates the airport with Raft on a simulated network that loses, delays and
repeats messages and crashes replicas, all decided by one seed:

```sh
just seeds                                       # 300 seeds at each fault level
just seeds-overnight                             # hostile seeds until one fails or Ctrl-C
just run replay --seed 19 --level rough --trace  # play one seed again, printing every event
```

To see that the checkers catch real mistakes, break the code on purpose with one of the
switches of ticket E4 (only these commands compile them in), then watch the failing seed in
the replica view by choosing the same seed, fault level and switch:

```sh
just seeds-mistake 3 hostile  # seeds with switch 3 on, until a checker catches one
just dev-mistakes             # the web app, with the switches offered on the replica view
```

Requires Rust (via rustup), [Bun](https://bun.sh) and [just](https://just.systems).

Licensed under the [MIT License](LICENSE).

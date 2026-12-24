# Airport Simulator

A deterministic, replicated airport simulator in Rust, running on a simulated network
inside the browser. See [`design/design-proposal.md`](design/design-proposal.md) for the plan
and [`AGENTS.md`](AGENTS.md) for layout and commands.

```sh
just setup   # one-off: wasm target, wasm-bindgen CLI, web deps
just dev     # http://localhost:3000
just ci      # check + quick tests + build
just sims    # the slow simulations and seed sweeps
```

The page opens on an airport of your own to draw and ten real ones to choose from: Heathrow, Gatwick, London City, Charles de
Gaulle, Dubai, Hong Kong, Kennedy, O'Hare, Atlanta and San Francisco. Each has its real runways,
terminals and surroundings, its usual winds and a normal day's traffic, and its own address, such as
`#airport/lhr`. Drawn with three.js, planes land, taxi, park, push back and queue to leave. Close a
runway, start a thunderstorm or have a plane declare a mayday from the bar at the bottom, then watch
planes circle the airport and the queue build and recover in the panel. Two maydays in three stop on
the runway while the emergency services attend, which shuts it for a while.
Drag to move the view, scroll to zoom, click a plane (or find it by name
from the top strip) to see what it is doing, and press Space to pause. The airport's name at the top
leads back to the others.

**Custom**, the first card, opens a plan with a terminal on it. Choose one of six terminals and draw one
to four parallel runways round it, with a mouse, a finger or the keyboard; the taxiways, parking and
queues are worked out for you. Then open it like any other airport. Traffic depends on the terminal, not
the runways, so too few of them shows. The address holds the whole design, such as
`#airport/custom/medium-wide/0.670.3000/-300.-680.2800`, so a link is enough to share one.

The other pages (the runway timeline, the replica view and a flat map for
debugging) are in the menu at the top left.

Phase 1 is in place: one airport as a pure state machine (`crates/airport`), a traffic
generator, a command-line runner and a page that draws a timeline for each runway.

```sh
just run demo --seed 7          # run the demonstration and print what happened
just run gen --seed 7 > s.json  # the same scenario as JSON: an airport and its commands
just run run s.json --json      # run any scenario file
just run play --design large-wide/0.670.3000 --hours 24  # a day at an airport someone drew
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
just seeds-mistake 3 hostile  # seeds with switch 3 on, until a checker catches one or Ctrl-C
just dev-mistakes             # the web app, with the switches offered on the replica view
```

With three replicas, as on the replica view, the first few seeds catch switches 1, 2, 3, 5
and 9. An assertion in the code stops switch 10 before any checker sees it, which the browser
cannot show; switch 7 needs five replicas (`seeds --replicas 5`); and random faults catch
4, 6 and 8 rarely or never, so `just seeds-mistake` may run on until stopped:
`cargo test -p host --test mistakes switch_N -- --ignored` catches them in runs steered to the history
that does harm.

Requires Rust (via rustup), [Bun](https://bun.sh) and [just](https://just.systems).

Licensed under the [MIT License](LICENSE). Airport data from
[OurAirports](https://ourairports.com/), which is in the public domain. Map data ©
[OpenStreetMap contributors](https://www.openstreetmap.org/copyright), under the Open Database
Licence.

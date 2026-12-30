# Airport Simulator

A deterministic airport simulator written in Rust and running in the browser as WebAssembly. Pick one of
ten real airports, close a runway or start a thunderstorm, and watch the traffic cope.

**Try it at [airportsim.harryday.dev](https://airportsim.harryday.dev).**

I live under the Heathrow flight path and have recently become fascinated by airports. I was looking for
a new project after a few that I was never happy enough with to publish, and then I saw
[TigerBeetle's demo](https://tigerbeetle.com/blog/2023-07-11-we-put-a-distributed-database-in-the-browser/)
and wanted to build something similar.

I had a few goals:

- **A completely deterministic core**, which can be tested over huge stretches of simulated time.
- **A distributed system around that core**, to learn how systems like TigerBeetle keep their copies
  consistent. It should be designed for real machines, but easy to demo on the web.
- **A good use of Rust.** I wanted to put [the Rust I've been learning](https://harryday.dev/blog/posts/learning-rust)
  to work on something it is especially good at: a deterministic core, with a WebAssembly API that React
  can call.
- **A cool demo for my website.**

## Getting started

### Prerequisites

- Rust, via [rustup](https://rustup.rs)
- [Bun](https://bun.sh)
- [just](https://just.systems)

Docker is only needed to build the production image.

### Install and run

```sh
just setup   # one-off: wasm target, wasm-bindgen CLI, web deps
just dev     # http://localhost:3000
```

### Test

```sh
just ci      # check + quick tests + build
just sims    # the slow simulations and seed sweeps
```

Run `just` to list every command.

## What I built and why

The project grew in three stages. Run it locally to see all three, each on its own page in the menu; the
live site has only the last. 

### The runway timeline

Everything else depends on the core being deterministic, so that came first. `crates/airport` is one
airport as a pure state machine: commands go in, outputs come out, and time only moves when a command
says so. The same seed always gives the same result, natively or in the browser, so a test can play
through long stretches of traffic quickly and any failure can be replayed exactly.

Around it are a traffic generator, a command-line runner and a page (`#runways`) that draws a timeline
for each runway.

```sh
just run demo --seed 7          # run the demonstration and print what happened
just run gen --seed 7 > s.json  # the same scenario as JSON: an airport and its commands
just run run s.json --json      # run any scenario file
```

### The Raft replicas

Next I wanted to know how to take that deterministic core and design a distributed system around it. If
every replica starts in the same state and applies the same commands in the same order, they all stay
identical, so the hard part is agreeing on that order. That is Raft's job, and `crates/raft` implements it
from scratch, because learning how it works was the point.

The replicas never touch a clock, network or disk directly. A host does that for them, and the only host
built so far is a simulated one, which runs them all in one program, natively or in the browser. A host
for real machines could run the same replicas unchanged.

The simulated network loses, delays and repeats messages and crashes replicas, all decided by one seed.
Checkers test Raft's safety rules after every event, and any seed can be replayed exactly, on the command
line or in the replica view (`#replicas`).

```sh
just seeds                                       # 300 seeds at each fault level
just seeds-overnight                             # hostile seeds until one fails or Ctrl-C
just run replay --seed 19 --level rough --trace  # play one seed again, printing every event
```

#### Breaking it on purpose

To show that the checkers catch real mistakes, ten classic Raft bugs can be switched on. Only these
commands compile them in. Find a failing seed, then choose the same seed, fault level and switch in the
replica view to watch it:

```sh
just seeds-mistake 3 hostile  # seeds with switch 3 on, until a checker catches one or Ctrl-C
just dev-mistakes             # the web app, with the switches offered on the replica view
```

| Switches | How they are caught |
|---|---|
| 1, 2, 3, 5, 9 | Within the first few seeds, with three replicas |
| 10 | By an assertion in the code, before any checker sees it, so the browser can't show it |
| 7 | Only with five replicas (`seeds --replicas 5`) |
| 4, 6, 8 | Rarely or never by random faults; use `cargo test -p host --test mistakes switch_N -- --ignored` |

### The simulator demo

The replica view did its job, but it wasn't much fun to play with. So I went back to the airport itself
and built the full simulator that is now [live](https://airportsim.harryday.dev). It runs a single copy
of the airport, not the replicated one.

It offers ten real airports: Heathrow, Gatwick, London City, Charles de Gaulle, Dubai, Hong Kong, Kennedy,
O'Hare, Atlanta and San Francisco. Each has its real runways, terminals and surroundings, its usual winds
and a normal day's traffic, and its own address, such as
[`#airport/lhr`](https://airportsim.harryday.dev/#airport/lhr). The rules, timing and motion are in Rust
(`crates/play`); the browser only draws them, with three.js.

Close a runway, start a thunderstorm or have a plane declare a mayday, then watch planes circle the
airport and the queue build and recover in the panel. Two maydays in three stop on the runway while the
emergency services attend, which shuts it for a while.

- Drag to move the view and scroll to zoom.
- Click a plane, or find it by name from the top strip, to see what it is doing.
- Press Space to pause.

## How AI was used

Much of this project was written by Claude, and the git history shows which parts. Commits signed with my
own key were at least mostly written by me, or reviewed by me before I committed them. Commits authored by
Claude were made by an autonomous agent. My post on autonomous agents explains
[how I keep the two apart](https://harryday.dev/blog/posts/forbidden-fruit-autonomous-agents#attribution-and-provenance).

### What I worked on myself

Most of my handwritten code is in the groundwork for the Raft replicas:

- the first version of the Raft member: its state, timers, and handling of terms and votes
- the `Node` trait and the messages nodes exchange
- the first simulated host, with its clock, event queue and seeds

My signed commits also include many of the airport's invariants and tests, and several of the design
documents.

### What autonomous agents wrote

- almost all of the simulator demo: `crates/play`, the airport page and the ten airports
- the project setup and the first version of the airport state machine
- the rest of the Raft implementation, built on my groundwork: running elections, copying and repairing
  the log, and committing entries
- the replica, the fault injection, the checkers and the replica view

## Licence and credits

The code is licensed under the [MIT License](LICENSE). Two things in it come from elsewhere:

- Runway positions, lengths and thresholds are from [OurAirports](https://ourairports.com/), which
  is in the public domain.
- The buildings in `crates/play/src/airports/layouts.rs` and everything in
  `crates/play/src/airports/surroundings.rs` were traced by eye from OpenStreetMap, ©
  [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), which is available under the
  [Open Database Licence](https://opendatacommons.org/licenses/odbl/1-0/). That licence, not the MIT
  one, may cover this data, so keep the credit wherever you show it.

`just wasm` collects the licences of the packages and crates in the web app, and every page that shows
an airport links to them.

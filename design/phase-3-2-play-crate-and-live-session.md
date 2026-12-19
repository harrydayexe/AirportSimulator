# Phase 3-2: the play crate and live session

> [!summary] In short
> Phase 3-1 made the airport realistic. This phase lets a browser run it live. A new crate, `play`, wraps one `Airport` in a session that feeds it endless seeded traffic and seeded surprises, keeps a sim clock with speed and pause, and takes commands from the user at any moment. It also works out where every aircraft is at any time. A thin crate, `play-wasm`, exposes the session to the browser through typed wasm-bindgen classes, enums and typed arrays. TypeScript only draws what it is given and sends button presses back. The phase ends with a plain top-down debug map. The isometric scene is phase 3-3.

**Status: draft for review.** Reviewed against commit `16bd475`. The decisions in section 2 are Harry's.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page that runs it as WebAssembly. `crates/airport` is a pure state machine with one entry point, `Airport::apply(&Command) -> Vec<Output>`. Time moves only through `Command::AdvanceTime`. Phase 3-1 (`design/phase-3-1-airport-logic-improvements.md`) gave flights a full life: approach, landing, gate, turnaround, taxi and take-off. The new browser demo is an airport that people disrupt on purpose, to watch it recover. There is no score.

**Before you start.**
1. Read `AGENTS.md`.
2. Read `crates/airport/src/command.rs`, `config.rs`, `layout.rs`, `traffic.rs`, `scenario.rs` and `state/ground.rs`. Skim `state.rs` for `Snapshot`.
3. Read `crates/wasm/src/lib.rs`, `web/src/sim.test.ts` and the `justfile`, to see how the browser build and the native-against-wasm test work today.
4. Read all of this plan once. Later tickets explain why earlier ones are shaped as they are.
5. Run `just ci` and check it passes.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing.
- **Rust does every calculation.** TypeScript draws what the session gives it and calls the session when a button is pressed. If a TS function needs geometry, timing or a rule, that work belongs in `play`.
- **Keep it deterministic.** No floats, clocks, hash maps or threads in `play`, as in `airport`. The workspace lints already ban them. Never silence them. Positions are integers.
- **Never panic on input.** A command, record or option the user can send is rejected with a reason. Assertions are only for bugs, and follow `AGENTS.md`: aim for two per function, `assert!` not `debug_assert!`.
- **Don't change the airport's behaviour.** `play` reads the airport's outputs and snapshot. The only `airport` change in this phase is ticket P2's traffic parameter. If motion needs a fact the airport doesn't give, stop and ask.
- Write self-documenting code. Use doc comments on public items, and no inline comments that explain or warn.
- Use Conventional Commits. `play` and `play-wasm` are new, so their first commits are `feat(play):` and `feat(play-wasm):`.

**Stop and ask Harry if** a rule here contradicts another, a test listed as unchanged has to change, the airport has to change beyond P2, or a number marked **Check** looks wrong once you see it moving.

**What has been tested.** Nothing in this phase has been prototyped. The facts in section 1 were read from the code at `16bd475`. The cosmetic numbers (speeds, offsets, surprise rates) are first guesses, marked **Check**.

## 1. Where things stand after phase 3-1

Everything in 3-1 is built: AL1 to AL13, plus fixes found while reviewing it. These facts shape this phase.

| Fact | Where | What it means here |
|---|---|---|
| The browser can only run a whole scenario. `runScenario` returns every output as JSON at the end. | `crates/wasm/src/lib.rs` | A live session needs a new API. |
| `scenario::demo` and the browser use `AirportConfig::demo()`: no positions, no gates. `demo_with_ground()` exists but only tests use it. | `scenario.rs`, `config.rs` | The live session uses airports with ground, through presets. |
| Every movement output says when it ends: `ApproachStarted.lands_ms`, `Landed.vacated_ms`, `GateAssigned.parks_ms`, `PushedBack.ready_ms`, `Rerouted.ready_ms`, `Departed.vacated_ms`. | `command.rs` | Motion can be worked out from outputs alone. No second "forecast" airport is needed, unlike the first pivot plan. |
| `Landed.at_ms` is when the plane crosses the threshold. `Departed.at_ms` is the start of the take-off roll and `vacated_ms` is lift-off. | `command.rs` | Both ends of each runway movement are known. |
| Taxi time is the Manhattan distance at 15 kt, `layout::taxi_ms`. Arrivals taxi from the runway's centre point to the terminal's point. Departures taxi from their terminal's point (terminal 1 for flights with no gate) to the threshold of the end in use. Pushback adds `START_UP_MS` (4 min) first. | `layout.rs`, `state/ground.rs` | Any path made of east-west and north-south legs, with the same total length, matches the engine's timing exactly. |
| A rerouted departure is timed as if it first reaches its old take-off point: new `ready_ms` = `max(old ready_ms, now)` + taxi from the old point to the new one. With no runway to go to, it waits at the old point. | `state/ground.rs` `reroute` | Motion can follow the old route to its end and then the new one, and still meet every time. |
| Terminals are points. There are no gate, apron or taxiway positions. | `config.rs` | `play` adds cosmetic gates and taxi lines, keeping the engine's timing. |
| `Snapshot` has no aircraft positions, only queues, approaches, gates and stands at one instant. | `state.rs` | Motion is rebuilt from outputs, as above. |
| `traffic::generate` numbers flights from 100 on every call. | `traffic.rs` | Generating traffic an hour at a time would reuse identifiers, which the airport rejects. Ticket P2. |
| `mix`, used to split one seed into many streams, lives in `host`. `play` must not depend on `host`. | `host/src/hash.rs` | Ticket P1 moves it to `det`. |
| The CLI turns outputs into text in `describe` and `describe_ground`. | `crates/cli/src/main.rs` | Ticket P7 moves this into `play` so the browser and the CLI share it. |

## 2. Decisions this plan makes

| Decision | Detail |
|---|---|
| **Rust does all calculation** | Motion, geometry, timing, text, stats and every rule live in Rust. TS draws and sends commands. |
| **Two new crates** | `play` holds the logic and is tested natively. `play-wasm` is the browser binding: wasm-bindgen types and forwarding, no logic. This matches how `wasm` wraps `host` today. |
| **Rust owns the clock** | The session keeps sim time, speed and pause. The browser only reports how much real time has passed. |
| **Seeded surprises now** | Maydays, incidents, storms, fog and wind shifts, drawn from the session's seed. |
| **A typed browser API** | wasm-bindgen classes, exported enums and typed arrays, not JSON strings. The generated `.d.ts` is the TS types. JSON is used only for saved records. |
| **The Raft demo stays as it is** | Its page, crates and tests keep working. Nothing here depends on it, and removing it is a separate decision. |
| **The isometric scene comes later** | This phase ends with a plain top-down debug map (ticket P9). Phase 3-3 replaces it with Three.js. |

## 3. How the pieces fit

```mermaid
flowchart LR
    subgraph BR [Browser]
        RAF[animation frame]
        BTN[buttons]
        DRAW[draw]
    end
    subgraph PW [play-wasm]
        TICK[tick]
        CMD[command methods]
        COLS[frame columns, events, stats]
    end
    subgraph PL [play]
        CLOCK[clock, speed, pause]
        FEED[traffic feed]
        SUR[surprises]
        LOG[command log]
        AP[Airport]
        MOT[motion planner]
        FRAME[frame]
    end
    RAF --> TICK
    BTN --> CMD
    TICK --> CLOCK
    CMD --> LOG
    CLOCK --> AP
    FEED --> AP
    SUR --> AP
    LOG --> AP
    AP -- outputs --> MOT
    MOT --> FRAME
    FRAME --> COLS
    COLS --> DRAW
```

On each animation frame, TS calls `tick` with the real milliseconds since the last frame. The session turns that into sim time and plays everything due up to the new time, in order. Then TS reads the frame's columns and draws them. A button press calls a command method, which applies at the current sim time and goes in the log.

### Order within one tick

`Session::advance_to(t)` repeats until nothing is left before `t`:

1. Find the earliest due item among the traffic feed, the surprise schedule and the replay log (when replaying a record). Ties go in that order, then by the order the item was added.
2. `AdvanceTime` to that item's time, then apply it.
3. Hand every output to the motion planner, in order.

Then it sends a final `AdvanceTime { now_ms: t }`. A user command arriving between frames is stamped with the current sim time. Everything due at or before that time has already run, so a replay does the same: at time `t`, scheduled items due at `t` run before logged user commands stamped `t`.

**Why frame timing can't change the result.** AL2 made the airport tick-independent: how `AdvanceTime` is sliced never changes an outcome. Scheduled items run at their exact times, not at frame times. The only inputs whose timing depends on the browser are user commands, and the log records their sim time. A test checks this (P5).

## 4. The browser API

These are suggested shapes. The names on the JS side are camelCase through `js_name`.

### Rules for the binding

- **Nothing is allocated per frame that JS must free.** wasm-bindgen objects returned to JS hold Rust memory until `.free()` is called. Per-frame data is returned as typed arrays, which are plain JS copies. Objects (`Layout`, `Airfield`, `Stats`, records) are returned only when they change or are asked for, and TS frees them.
- **Copies, not views.** `unsafe_code` is forbidden, so no zero-copy views into wasm memory. A few hundred values per frame cost nothing to copy.
- **Times cross the boundary as whole sim seconds in `u32`.** Inside Rust they stay in milliseconds. The seed is the only `u64`, which is a `bigint` in JS.
- **Positions are decimetres east and north of the airport origin, as `i32`**, the engine's metres times ten. Heights are decimetres above the ground. Headings are tenths of a degree true, 0 to 3,599. TS turns these into scene units and radians. That conversion is drawing, not a rule.
- **Enums are exported C-style enums**, which become TS enums. Their numbers are part of the API: add variants at the end and never reorder them. Records use serde names, never these numbers.
- **Errors throw.** Constructors and anything that parses return `Result<_, JsError>`. Commands never throw: they return a `CommandResult`.
- **A panic is a bug, and it kills the session.** In WebAssembly it traps with a `RuntimeError`, and the instance can't be used again. TS catches it and shows a "simulation stopped" banner with the seed. Each `CommandResult` carries the logged command as JSON, so TS can keep a copy of the log without understanding it and offer it for a bug report.
- **TS never hand-writes types for this API.** It imports them from the generated bindings.

### Types

```rust
#[wasm_bindgen] pub enum Preset { ParallelsAndCrossing, SingleRunway, CloseParallels }
#[wasm_bindgen] pub enum Speed { Paused, X1, X5, X20, X60, X120 }
#[wasm_bindgen] pub enum TrafficLevel { Quiet, Normal, Busy }
#[wasm_bindgen] pub enum SurpriseLevel { Off, Occasional, Frequent }

#[wasm_bindgen] pub enum Phase {
    Inbound, Holding, Approach, GoAround, Rollout, TaxiIn, WaitingForGate,
    AtGate, AtStand, Pushback, TaxiOut, HoldingShort, TakeOffRoll, Climb, Diverting,
}

#[wasm_bindgen]
pub struct SessionOptions {
    pub seed: u64,
    pub preset: Preset,
    pub traffic: TrafficLevel,
    pub rush_hours: bool,
    pub surprises: SurpriseLevel,
    pub speed: Speed,
}
```

`SessionOptions` has a constructor with the defaults: seed 1, `ParallelsAndCrossing`, `Normal`, rush hours on, `Occasional`, `X20`.

### The session

```rust
#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new(options: &SessionOptions) -> Result<Session, JsError>;
    #[wasm_bindgen(js_name = fromRecord)]
    pub fn from_record(json: &str) -> Result<Session, JsError>;

    // Time
    pub fn tick(&mut self, real_elapsed_ms: u32);
    #[wasm_bindgen(js_name = setSpeed)] pub fn set_speed(&mut self, speed: Speed);
    pub fn speed(&self) -> Speed;
    #[wasm_bindgen(js_name = nowS)] pub fn now_s(&self) -> u32;
    #[wasm_bindgen(js_name = clockText)] pub fn clock_text(&self) -> String;

    // Per frame: one row per aircraft, the same order in every column
    #[wasm_bindgen(js_name = aircraftIds)] pub fn aircraft_ids(&self) -> Vec<u32>;
    #[wasm_bindgen(js_name = aircraftX)] pub fn aircraft_x(&self) -> Vec<i32>;
    #[wasm_bindgen(js_name = aircraftY)] pub fn aircraft_y(&self) -> Vec<i32>;
    #[wasm_bindgen(js_name = aircraftZ)] pub fn aircraft_z(&self) -> Vec<i32>;
    #[wasm_bindgen(js_name = aircraftHeading)] pub fn aircraft_heading(&self) -> Vec<u16>;
    #[wasm_bindgen(js_name = aircraftPhase)] pub fn aircraft_phase(&self) -> Vec<u8>;
    #[wasm_bindgen(js_name = aircraftFlags)] pub fn aircraft_flags(&self) -> Vec<u8>;
    #[wasm_bindgen(js_name = rosterChanges)] pub fn roster_changes(&mut self) -> Vec<RosterEntry>;
    #[wasm_bindgen(js_name = airfieldVersion)] pub fn airfield_version(&self) -> u32;
    pub fn events(&mut self) -> Vec<EventLine>;

    // When asked for
    pub fn layout(&self) -> Layout;
    pub fn airfield(&self) -> Airfield;
    pub fn stats(&self) -> Stats;
    pub fn history(&self) -> History;
    pub fn record(&self) -> String;

    // Commands, applied at the current sim time
    #[wasm_bindgen(js_name = closeRunway)] pub fn close_runway(&mut self, runway: &str, minutes: u16) -> CommandResult;
    #[wasm_bindgen(js_name = openRunway)] pub fn open_runway(&mut self, runway: &str) -> CommandResult;
    #[wasm_bindgen(js_name = groundStop)] pub fn ground_stop(&mut self, scope: StopScope) -> CommandResult;
    #[wasm_bindgen(js_name = liftGroundStop)] pub fn lift_ground_stop(&mut self) -> CommandResult;
    #[wasm_bindgen(js_name = setWind)] pub fn set_wind(&mut self, direction_deg: u16, speed_kt: u16, gust_kt: Option<u16>) -> CommandResult;
    #[wasm_bindgen(js_name = setConditions)] pub fn set_conditions(&mut self, visibility: Visibility, surface: Surface) -> CommandResult;
    #[wasm_bindgen(js_name = setGates)] pub fn set_gates(&mut self, terminal: &str, gates: u16) -> CommandResult;
    #[wasm_bindgen(js_name = setRunwayMode)] pub fn set_runway_mode(&mut self, runway: &str, mode: RunwayMode) -> CommandResult;
    #[wasm_bindgen(js_name = declareEmergency)] pub fn declare_emergency(&mut self, aircraft_id: u32, kind: Emergency) -> CommandResult;
    #[wasm_bindgen(js_name = setSurprises)] pub fn set_surprises(&mut self, level: SurpriseLevel) -> CommandResult;
}
```

- `StopScope`, `Visibility`, `Surface`, `RunwayMode` and `Emergency` get mirror enums in `play-wasm`, converted with `From`. The airport crate doesn't depend on wasm-bindgen.
- `tick` caps `real_elapsed_ms` at 250, so a tab coming back from the background doesn't jump hours. **Check.**
- `aircraftFlags` bits: 1 emergency (pan-pan), 2 mayday, 4 delayed more than 15 minutes, 8 diverting.
- `declareEmergency` takes the aircraft's ID from the frame, so TS never handles flight names. It is rejected unless that aircraft is a waiting flight in the airport's queue.
- User closures and stops use `Reason::Other`. Surprises use `Incident` and `Storm`. A user action then never replaces a surprise's closure, and the other way round.
- `closeRunway` turns `minutes` into `reopens_ms = now + minutes`, at most a day, as the airport requires.
- `setGates` is capped at the stands the layout drew for that terminal (P3), and rejected above it.

### Values returned

| Type | Fields | When TS asks |
|---|---|---|
| `RosterEntry` | `id`, `flight`, `aircraft` (ICAO), `wake`, `arriving` (bool), `emergency`, `removed` (bool) | Every frame. Empty unless something changed. The ID stays with the physical aircraft. The flight name changes when an arrival leaves as its onward flight. |
| `EventLine` | `at_s`, `kind` (enum), `severity` (`Info`, `Warning`, `Alert`), `flight` (optional), `runway` (optional), `text` | Every frame. Empty unless something happened. `text` comes from the shared `describe` (P7). |
| `Layout` | Runways (both names, both thresholds, width), terminals (name, point, gate stands with position and heading), taxi lines (flat `Int32Array` of points with offsets), holding fixes, bounds | Once per session. |
| `Airfield` | Per runway: active end (optional), mode, closed until (optional seconds), inspection until (optional), approaches. Gates: open count and occupancy. Wind, gust, visibility, surface, ground stops with scope. | When `airfieldVersion` changes. |
| `Stats` | Waiting to land, on approach, holding short, at gates, waiting for a gate, landed, departed, diverted, cancelled, average delay over the last hour, movements over the last hour | A few times a second. |
| `History` | Columns sampled every 5 sim minutes: time, average delay, waiting flights, movements, diversions | When the recovery chart redraws. This is the curve the demo exists to show. |
| `CommandResult` | `accepted`, `message` (why it was refused, else empty), `logged` (the log entry as JSON) | After each command. |

Strings returned in exported structs need `getter_with_clone`. `Vec` of exported structs is supported by the pinned wasm-bindgen 0.2.130.

## 5. Motion

The planner turns commands and outputs into one track per physical aircraft: a list of legs, each with a phase, a path, a start time and an end time. `position_at(t)` finds the leg and the point along it. The geometry is cosmetic. The times are the engine's, and the points it fixes are anchors.

### Rules

- **Timing comes from the engine.** A leg's speed is its path length divided by its duration, so a cosmetic detour, such as a pier to a gate, never makes a plane late.
- **Anchors are exact.** At each time the engine fixes, the aircraft is exactly at the matching point (table below).
- **Position is continuous.** When an output replaces a plan mid-leg, such as a go-around, a reroute, or an approach starting from a hold, the new leg starts with a blend. For a duration `B`, the position moves from where the old track would be to where the new one is, eased. `B` is 60 s, or half the time to the next anchor if that is less. **Check.**
- **A forced blend is counted.** If the engine picks an order the scene couldn't foresee, for example a departure rolling that wasn't first in its line, the roll starts from where the plane is and blends onto the runway within 10 s. `forced_blends` counts these. A test keeps them under 1% of movements.
- **Integer maths only.** Straight legs interpolate in `i64`. Arcs use the integer sine table in `layout.rs`, interpolated between whole degrees so motion stays smooth at 120×.
- **The track is fixed by what has already happened.** `position_at(t)` is asked only for `t` up to the session clock, so the planner never guesses ahead of the airport.

### Phases

| Phase | Path | Starts | Ends | Anchor |
|---|---|---|---|---|
| Inbound | A point on the scene edge, chosen from the seed and flight, to its holding fix | `asked_ms - INBOUND_MS` (8 min, **Check**), or acceptance if later | `asked_ms`, or sooner with a blend if its approach starts first | — |
| Holding | An orbit through the holding fix, stacked 300 m apart in height | `asked_ms` | `ApproachStarted.at_ms` or `Diverted.at_ms` | — |
| Approach | Final approach fix to threshold, on the extended centreline, 3° glide | `ApproachStarted.at_ms` | `lands_ms` | At the threshold, height 0, at `lands_ms` |
| GoAround | Climb straight ahead from the threshold, then a blend back to its hold | `WentAround.at_ms` | Rejoins Holding | — |
| Rollout | Threshold to the runway's centre point, slowing evenly | `Landed.at_ms` | `Landed.vacated_ms` | At the threshold at `at_ms` and at the centre at `vacated_ms` |
| WaitingForGate | A remote spot beside the runway's centre | `WaitingForGate.at_ms` | `GateAssigned.at_ms` | — |
| TaxiIn | Centre, off the runway, east-west and north-south legs to the terminal point, then to the gate stand | `GateAssigned.at_ms` | `parks_ms` | At the stand at `parks_ms` |
| AtGate | The stand | `parks_ms` | `PushedBack.at_ms` | — |
| AtStand | A remote stand near terminal 1, for departures with no arriving aircraft | When the departure is accepted | `PushedBack.at_ms` | — |
| Pushback | 60 m back from the stand, then still while starting up | `PushedBack.at_ms` | `at_ms + START_UP_MS` | — |
| TaxiOut | East-west and north-south legs to its place in the line behind the take-off point | `at_ms + START_UP_MS` | `ready_ms` | At its line place at `ready_ms` |
| HoldingShort | Its line place. The front of the line is the take-off point. | `ready_ms` | `Departed.at_ms` | — |
| TakeOffRoll | Along the runway from the take-off point, speeding up evenly | `Departed.at_ms` | `Departed.vacated_ms` | At the take-off point at `at_ms` |
| Climb | Straight ahead, climbing, then removed | `vacated_ms` | `vacated_ms + 3 min` (**Check**) | — |
| Diverting | From where it is to the nearest scene edge, then removed | `Diverted.at_ms` | `+ 3 min` (**Check**) | — |

- **Holding fixes.** There is one per runway end, on the extended centreline at the final approach fix, `final_approach_nm` out. A waiting arrival holds at the fix of an active end, the one with fewest holders. It moves, with a blend, when `ActiveRunways` changes. If its approach goes to another end, the opening blend covers the distance.
- **Lines behind take-off points.** The order is the airport's queue order for that runway: emergency, then asked time, then filing order. The front of the line is the take-off point, so the next departure is usually there already.
- **Reroutes** follow section 1: carry on to the old take-off point, then a new TaxiOut from there. No blend is needed, and both times are met.
- **Onward flights.** At `PushedBack`, the aircraft at the gate takes the onward flight's name: same ID, new `RosterEntry`. `Cancelled` departures never get a track.
- **Gates.** Each terminal gets a pier from its point, with gates on both sides 80 m apart (**Check**). The stand count is the larger of the configured gates and the preset's cap (P3). Closed gates still show, greyed out in TS from `Airfield`.

### Planner invariants

These are assertions in the planner, and properties checked across seeds in its tests.

| ID | Rule |
|---|---|
| M1 | Every flight the airport is handling has exactly one track, and every live track belongs to a flight the airport is handling, or to one climbing out or diverting away. |
| M2 | Every anchor in the table is met exactly, apart from forced blends. |
| M3 | Over any 1 s of sim time, no aircraft moves further than 200 m. That's about 390 kt, above any speed the scene uses. **Check.** |
| M4 | No two aircraft are on the same gate stand, line place or remote spot. |
| M5 | An aircraft is on a runway's surface only in Rollout, TakeOffRoll, or the last part of Approach, and only on the runway the airport named. |
| M6 | Legs of a track never overlap in time and leave no gaps. |

## 6. Build order

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 | P0 | Confidence that 3-1 holds up over thousands of seeds, with ground. |
| 2, 3 | P1, P2 | `mix` in `det`. Traffic that can be generated an hour at a time. |
| 4 | P3 | `play` exists, with presets and scene geometry. |
| 5 | P4 | Motion, tested natively. |
| 6 | P5 | A native session: clock, endless traffic, command log, records and replay. |
| 7 | P6 | Seeded surprises. |
| 8 | P7 | Event text, stats and history. |
| 9 | P8 | `play-wasm`, wired into `just` and CI, with the native-against-wasm test. |
| 10 | P9 | A debug map in the browser. **The phase ends here.** |

## 7. Tickets

Names in code are suggestions unless a rule depends on them.

### P0. Check phase 3-1 over many seeds
*Needs: nothing · Small*

**Why.** The last 3-1 commit (`16bd475`) still fixed a bug where the tick changed the result, so build on it only after a long run.

**Build.**
- Run `AIRPORT_SEEDS=0..5000 cargo test --release -p airport --test invariants`.
- Check that the random airports in `invariants.rs`, including the tick-independence test, include airports with ground and linked traffic. Add them if not.
- Fix any failure, each as its own `fix(airport):` commit with a test that replays it.

**Done when.** 5,000 seeds pass, with ground included.

### P1. Move `mix` into `det`
*Needs: nothing · Small*

**Why.** `play` needs to split its seed into streams, and must not depend on `host`. `det` is where shared deterministic tools live.

**Build.** Move `mix` and its tests (`mix_is_pinned` and the others) from `host/src/hash.rs` to `det`. `host` calls `det::mix`. The pinned values must not change, or every printed seed stops replaying.

**Done when.** `host`'s tests pass unchanged, and `just seeds` gives the same results as before.

### P2. Flight numbers that continue across calls
*Needs: nothing · Small*

**Why.** The session generates traffic an hour at a time, forever. `generate` numbers flights from 100 on every call, so the second hour would reuse identifiers.

**Build.**
- Add `TrafficParams.first_number: u32`. `TrafficParams::new` sets it to 100, so existing callers and generated scenarios don't change.
- Add a function that returns the next free number after a generated list: `first_number` plus the identifiers used, where a landing with an onward flight uses two. Check T3's "every identifier used once" also holds across two calls chained this way.

**Done when.** Today's scenarios are byte-identical, and 48 one-hour chunks chained together never reuse an identifier.

### P3. The `play` crate, presets and scene geometry
*Needs: P1 · Medium*

**Why.** Everything else needs a crate, an airport and a scene to place things in.

**Build.**
- `crates/play`, depending on `det`, `airport`, `serde` and `serde_json` only. Add it to `check-layers`, so it can never depend on `host`, and to `AGENTS.md`'s structure.
- **Presets.** Each one validates with `Airport::new` and has gates, so motion has somewhere to go.

| Preset | Runways | Terminals |
|---|---|---|
| ParallelsAndCrossing | `AirportConfig::demo_with_ground()` | As there: two of 20 gates |
| SingleRunway | `09/27`, 3,200 m, centre (0, 0) | One at (0, -900), 24 gates |
| CloseParallels | `09L/27R` and `09R/27L`, 3,400 m, centres (0, 115) and (0, -115), 230 m apart | One at (0, -1,000), 40 gates |

  **Check** that each layout gives sensible capacity once moving. CloseParallels should show the wake tie of AL7.
- **Scene geometry** (`play::scene`), worked out once from the config:
  - The runway thresholds, from `layout::thresholds`, and a width of 45 m.
  - The final approach fix and holding fix of each runway end.
  - Gate stands on piers (section 5), and remote stands near terminal 1.
  - Remote spots beside each runway's centre, for planes waiting for a gate.
  - Taxi lines for TS to draw: the east-west and north-south routes that motion uses, from each runway's centre to each terminal, and from each terminal to each take-off point.
  - Scene bounds and edge points for Inbound, Climb and Diverting.
- All of it in integer decimetres.

**Done when.** Each preset builds, its geometry is inside its bounds, no two stands overlap, and every taxi line has the same Manhattan length as `layout::taxi_ms` assumes.

### P4. Motion planner
*Needs: P3 · Large. The hardest ticket here*

**Why.** This is what makes the demo something to watch, and doing it in Rust lets the rules in section 5 be tested.

**Build.**
- `play::motion::Planner` with `observe_command(at_ms, &Command)` and `observe_output(&Output)`. Commands give it filing times, `asked_ms`, onward flights and aircraft types. Outputs give everything else.
- `Track` and `Leg` as in section 5. `Planner::frame(t, &mut FrameColumns)` fills the columns for every live aircraft. It reuses the vectors, so a frame allocates nothing once warm.
- Blends, forced blends and the `forced_blends` counter.
- Remove a track at the end of Climb or Diverting.
- The invariants M1 to M6 as assertions where they are cheap, and all of them in `Planner::check_invariants`, run as `AGENTS.md` describes for whole-state scans.

**Tests.** Write these in `crates/play/tests/motion.rs`, without calling the planner's own geometry to get expected values.
- One arrival on an empty preset: check its position by hand at the start of final, halfway down final, the threshold, the end of rollout, halfway along its taxi and at its gate.
- A go-around from a closure, with the plane continuous through it.
- A reroute when the departure's runway closes mid-taxi, with both `ready_ms` met.
- An onward flight: same ID, new name at pushback.
- M1 to M6 over 1,000 seeds of a disrupted day on each preset, sampled every 250 ms of sim time.
- `forced_blends` under 1% of movements over those seeds.

**Done when.** The tests pass, and the planner has no floats and no allocation per frame once warm.

### P5. The native session
*Needs: P2, P4 · Medium*

**Why.** This is the live session itself, built and tested natively before any browser code.

**Build.**
- `play::Session` holding the `Airport`, the `Planner`, the clock and speed, the traffic feed, the command log, and the surprise schedule (empty until P6).
- **Clock.** Sim time 0 is 06:00 on day 1, so the morning peak comes early. `clock_text` gives "Day 1, 06:00". `tick(real_ms)` advances by `min(real_ms, 250) × speed`. Paused does nothing.
- **Traffic feed.** It keeps at least two hours generated ahead, one hour per call, with linked arrivals and departures. Streams come from `det::mix(seed, tag)` with fixed named tags, never derived from enum order: `TAG_TRAFFIC = 1`, `TAG_SURPRISES = 2`, `TAG_SCENE = 3`, and each hour's traffic seed is `mix(mix(seed, TAG_TRAFFIC), hour)`. Only hour 0 has departures of its own, because the gates start empty. Each hour has `hold_ms` drawn from 20 to 60 minutes (**Check**). Numbering continues with P2.

| Traffic level | Arrivals an hour, on average |
|---|---|
| Quiet | 15 |
| Normal | 30 |
| Busy | 45 |

  **Check.** With 40 gates and a 60-minute turnaround, Busy is meant to jam the gates: that's a delay that carries over.
- **Rush hours.** If on, hour `h`'s rate is the level's rate × `PROFILE[h % 24]` ÷ the profile's mean. The profile is low overnight, with peaks at 07:00 to 09:00 and 17:00 to 19:00. **Check.**
- **Advance loop and ordering** exactly as section 3.
- **Command log.** Every user command, accepted or not, with its sim time. Changes of surprise level are logged too, because they change what happens. Speed and pause are not, because they don't.
- **Records.** JSON: `{ format: 1, seed, options, commands: [{ at_ms, command }], end_ms, fingerprint }`. `from_record` replays the logged commands at their times. At `end_ms` it checks the fingerprint, and raises an Alert event if it differs, since the record then comes from another version. After that, the user can carry on live.
- **CLI.** `airport-sim play --seed S [--preset P] [--hours H] [--surprises L]` runs a session natively and prints a JSON summary: the end fingerprint, stats and frames at fixed sample times. `airport-sim play --record FILE` replays a record. `just play-seeds` sweeps seeds with the `paranoid` scans on, like `just seeds`.

**Tests.**
- The same seed and log give the same fingerprint and the same frames at fixed times, whether ticked in random slices from 1 ms to 250 ms or in one go.
- A record exported halfway and replayed reaches the same fingerprint.
- 48 hours of traffic on each preset: no rejected requests, and the queue doesn't grow without end on Normal.
- A command stamped at the same time as a scheduled item applies after it, in both a live run and its replay.

**Done when.** The tests pass and `just play-seeds` runs 1,000 seeds clean.

### P6. Seeded surprises
*Needs: P5 · Medium*

**Why.** The airport should be disrupted even when the user does nothing, and in a way that replays.

**Build.**
- At the start, and whenever the level changes, draw the time of the next surprise from the surprise stream: a uniform gap from the level's range. When it comes due, draw which surprise from the weights. Choose its target from the snapshot at that moment. That is deterministic, because the snapshot is.

| Level | Gap between surprises |
|---|---|
| Off | Never |
| Occasional | 60 to 120 min |
| Frequent | 15 to 45 min |

| Surprise | Commands | Lasts | Weight |
|---|---|---|---|
| Mayday | `DeclareEmergency(Mayday)` on a random arrival in the queue | — | 3 |
| Pan-pan | `DeclareEmergency(PanPan)` on a random flight in the queue | — | 3 |
| Runway incident | `CloseRunway(random open runway, Incident, now + 15 to 45 min)` | Ends itself | 2 |
| Thunderstorm | `GroundStop(Storm, All)`; wind turns 30 to 90° with gusts 15 kt above; surface wet | 10 to 30 min, then `LiftGroundStop(Storm)`; dry 30 to 60 min later | 1 |
| Fog | `SetConditions(Low, surface as now)` | 45 to 120 min | 1 |
| Wind shift | `SetWind` turned 60 to 180°, 5 to 25 kt | Stays | 2 |

  All numbers **Check.** If the target set is empty (no one in the queue, no open runway), skip that surprise and draw the next time as usual.
- **Ending a surprise** puts back only what it changed, and only if the value is still the one it set. If the user changed the wind during a storm, the storm's end leaves the user's wind alone.
- Surprises run through the same advance loop as traffic. Their commands are not logged, because the seed re-creates them.
- An Alert event for each, such as "Mayday: BA1234".

**Tests.** The same seed gives the same surprises at the same times, live and replayed. No surprise command is ever rejected. Over 1,000 days per level, the count is within 10% of what the gaps predict.

**Done when.** The tests pass and the P5 tests still pass with surprises on.

### P7. Event text, stats and history
*Needs: P5 · Small*

**Why.** The browser shows what happened and how the airport is recovering, and TS mustn't format or count anything.

**Build.**
- Move `describe` and `describe_ground` from `crates/cli/src/main.rs` into `play::describe`, and have the CLI use them. CLI output must not change.
- `EventLine` with a kind and severity for each output. Warning: go-arounds, diversions, closures, stops. Alert: emergencies, inspections, surprises.
- `Stats` as in section 4. "The last hour" is a rolling window over the session's own record of movements and delays.
- `History` every 5 sim minutes, keeping the last 24 hours. **Check.**

**Done when.** The CLI's existing tests (`crates/cli/tests/binary.rs` and those in `main.rs`) pass unchanged, and stats are checked against counts worked out by hand in a short scripted session.

### P8. `play-wasm`
*Needs: P5, P6, P7 · Medium*

**Why.** This is the browser's door into the session, and the place to get the typed API right.

**Build.**
- `crates/play-wasm`, package `airport-play-wasm`, `crate-type = ["cdylib", "rlib"]`, depending on `play` and `wasm-bindgen`. Only conversion and forwarding, as `crates/wasm` does today.
- The API of section 4. Mirror enums with `From` conversions. Struct-of-arrays frame columns, copied from `play`'s `FrameColumns`.
- **`justfile`.** `just wasm` builds both wasm packages into `web/src/wasm/`. `check` runs clippy on `airport-play-wasm` for `wasm32-unknown-unknown`. `check-no-mistakes` covers the new package.
- **Test.** A `web/src/play.test.ts` that, for four seeds including `18446744073709551615`, runs the same session in wasm and through `airport-sim play` natively, and requires the same fingerprint and the same frames at the sample times. Do the same for a record.
- Update `AGENTS.md`: the two crates, the new `just` commands, and the rule that TS does no calculation.

**Done when.** `just ci` passes with the new test, and the wasm and native frames agree.

### P9. Debug map
*Needs: P8 · Small*

**Why.** To watch motion, try every command, and prove the API before spending effort on the isometric scene.

**Build.** A third page in `web/`, "Live (debug)":
- A 2D canvas, top-down. It draws the runways, taxi lines and stands from `Layout`, and each aircraft as a dot with a heading tick, coloured by phase, with its flight name from the roster.
- Controls for speed, pause, every command and the surprise level, plus record export and import.
- A scrolling event log, a stats panel and a small history chart.
- TS only draws, calls methods and stores what they return. Any function that works something out goes back into Rust.

**Done when.** On each preset at 20×, a closure with a plane on final shows a go-around, a later landing and a late onward departure. A storm surprise visibly stops and restarts traffic. The page runs at 60 fps on a laptop with 100 aircraft live.

## 8. Tests, checks and knock-on effects

### Tests for the whole plan
- **Run-it-twice across builds** (P8): wasm and native agree on fingerprints and frames.
- **Slicing** (P5): how ticks are sliced never changes anything.
- **Replay** (P5, P6): a record reproduces its run exactly, surprises included.
- **Motion properties** (P4): M1 to M6 over thousands of seeds.
- **Seed sweeps:** `just play-seeds` in `just ci` and in CI's Seeds job, with a smaller count than overnight runs.

### Outside `play`
- **`airport`:** only P2's `first_number`. If anything else seems needed, stop and ask.
- **`det`:** gains `mix` (P1).
- **`host`:** uses `det::mix`. No behaviour change.
- **`cli`:** depends on `play` for `describe` and the `play` subcommand.
- **`crates/wasm` and the existing pages:** unchanged.
- **CI:** `.github/workflows/ci.yml` runs its own steps rather than `just ci`. Add clippy on `airport-play-wasm` for wasm32 to the Web job (`just wasm` and `bun test` there already pick up P8's build and test), and `just play-seeds 300` to the Seeds job. Bumping wasm-bindgen still means all three places.

## 9. Left out on purpose

- The isometric Three.js scene, models and art. That is phase 3-3, built on this API.
- The runway editor and real airports from OurAirports. They come after 3-3, through `Session` taking a custom config.
- Sound, mobile layouts and sharing records by URL.
- Removing the Raft page or crates.
- Taxiway conflicts, crossing active runways and pushback limits. These are still left out of the airport, as in 3-1.

## 10. Finished when

- P0 to P9 are done and `just ci` passes.
- A session at any speed, ticked any way, gives the same outcome as its record replayed natively.
- The debug map shows each preset recovering from a closure, a storm and a mayday, with the history chart showing delay rise and fall.
- TS has no geometry, timing or rules in it.

Next comes phase 3-3: the isometric scene, replacing the debug map's canvas with a Three.js orthographic camera on the same API.

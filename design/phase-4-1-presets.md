# Phase 4-1: airport presets

> [!summary] In short
> The page opens on a grid of ten real airports, each with a small picture, its name and its daily flights. Pick one and the demo starts there. The runways are exact. The terminals are in the right places, with fewer gates than in life. Each airport has its own runway plans, wind, traffic, aircraft and surroundings, all written as data in the appendices. The simulation side has been prototyped at all ten.

**Status: ready to build, after [[phase 3-4 tidy up]].** Written against commit `0274975` on the `phase-3` branch, before 3-4 was built.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page. `crates/airport` is a pure state machine for one airport. `crates/play` wraps it in a live session with endless traffic, seeded surprises, a clock and aircraft motion. `crates/play-wasm` exposes that session to the browser. The page is `#airport`, in `web/src/airport/`; `#live` is a flat debug map of the same session. People disrupt the airport on purpose, to watch it recover. It is not a game.

**Before you start.**
1. Check that phase 3-4 is built. This plan uses its holding ring (T4), far runway exits (T5), mayday stops (T6) and `demand.rs` (T7). If it isn't, stop and say so.
2. Read `AGENTS.md`, then `design/phase-3-3-isometric-front-end.md`, sections 2 to 6, and `design/phase-3-4-tidy-up.md`.
3. Read sections 1 to 6 of this plan. Don't read the appendices line by line: they are files to extract.
4. Make a branch called `phase-4-1` from the branch 3-4 was built on. Save this note there as `design/phase-4-1-airport-presets.md`, without its frontmatter.
5. Run `just ci` and check it passes.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing. Commit after each, or more often. Don't push, merge or open a pull request.
- When something is unclear, take the simplest choice that fits section 1. Write it down in `design/phase-4-1-notes.md`, with what you chose and why.
- **Rust does every calculation, and writes every word about what is happening.** TS only draws.
- **Keep the simulation crates deterministic:** no floats, clocks, hash maps or threads. Never silence the lints.
- **The Raft version must behave as it does now.** T3 changes the `airport` crate, which it shares. Every new setting there has a `serde` default that keeps today's behaviour. New state must derive `Hash`, so fingerprints may change; decisions and timings must not.
- Enums used by the browser only grow at the end.
- Write self-documenting code. Doc comments on public items; no inline comments that explain or warn.
- Conventional Commits, such as `feat(play):`, `feat(airport):` and `feat(web):`.

Anything marked **Check** is an estimate or a first guess. Tune it if it looks wrong, and say so in the notes.

**What has been tested.** A rough Rust prototype of T1 to T6 ran on a scratch copy of `0274975`; section 6 has its results. It didn't include anything from phase 3-4, displaced thresholds or the wind regimes. Nothing in TypeScript has been built. The code in the appendices passes the project's own `clippy` rules with warnings denied.

## 1. Decisions

| Topic | Decision |
|---|---|
| **Which airports** | Heathrow, Gatwick, London City, Charles de Gaulle, Dubai, Hong Kong, JFK, O'Hare, Atlanta and San Francisco. Each behaves differently from the others. |
| **How real** | Runways are exact: position, heading, length and displaced thresholds. Terminals and piers are in the right place and point the right way, with fewer gates than in life. Taxiways are simplified to straight lines. |
| **Airports are data** | An airport is one entry in a table, not code. A later editor or generator can produce the same data. |
| **Custom airports** | Not in this phase. Nobody can edit runways, gates or terminals. |
| **Old presets** | They stay for the tests and the debug page. The airport page no longer offers the invented midfield airport. |
| **North** | Everything is in true compass directions, so wind and headings are real. The camera has a fixed angle for each airport, so its main runways always lie across the screen as they do today. |
| **Runway use** | Each airport has a short ranked list of real runway plans. The wind and closures choose between them. |
| **Wind** | Starts at the airport's usual wind. A wind shift moves to another of its usual winds, not to a random one. |
| **Traffic** | A normal day is the airport's real 2025 daily average, with its own mix of aircraft and airlines. |
| **Surroundings** | Water, towns, woods, motorways and railways where they really are, drawn flat and quiet, with a few place names. |
| **Choosing** | A page of cards before the demo. Each airport has its own address, such as `#airport/lhr`. |

## 2. The ten airports

| Code | Runways | In use at once | Real flights a day, 2025 | Arrivals a day, Normal | Gates here | What it shows |
|---|---|---|---|---|---|---|
| LHR | 2 | 1 lands, 1 takes off | 1,315 | 657 | 81 | An airport with no slack. Any closure hurts for hours. |
| LGW | 2, too close to use together | 1 for both | 711 | 355 | 59 | Close the only runway and the standby one takes over. |
| LCY | 1, only 1,508 m | 1 for both | about 170 on a weekday | 85 | 18 | One short runway and nowhere else to go. |
| CDG | 4, in two pairs | 2 land, 2 take off | 1,314 | 657 | 90 | Room to spare. It shrugs off most things. |
| DXB | 2 | 1 lands, 1 takes off | 1,246 | 623 | 71 | Heavy aircraft, so big wake gaps. |
| HKG | 3 | 1 lands, 1 takes off, 1 does both | 1,081 | 541 | 97 | Three independent runways on an island. |
| JFK | 4, in two crossing pairs | 2 or 3 | 1,272 | 636 | 70 | Every wind shift changes the whole pattern. |
| ORD | 8 | 3 land, 3 take off | 2,349 | 1,174 | 89 | The most flights of any airport in 2025. |
| ATL | 5, all parallel | 2 land, 2 take off, 1 does both | 2,213 | 1,106 | 104 | Huge, simple and steady. |
| SFO | 4, in two crossing pairs | 2 land, 2 take off | 1,140 | 570 | 62 | Fog halves it. |

The order here is London first, then east, then the United States by traffic. Use it everywhere: in the `Preset` enum, the data and the picker.

Good candidates for later: Tokyo Haneda, Singapore Changi, Los Angeles, Frankfurt, Sydney and Schiphol. Schiphol is 8 km tall, so its planes would be tiny.

## 3. Build order

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 | T1 | The ten airports as data, with tests that hold them to the facts. |
| 2 | T2 | Taxiways in any direction, and stands, queues and parking worked out from the data. |
| 3 | T3 | An engine that knows landing lengths, real taxi distances and planned runway use. |
| 4 | T4 | All ten running in the debug page, each using its runways as in life. |
| 5 | T5 | Winds and surprises that suit each airport. |
| 6 | T6 | Real daily traffic, aircraft and airlines. |
| 7 | T7 | All ten in the 3D scene. |
| 8 | T8 | Their surroundings. |
| 9 | T9 | The picker. |
| 10 | T10 | Changing airport, addresses, north and the small wording changes. |
| 11 | T11 | Each airport looked at and tuned by eye. |
| 12 | T12 | Optional: planes stop before crossing a runway. |

## 4. Tickets

Names in code are suggestions.

### T1. Airports as data
*Needs: phase 3-4 · Medium*

**Build, in `crates/play/src/airports/`.** Extract the four files from the appendices. Don't retype them:

```sh
for f in mod layouts operations surroundings; do
  awk -v s="\`\`\`rust file=$f.rs" '$0==s{on=1;next} /^```$/{on=0} on' \
    design/phase-4-1-airport-presets.md > crates/play/src/airports/$f.rs
done
wc -l crates/play/src/airports/*.rs   # mod 269, layouts 477, operations 228, surroundings 411
```

- `mod.rs` marks the data files `#[rustfmt::skip]`. Without it, `rustfmt` puts every coordinate on its own line.
- **Coordinates.** A position is `(u, v)` in whole metres: `u` along `grid_deg`, `v` to the left of it. With g = `grid_deg`, east is `u·sin g − v·cos g` and north is `u·cos g + v·sin g`. Use the integer sines in `geom.rs`. Headings in the data are already true headings, not grid ones.
- `Preset` grows ten variants at its end, in the order of section 2: `Heathrow`, `Gatwick`, `LondonCity`, `CharlesDeGaulle`, `Dubai`, `HongKong`, `Kennedy`, `OHare`, `Atlanta`, `SanFrancisco`. Mirror them in `play-wasm` and in the CLI's names. Add `Preset::REAL`, and a way to get a preset's layout, operations and surroundings.

**Tests.** These protect the data from later edits.
- The three tables list the same codes in the same order.
- Every end named in a plan exists, no plan uses both ends of one runway, and every aircraft type is in `AIRCRAFT_TYPES`.
- How the runways relate to each other, from `layout::relations`:

| Airport | Crossing | Close | Medium |
|---|---|---|---|
| LHR, HKG | none | none | none |
| LGW | none | the pair | none |
| CDG | none | each pair | none |
| DXB | none | the pair | none |
| JFK | 04L/22R with 13L/31R and with 13R/31L | none | 04L/22R with 04R/22L |
| ORD | 04L/22R with 09C/27C and with 09R/27L | 09C/27C with 09R/27L, 10L/28R with 10C/28C | 10C/28C with 10R/28L |
| ATL | none | 08L/26R with 08R/26L, 09L/27R with 09R/27L | none |
| SFO | each 10/28 with each 01/19 | both pairs | none |

  Every other pair is independent.
- Every runway, stand, building and taxiway lies inside its `fence`.

**Done when.** The tests pass and `just check` is clean.

### T2. Airfields from data
*Needs: T1 · Large*

**Why.** `TaxiGraph` only knows east-west and north-south lanes, and the midfield airport is written by hand in `midfield.rs`.

**Build, in a new `crates/play/src/field.rs`.** `Scene` gets a third kind of ground, beside `Direct` and `Midfield`, which every real airport uses.

*The graph.*
- Turn every taxiway into line segments in decimetres. Move an end that lies within 6 m of a runway's end, quarter or centre point exactly onto it.
- Lines join wherever they cross, touch, or one ends within 6 m of another. Use integer arithmetic in `i128` for the crossings, rounding to the nearest decimetre.
- The shortest route is Dijkstra over a `BTreeSet`. An edge that touches or crosses a runway costs 700 m extra, so planes go round the end of a runway when that isn't much further.
- A route may start or end anywhere: it goes straight to the nearest point on any line, along the lines, then straight off again. Drop points that lie on a straight line between their neighbours.
- Panic at start-up if any part of the graph is cut off, or if any runway's ends, quarters or centre are off it. A test builds every airport.

*Stands.*
- On a pier, stand `k` is `first + k × gap` along it, on its left, its right or both. The plane's middle is 45 m out from the wall, nose in. A pier of height 0 has no building, and its stands are 45 m from its line.
- On the ring, stands are spread evenly by bearing from `first_deg` to `last_deg`, anticlockwise.
- A plane pushes straight back to the first taxi line behind it that is at least 60 m away. Every stand in the data has one.
- Number a terminal's gates round its piers in turn: the first stand of each pier, then the second of each. A half-empty terminal then looks evenly used.

*Queues for take-off.* Place 0 is the runway's end. The rest follow the shortest way back from there to the nearest gates, one every 80 m, starting at the first point 75 m or more from every runway. Skip any point nearer than that to a runway.

*Waiting for a gate.* One pool of parking spots for the whole airport, from `parking`. If they run out, carry on in the same line.

*Taxi distances.* `Field::table()` gives mean route lengths for T3: from where a jet leaves each runway end to each terminal, from each terminal to each end, and from each end to each other end.

*Other changes the prototype needed.*
- `end_geom` asserts that the approach fix is within 2 dm of its distance from the runway. Allow 12, because headings that aren't cardinal round a little.
- M5 must let a taxiing plane, and one moving up its queue, cross another runway. It must also let a forced take-off run pass over a runway that crosses its own.
- Build the `Field` once for each session and share it. O'Hare's takes 54 ms to build and another 123 ms for its taxi distances, natively, and the prototype built it twice.

**Tests.** Hand-worked: two lines crossing at an angle, a route round a runway's end, and a stand on a slanted pier. For every airport: every stand reaches every runway end and back, stands are at least 73 m apart, and taxi lines pass at least 40 m from buildings and 62 m from stands. M1 to M6 hold.

**Done when.** All ten airports build with their tests passing, and the old presets still pass `just play-motion 0..5`. The real ones can't run whole days until T3.

### T3. What the engine needs to know
*Needs: T2 · Large*

**Build, in `crates/airport`.** Each of these is off by default, and the real airports switch them on.

| Setting | What it does | Why |
|---|---|---|
| `AircraftType::landing_m`, used when `AirportConfig::separate_landing_lengths` is true | A landing needs this much runway instead of `runway_m`. The wet addition applies to it in the same way. | Today a 777 can't land on Paris's 2,700 m landing runways. That alone caused over 100 diversions a day. |
| `GroundConfig::taxi: Option<TaxiTable>` | The three tables from T2 replace the straight measure for every taxi. The plane goes to the terminal with the smallest share of its open gates in use, not to the nearest. Between terminals with the same share, take the shorter taxi. | Nearest-first fills one terminal and leaves another empty. |
| `AirportConfig::wake: WakeScheme` | `Doc4444` is today's table. `Recat` is the one below. | Most big airports use the newer, closer gaps. Heathrow can't carry its real traffic without them. |
| `AirportConfig::staggered_approaches: bool` | When pilots can see far, planes landing on two close or medium parallels need half the usual gap between them. In low visibility the pair counts as one runway, as now. | San Francisco and JFK. |
| `AirportConfig::short_field: Vec<String>` | These types may use any runway here. | The Embraer 190 at London City needs special approval, and the table's usual length would bar it. |
| `RunwayMode::Standby` | Nothing uses the runway, not even an emergency. | Gatwick's second runway, and the ones a plan leaves out. |
| `Command::UseRunways { plan }` | Uses these ends for these jobs, and puts every other runway on standby. An empty plan puts everything back to `Mixed` and lets the airport choose, as today. | T4 needs it. |
| `RunwayConfig::displaced_m: (u32, u32)` | How far in from each end planes touch down. Landings have that much less runway, and 3-4's landing roll starts there. Take-offs still use the full length. | Real at eight of the ten. **Not prototyped.** |

- **Landing lengths**, in metres. These are round figures for a normal landing weight with a safety margin. **Check.**

| C172 | PC12 | AT76 | DH8D | E190 | A320 | A321 | B738 | B763 | B788 | A333 | B77W | A359 | A388 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 400 | 700 | 1,050 | 1,290 | 1,290 | 1,500 | 1,600 | 1,650 | 1,650 | 1,600 | 1,750 | 1,850 | 1,950 | 2,100 |

- **`Recat` gaps** on approach, in nautical miles. 0 means the ordinary minimum. This squeezes the six real categories into the engine's four.

| Behind | Light | Medium | Heavy | Super |
|---|---|---|---|---|
| Medium | 5 | 0 | 0 | 0 |
| Heavy | 7 | 4 | 3 | 0 |
| Super | 8 | 5 | 4 | 0 |

- **`UseRunways` keeps the ends it was given** until one has more than the usual 5 kt tailwind. Then that runway turns round as it does today. A runway end that doesn't exist is refused, and so is a plan with both ends of one runway.
- In `traffic.rs`, `TrafficParams` gains the least time before the onward flight, and an optional weighted list of airlines. Without them the same seed gives exactly today's flights.
- Add the new command and settings to the random commands and airports in `tests/invariants.rs`.

**Tests.** One worked by hand for each row of the first table. With every setting at its default, the airport gives exactly the outputs it does today. A gate is refused only when every terminal is full.

**Done when.** `just ci`, `just seeds 300` and the airport's random invariant tests pass, and `just play-motion 0..5` passes on every preset. Section 6 says how to keep that affordable, and what to expect from forced moves.

### T4. Runway plans
*Needs: T2, T3 · Medium*

**Why.** Today every runway does everything, and calm air always means the low-numbered ends. Real airports use a few set patterns.

**Build, in `crates/play`.** The session chooses a plan from `Operations::plans`:
1. A plan is possible if none of its runways is closed or being inspected, and every end in it has at most 5 kt of tailwind and is within its crosswind limit. Count gusts.
2. Score each possible plan by the smallest headwind on any of its landing ends.
3. Take the first plan in the list whose score is within 5 kt of the best. That keeps the airport on its preferred plan unless another is clearly better.
4. If none is possible, send an empty plan, and the airport does the best it can.

- Choose again after the wind changes, a runway closes or opens, or the airport turns its runways round. Send `UseRunways` only when the answer changes.
- If a user changes a runway's mode by hand, on the debug page, stop choosing plans until the next session.
- The airport page already says which runways land and take off. Runways on standby aren't mentioned there. Their label in the runway picker says "on standby".

**What each wind should give.** The prototype gave all of these, so use them as tests:

| Airport | Wind | Lands | Takes off |
|---|---|---|---|
| LHR | 240/9, or calm | 27R | 27L |
| LHR | 070/8 | 09L | 09R |
| LGW | 240/8 | 26L | 26L |
| LGW | 070/8 | 08R | 08R |
| LCY | 240/9 | 27 | 27 |
| CDG | 240/9 | 26L, 27R | 26R, 27L |
| CDG | 050/8 | 08R, 09L | 08L, 09R |
| DXB | 310/9 | 30L | 30R |
| DXB | 120/7 | 12L | 12R |
| HKG | 080/10 | 07L, 07R | 07C, 07R |
| HKG | 250/8 | 25R, 25L | 25C, 25L |
| JFK | 310/12 | 31R, 31L | 31L |
| JFK | 200/11 | 22L, 22R | 22R, 31L |
| JFK | 040/11 | 04R, 04L | 04L, 31L |
| JFK | 140/9 | 13L, 13R | 13R |
| ORD | 260/10 | 27R, 27C, 28C | 27L, 28R, 22L |
| ORD | 080/10 | 09L, 09C, 10C | 09R, 10L, 04R |
| ATL | 290/8 | 26R, 27L, 28 | 26L, 27R, 28 |
| ATL | 090/8 | 08L, 09R, 10 | 08R, 09L, 10 |
| SFO | 280/14 | 28R, 28L | 01L, 01R |
| SFO | 160/14 | 19R, 19L | 10L, 10R |

**Tests.** The table. Also: closing 26L/08R at Gatwick brings the other runway into use and reopening it switches back; closing one runway at Heathrow puts both jobs on the other; closing 13R/31L at JFK moves it to the 22s.

**Done when.** The tests pass, and the debug page shows each airport running on its first plan.

### T5. Wind and surprises that suit the place
*Needs: T4 · Small*

**Build, in `crates/play`.**
- A real airport starts with the first of its `winds`, through `SetWind`, before any traffic.
- **A wind shift** picks one of the airport's other `winds` by weight, leaving out any within 60° of the wind now. It varies the direction by up to 20° either way and the speed by up to 4 kt, never below 3 kt. The Wind shift button does the same.
- **The usual wind comes back.** One to three hours after a shift, the wind returns to the first of its `winds`, unless someone has changed it since. A storm already ends that way. The airport then drifts back to its preferred plan, as in life.
- `Operations::surprises` replaces `WEIGHTS` at a real airport. San Francisco gets fog; Chicago, Atlanta and Hong Kong get thunderstorms.
- A runway incident only picks a runway that isn't on standby. Otherwise it could close a runway nobody was using.
- The number of random draws for a surprise mustn't depend on which preset it is for. Keep the existing separate streams.

**Tests.** Over a thousand wind shifts, JFK sees all four of its winds, and each one ends. A wind the user sets afterwards is left alone. The old presets give exactly the surprises they do today.

**Done when.** The tests pass and `just play-seeds 50` passes.

### T6. Real traffic
*Needs: T3, T4 · Medium*

**Build, in `crates/play`.**
- At a real airport, `Feed` takes its arrivals from `arrivals_a_day` and `profile`: hour `h` gets `arrivals_a_day × profile[h] ÷ sum`, rounded to the nearest whole flight. `demand.rs` from 3-4 still serves the old presets.
- Quiet is 50% of that and Busy is 120%. Heathrow and San Francisco can't cope with Busy, even on a calm day. That is true to life, so leave it.
- Types and airlines come from `types` and `airlines`. The tail colours stay invented, as now.
- `turnaround_ms` and the least time to the onward flight are both `turnaround_min`.
- Don't create departures without an arrival in the first hour. The planes that landed supply them.
- Start real airports with a skip of 150 minutes instead of 75. The page then opens at 08:30 with planes at the gates.
- The Options popover gives each level in words from Rust, such as "Normal, 657 arrivals a day".

**Tests.** Each airport's Normal day files within 2% of `arrivals_a_day`. On Normal with no surprises, no airport diverts anyone in a day and the average delay never passes 15 minutes, for three seeds. The old presets give exactly the traffic they do today.

**Done when.** The tests pass and `just play-seeds 50` passes.

### T7. The scene from data
*Needs: T2 · Large*

**Build, in `crates/play`: `Layout` grows.**
- `buildings` give their corners, not a box, because real ones stand at an angle. A round terminal is a polygon with 24 corners. Do the same for `aprons`: one for each pier, reaching to the taxi lines its stands push back to.
- `runways` gain the displaced threshold at each end.
- `view_deg`: the bearing the picture is turned to. It is `grid_deg` at a real airport and 90 at the old presets.
- `plane_percent`: 75 at a real airport and 100 at the old presets. At 75%, the big jets are about life size.

**Build, in `web/src/airport/`.**
- **Camera.** `SceneCamera` turns its fixed offset about the vertical axis by `view_deg − 90`, once. It still never turns while in use. `fit` and `across` must use the turned offset. Fit the views to lists of points instead of boxes, because a box in compass directions is a loose fit round a slanted field.
- **Light.** Turn the sun and `SHADOW_FALL` by the same angle, so that shading looks the same at every airport.
- **Runways.** Arrows and a bar at a displaced threshold, with the name and the threshold bars beyond it. Crosses and colours work as now.
- **Taxiways** are 30 m wide at a real airport.
- **Planes** are drawn at `plane_percent`. When the view is far out, draw them larger, so that no wingspan is under 14 pixels, but never more than 1.6 times. **Check** that they don't overlap at the gates. Rings and labels follow the drawn size.
- **The "Gates" view** goes to the terminal with the most gates in use. Showing every terminal at once is no closer than the airport view.

**Watch out.** The limits are 40 draw calls and 100,000 triangles. Today each runway is a mesh of its own, so O'Hare needs six more draw calls than the midfield airport. By my count that comes to about 35, with T8's surroundings included. Don't also give each building one.

**Tests.** `web/src/play.test.ts` compares one real airport's layout between wasm and native. A native test checks that each building's corners go round the same way.

**Done when.** All ten airports draw at 60 frames a second with `/?debug` showing them inside the limits, and planes park neatly at angled piers.

### T8. Surroundings
*Needs: T7 · Medium*

**Why.** Every airport sits on the same green sheet. The land round them is what makes each one recognisable.

**Build, in `crates/play`.** `Layout` gives `Surroundings` in decimetres east and north: the ground, the fence, patches, lines, names and far places. For a far place, Rust gives a point on the ground 800 m outside the field along its bearing, and its words, such as "Central London, 23 km".

**Build, in `web/src/airport/surroundings.ts`.**
- **Ground.** One flat rectangle, lit like the rest, big enough to fill the furthest view. It replaces the background colour, so storms dim it evenly.
- **Patches, lines and the fence** become one mesh with colours in its vertices: patches in the order of the `Area` enum, then lines in the order of `Line`, then the fence. Each layer lies 0.01 units above the last, all below the tarmac. The patches aren't convex, so use three's `ShapeUtils.triangulateShape`. Roads and railways vanish under the fence, which is right: at Paris and Atlanta they really do pass under the airfield.
- **Houses and trees.** Two instanced meshes, scattered by a seeded generator as the rain is, within 1.5 km of the fence. Suburban houses are 14 × 10 m and 7 m tall. City blocks are 35 × 25 m and 12 to 35 m tall. Trees are small cones. At most 1,200 of each, and about 25,000 triangles in all. None on a road, in water or inside the fence.
- **Colours**, in `colours.ts`. They are paler than the airfield, so the airport stays the subject. **Check** them in a storm.

| Thing | Colour | Thing | Colour |
|---|---|---|---|
| Fields | `#c9d2a4` | Water and sea | `#a9c9d6` |
| City | `#d9d5ca` | Works | `#cfcbc4` |
| Houses | `#dcd8cd` | Woods | `#9db884` |
| Sand | `#e3d6b8` | Marsh | `#b9c4a0` |
| Trees (ground) | `#a9bd8d` | Hills | `#a3b98a` |
| Land | `#cbd1ae` | Fence | `GRASS`, or `#d9cfae` where the ground is sand |

| Line | Colour | Width |
|---|---|---|
| Motorway | `#8f9aa3` | 60 m |
| Road | `#b9b6ae` | 28 m |
| Railway | `#6f6a66` | 14 m |
| River | as water | 40 m |

- **Place names.** Small quiet text, 11 px in `#5a5a52`, without a card behind it. Far places get an arrow pointing their way. Names pass clicks through, are hidden from screen readers, and give way to runway and plane labels.
- Nothing moves: no cars, trains or boats.

**Done when.** With every label off, someone who knows London can tell Heathrow, Gatwick and London City apart. The scene still fits its limits.

### T9. Choosing an airport
*Needs: T7, T8 · Large*

**Build, in `crates/play` and `play-wasm`.**
- `catalogue()` returns a card for each real airport, all of it in words from Rust:

| Field | Example |
|---|---|
| `preset`, `code` | `Heathrow`, `LHR` |
| `name`, `place` | "Heathrow", "London, United Kingdom" |
| `flights` | "About 1,300 flights a day": twice the arrivals, rounded to the nearest 50, or to the nearest 10 under 200 |
| `share_percent` | Its flights as a share of the busiest airport's, for a bar |
| `runways` | "2 runways" |
| `note` | "Two runways, always full: one lands, the other takes off" |

- `layoutOf(preset)` returns a `Layout` without starting a session. It doesn't need the taxi tables, which take most of the time.

**Build, in `web/src/airport/AirportPicker.tsx`.** It shows in place of the scene until an airport is chosen.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ [≡]  Choose an airport                                                   │
│      Real runways, usual winds and a normal day's traffic.               │
│                                                                          │
│ ┌────────────┐ ┌────────────┐ ┌────────────┐ ┌────────────┐ ┌──────────┐ │
│ │            │ │            │ │            │ │            │ │          │ │
│ │  preview   │ │            │ │            │ │            │ │          │ │
│ │            │ │            │ │            │ │            │ │          │ │
│ ├────────────┤ ├────────────┤ ├────────────┤ ├────────────┤ ├──────────┤ │
│ │Heathrow LHR│ │Gatwick  LGW│ │London…  LCY│ │Charles… CDG│ │Dubai… DXB│ │
│ │London, UK… │ │            │ │            │ │            │ │          │ │
│ │1,300 a day │ │            │ │            │ │            │ │          │ │
│ │▬▬▬▬▬▬──────│ │            │ │            │ │            │ │          │ │
│ │Two runways…│ │            │ │            │ │            │ │          │ │
│ └────────────┘ └────────────┘ └────────────┘ └────────────┘ └──────────┘ │
│   … the other five …                                                     │
│ Airport data from OurAirports. Map data © OpenStreetMap contributors.    │
└──────────────────────────────────────────────────────────────────────────┘
```

*How it looks.* It uses what the page already has, and adds no new colours, fonts or shadows.
- The page is `--surface-0`. The grid is at most 1,360 px wide, with 16 px gaps and columns of at least 240 px, so ten airports make two rows of five on a laptop and one column on a phone. It scrolls when it has to.
- Each airport is a `.card`. The preview fills the top at 8:5, with the card's own rounded corners. Below, with 12 px of padding: the name in bold and the code on the right in `--text-muted`; the place in `.sub`; the flights and runways on one line; a bar 4 px tall in `--series-1` on `--grid`; then the note in `--text-secondary`.
- On hover, and on focus, the card gets a 1 px `--series-1` outline and its shadow deepens a little. Nothing grows or slides.
- The menu button is the same one the top strip has, so the other pages stay in reach.

*How it works.*
- Each card is one link to `#airport/lhr` and so on. It then works with the keyboard, can be opened in a new tab, and Back returns here. The cards are a list, and a card's name for a screen reader is its text, without the preview.
- **Previews are the real scene.** Draw each airport with `AirportScene`, with no planes, in the "airport" view, then copy the picture to the card's own small canvas. Use one renderer for all ten and draw one airport in each animation frame, because browsers limit how many WebGL contexts a page may have. Let `AirportScene` take a renderer instead of always making one. Fade each picture in over a plain `GRASS` rectangle, or show it at once if the user prefers less motion. Keep the pictures while the page is open.
- The previews always show daylight, in light and dark mode alike, as the scene does.
- Without WebGL, draw the runways and taxiways flat with `map.ts`.
- When a card is chosen, show "Opening Heathrow…" on it until the first frame. The prototype took up to 0.3 s natively for O'Hare to start and skip to 08:30. Expect more in the browser, so measure it.

**Tests.** The catalogue is the same from wasm and native. Every card's text fits two lines at 240 px. Reading an address such as `#airport/lhr`, `#airport/LHR`, `#airport/xyz` and `#airport`: the last two show the picker.

**Done when.** The picker looks at home beside the airport page in light and dark, at 360 px and 1,600 px wide, and an airport can be chosen with only the keyboard.

### T10. Moving between airports
*Needs: T9 · Small*

**Build.**
- `pageOf` accepts `#airport/<code>`. `AirportPage` takes the preset from the address. `useSession` starts nothing until there is one.
- The top strip shows the airport's name as a link back to the picker, after the menu button. The browser tab is titled "Heathrow, Airport Simulator".
- Going back to the picker pauses the session. Choosing the same airport carries on with it. Choosing another starts a new session with the same seed, speed, traffic and surprises.
- A small "N" arrow in the corner of the scene points north, because the scene is turned. The wind arrow in the top strip still has north at the top, and its tooltip already says so.
- Options shows one "Gates open" for each terminal. Name them: "Gates open, T5".
- The Runway popover lists only runways, as now, so O'Hare lists eight. Check that it fits.
- The page menu ends with the attribution line, because the airport page shows map data too.
- Update `README.md`, and the parts of `AGENTS.md` that describe `Scene` and the pages.

**Done when.** Back, Forward, reload and a pasted address all do what a person would expect.

### T11. Look at each airport
*Needs: T10 · Medium*

For each airport, in this order: LGW, LHR, LCY, DXB, ATL, SFO, HKG, CDG, JFK, ORD. That goes from simple to complicated.
1. Watch it for ten minutes at 10× on Normal, then press Close runway, Wind shift, Fog and Mayday in turn.
2. Compare it with its entry in section 5 and with openstreetmap.org.
3. Fix the data, not the code, if a building or taxiway is in the wrong place.
4. Commit it alone, and add a line to the notes about what you changed.

**Look for.** Planes overlapping at stands, taxi routes that double back, a queue lying across another taxiway, buildings over taxi lines, names over runways, and a view that starts badly framed.

### T12. Hold short before crossing (optional)
*Needs: T11 · Large*

**Why.** Planes cross runways in use without looking. At Paris, Atlanta, Hong Kong and San Francisco, planes that have just landed cross another busy runway all day.

**Build, in `crates/play` only.** The airport doesn't know that routes cross runways, and shouldn't. When a route crosses a runway in use, the planner stops the plane 90 m short of it if a landing or take-off on that runway is due within 40 s. It goes when the runway is clear. The plane must still reach its gate or its queue at the time the airport gave, so it moves faster afterwards, within the taxi limit. If it can't, it doesn't stop.

Leave this out if forced moves go above the limit in section 6. Nothing else depends on it.

## 5. Airport by airport

Facts first, then what this version simplifies. Lengths are the full tarmac. "In from" is how far down the runway landings may start. Coordinates of the airports are latitude, longitude and height above sea level.

### LHR, London Heathrow
EGLL · 51.4707, −0.4599 · 25 m · grid 90°

| Runway | Length | Landings start |
|---|---|---|
| 09L/27R, north | 3,901 m | 307 m in from 09L |
| 09R/27L, south | 3,658 m | 309 m in from 09R |

- **Runway use.** The runways are 1,415 m apart, so they work independently. One lands and the other takes off. In westerlies the two swap jobs at 15:00 so that neighbours get a rest; this version doesn't swap. In easterlies it lands on 09L and takes off from 09R, a habit left from an old promise to the people of Cranford, who live beyond its far end.
- **Wind.** Westerly about 70% of the time, 63% in 2025. Heathrow prefers westerlies even with a light tailwind.
- **Traffic.** Capped at 480,000 flights a year, and 480,005 were counted in 2025. The limits for summer 2026 allow 38 to 46 arrivals and 27 to 46 departures an hour. Few flights between 23:30 and 06:00.
- **Terminals.** T5 at the west end with two satellites, T3 and T2 in the middle, T4 alone south of the southern runway. Planes for T4 cross that runway.
- **Surroundings.** The M25 down the west side, the M4 and its spur to the north, hotels along Bath Road, two big reservoirs to the south-west, villages on every side.
- **Simplified.** 81 gates, where the real airport has 179 stands. No cargo area.
- **Watch for.** Close either runway for 30 minutes. Delays should last for hours.

### LGW, London Gatwick
EGKK · 51.1487, −0.1857 · 62 m · grid 78°

| Runway | Length | Landings start |
|---|---|---|
| 08R/26L, main | 3,317 m | 393 m in from 08R, 427 m from 26L |
| 08L/26R, standby | 2,561 m | 321 m in from 08L, 416 m from 26R |

- **Runway use.** The two are 198 m apart, too close to use together. The northern one is really a taxiway that can serve as a runway when the main one is shut.
- **Wind.** Westerly 70 to 75% of the time.
- **Traffic.** Up to 55 flights an hour from one runway, and 259,382 in 2025.
- **Terminals.** North and South, both at the north-east corner. Pier 6 stands alone among the taxiways.
- **Surroundings.** Fields and small woods, Horley to the north-east, Crawley to the south, the M23 to the east, and the London to Brighton railway beside the South Terminal.
- **Simplified.** In life, planes taxi along the whole standby runway. Here they only cross it.
- **Watch for.** Close the main runway. The other should take over at once.

### LCY, London City
EGLC · 51.5053, 0.0553 · 6 m · grid 93°

| Runway | Length | Landings start |
|---|---|---|
| 09/27 | 1,508 m, 30 m wide | at the ends |

- **Runway use.** One runway for everything. Approaches are 5.5° in life, nearly twice as steep as usual. Here they are ordinary.
- **Wind.** As Heathrow's.
- **Traffic.** Just over 51,000 flights in 2025. Closed at night and from Saturday lunchtime to Sunday lunchtime, so a weekday has about 170. Up to 45 an hour are allowed. Two sharp commuter peaks.
- **Aircraft.** Nearly all Embraer 190s.
- **Surroundings.** The runway stands between the Royal Albert Dock and the King George V Dock, with the Thames to the south and the Royal Victoria Dock to the west.
- **Simplified.** One row of stands along the south side.
- **Watch for.** With one runway, every closure stops the airport.

### CDG, Paris Charles de Gaulle
LFPG · 49.0090, 2.5541 · 119 m · grid 85°

| Runway | Length | Landings start |
|---|---|---|
| 09L/27R, north outer | 2,700 m | at the ends |
| 09R/27L, north inner | 4,200 m | 600 m in from 27L |
| 08L/26R, south inner | 4,215 m | 600 m in from 26R |
| 08R/26L, south outer | 2,700 m | at the ends |

- **Runway use.** Two pairs about 3 km apart, each pair about 385 m wide. The short outer runways land and the long inner ones take off. Landing planes then cross the take-off runway: about 250,000 crossings a year.
- **Wind.** West-facing about 60% of the time, east-facing 40%.
- **Traffic.** 479,575 flights in 2025. Up to about 115 an hour.
- **Terminals.** T1 is a round building near the north runways. T2 is a chain of halls near the south ones, with three satellites to the east.
- **Surroundings.** Open farmland. The A1 motorway passes under the northern runways, and the high-speed railway runs under the middle of the airport. Roissy village to the west.
- **Simplified.** T2G and T3 have no gates. The FedEx hub isn't there, though its flights are.
- **Watch for.** Long taxis, from about 2 km to 8 km.

### DXB, Dubai International
OMDB · 25.2498, 55.3710 · 19 m · grid 121°

| Runway | Length | Landings start |
|---|---|---|
| 12L/30R, north | 4,351 m | 450 m in from 12L, 300 m from 30R |
| 12R/30L, south | 4,447 m | 715 m in from 12R, 132 m from 30L |

- **Runway use.** 396 m apart, so they depend on each other. In north-westerlies it lands on 30L and takes off from 30R. In south-easterlies it lands on 12L.
- **Wind.** North-westerly sea breeze by day, and a light south-easterly from the land at night and in the early morning. **Check** the 65:35 split; I found the pattern but no figure.
- **Traffic.** About 454,800 flights in 2025, and it runs all night. Its limits allow 57 to 66 an hour.
- **Terminals.** A long line of concourses south of the runways. D belongs to T1; A, B and C to T3. T2 is small and sits on the north side.
- **Surroundings.** The city on every side, on sand. The airport road and the metro along the south, Dubai Creek to the south-west.
- **Simplified.** 71 gates. Its fleet mix is an estimate.
- **Watch for.** The largest wake gaps of the ten, because of the A380s and 777s.

### HKG, Hong Kong International
VHHH · 22.3118, 113.9149 · 9 m · grid 71°

| Runway | Length | Landings start |
|---|---|---|
| 07L/25R, north | 3,800 m | at the ends |
| 07C/25C, centre | 3,800 m | 172 m in from 07C, 177 m from 25C |
| 07R/25L, south | 3,800 m | 160 m in from 07R |

- **Runway use.** Since 28 November 2024: the north runway lands, the centre one takes off, and the south one does both. All three are far enough apart to work alone.
- **Wind.** Mostly easterly. **Check** the 70:30 split; I found no figure.
- **Traffic.** 394,730 flights in 2025. Its three runways can take up to 102 an hour. More cargo flights than most, and many widebodies.
- **Terminals.** T1 is a long spine that splits into a Y. The Midfield Concourse lies west of it.
- **Surroundings.** An island of its own. Sea to the north and west, the green hills of Lantau and the towers of Tung Chung to the south, and the long bridge to Macau and Zhuhai.
- **Simplified.** The Terminal 2 concourse being built between the north and centre runways isn't there.
- **Watch for.** The long taxi from the north runway. Planes cross the centre runway on the way.

### JFK, New York John F. Kennedy
KJFK · 40.6394, −73.7793 · 4 m · grid 121°

| Runway | Length | Landings start |
|---|---|---|
| 04L/22R | 3,682 m | 141 m in from 04L, 1,044 m from 22R |
| 04R/22L | 2,560 m | at the ends |
| 13L/31R | 3,048 m | 276 m in from 13L, 314 m from 31R |
| 13R/31L | 4,423 m | 623 m in from 13R, 995 m from 31L |

- **Runway use.** The most used patterns in the year to August 2024, by hours: landing 31L and 31R with take-offs from 31L, 20%; landing 22L and 22R with take-offs from 22R and 31L, 13%, or from 22R alone, 12%; landing 04L and 04R with take-offs from 04L, 9%, or 04L and 31L, 9%; landing 13L and 22L with take-offs from 13R, 9%.
- **Wind.** North-westerly in winter, southerly sea breezes in summer. The weights here follow the pattern shares above. **Check.**
- **Traffic.** 464,281 flights in 2025. Scheduled flights are capped at 81 an hour.
- **Terminals.** A ring of separate buildings in the angle between the runways.
- **Surroundings.** Jamaica Bay and its marshes to the south and west, dense suburbs elsewhere, the Belt Parkway along the north.
- **Simplified.** Terminals are as on the map in December 2026. Take-offs from 31L really start partway down, west of the crossing with 04L/22R. Here they start at its end.
- **Watch for.** The runways cross, so a landing on one holds up a take-off on the other.

### ORD, Chicago O'Hare
KORD · 41.9786, −87.9048 · 207 m · grid 90°

| Runway | Length | Runway | Length |
|---|---|---|---|
| 09L/27R | 2,286 m | 10C/28C | 3,292 m |
| 09C/27C | 3,427 m | 10R/28L | 2,286 m |
| 09R/27L | 3,432 m | 04L/22R | 2,286 m |
| 10L/28R | 3,962 m | 04R/22L | 2,461 m |

- **Runway use.** West flow lands on 27R, 27C and 28C, and takes off from 27L, 28R and 22L. East flow is its mirror: 09L, 09C and 10C, then 09R and 10L. I chose 04R as the third take-off runway to match. **Check.**
- **Wind.** An FAA briefing gives west 57%, east 37%, south 4% and north 2%.
- **Traffic.** 857,392 flights in 2025, the most anywhere. Summer 2026 was capped at 2,708 a day.
- **Terminals.** T1 to T3 in the middle, T5 to the east. Concourse C is an island.
- **Surroundings.** Suburbs and warehouses on every side, motorways to the north and east, and a strip of forest along the Des Plaines River.
- **Simplified.** 10R/28L and 04L/22R stay on standby in both plans. They come in when no plan is possible.
- **Watch for.** Taxiing from 27R takes a long time. It is 5 to 8 km.

### ATL, Hartsfield-Jackson Atlanta
KATL · 33.6367, −84.4281 · 313 m · grid 90°

| Runway | Length | Landings start |
|---|---|---|
| 08L/26R | 2,743 m | at the ends |
| 08R/26L | 3,048 m | at the ends |
| 09L/27R | 3,776 m | 152 m in from 27R |
| 09R/27L | 2,743 m | at the ends |
| 10/28 | 2,743 m | at the ends |

- **Runway use.** The outer runway of each pair lands and the inner one takes off. The fifth does both. West flow 60 to 70% of the time.
- **Wind.** Light, and mostly westerly.
- **Traffic.** 807,625 flights and 106.3 million passengers in 2025, the most passengers anywhere. In good weather it can handle over 230 an hour.
- **Terminals.** Seven parallel concourses in a row, between the pairs. The tidiest layout of the ten.
- **Surroundings.** Woods and suburbs. The I-85 to the west, the I-75 to the east, and the I-285, which passes under the fifth runway.
- **Simplified.** Planes from the outer runways cross the inner one. In life, many of those from 26R go round its end on a special taxiway.
- **Watch for.** It should look calm, even with 115 planes on the ground and in the air.

### SFO, San Francisco International
KSFO · 37.6198, −122.3748 · 4 m · grid 118°

| Runway | Length | Landings start |
|---|---|---|
| 10L/28R | 3,618 m | 91 m in from 28R |
| 10R/28L | 3,469 m | 91 m in from 28L |
| 01L/19R | 2,332 m | 197 m in from 01L |
| 01R/19L | 2,640 m | 171 m in from 01R |

- **Runway use.** Two pairs, each only 228 m apart, crossing in the middle. It usually lands on the 28s and takes off from the 01s. In a southerly storm it lands on the 19s and takes off from the 10s.
- **The 2026 change.** For years, planes landed on both 28s side by side in clear weather. The FAA stopped that on 31 March 2026, and the rate fell from 54 an hour to 36. Since 12 August it allows a closer stagger, and the airport now says its old arrival rate is back. That is why this plan has `staggered_approaches`, not a gap of zero.
- **Wind.** Steady west to north-west, strongest in the afternoon. **Check** the 90:10 split.
- **Fog.** The two landing runways count as one in low visibility. The rate roughly halves.
- **Traffic.** 416,288 flights in 2025.
- **Terminals.** A ring of piers round a central garage, in the south-west corner.
- **Surroundings.** Both pairs of runways run out into the bay. The 101 motorway and the railway to the west, towns up the hills behind.
- **Simplified.** Long-haul take-offs really use the 28s. Here they use the 01s with the rest.
- **Watch for.** Press Fog. Delays should build within the hour.

## 6. What the prototype showed

One calm day and four badly disrupted ones at each airport, on Normal traffic. The disrupted days had a surprise every 15 to 45 minutes. "Delay" is the average delay at its worst.

| | Calm: delay | Calm: diverted | Busiest hour | Most planes at once | Disrupted: diverted a day | Disrupted: worst delay | Forced moves |
|---|---|---|---|---|---|---|---|
| LHR | 6 min | 0 | 86 | 75 | 116 | 49 min | 3.0% |
| LGW | 3 min | 0 | 48 | 36 | 12 | 57 min | 1.9% |
| LCY | 1 min | 0 | 19 | 13 | 16 | 54 min | 6.4% |
| CDG | 2 min | 0 | 87 | 76 | 9 | 30 min | 2.9% |
| DXB | 5 min | 0 | 70 | 67 | 27 | 45 min | 4.3% |
| HKG | 4 min | 0 | 71 | 67 | 7 | 27 min | 1.9% |
| JFK | 3 min | 0 | 91 | 76 | 13 | 37 min | 5.6% |
| ORD | 4 min | 0 | 168 | 119 | 13 | 32 min | 2.1% |
| ATL | 2 min | 0 | 159 | 115 | 14 | 35 min | 3.0% |
| SFO | 12 min | 0 | 74 | 84 | 41 | 88 min | 6.6% |

- **Nothing stopped.** All 50 days finished with the session's own assertions on. Two more calm days at each airport gave no diversions and a worst average delay of 12 minutes, at SFO.
- **Forced moves are over today's 2% limit** at most airports on the disrupted days. JFK, SFO and LCY are worst. 3-4's holding ring should help, and it wasn't in the prototype. Measure again after T4. If a preset is still over, set its own limit in the test and say so in the notes.
- **Longer landing rolls will cost capacity.** Try LGW, LCY and SFO first after T6. If a calm day at one of them goes over 15 minutes, lower its `turnaround_min` or its arrivals a little, and say so.
- **Taxiing looks right.** Half of all planes taxi at 7 to 10 m/s, and the fastest at about 22. The sharpest turn was 45° in a second, which is the limit today.
- **The holding ring from 3-4 should fit all ten.** I worked this out on its own, not in the prototype. Its radius is 6 km at most of them and 7.3 km at Paris. The fastest any plane must fly to join is 130 m/s, against a cap of 150.
- **Time to start and skip to 08:30**, natively: 2 ms at LCY, 50 ms at LHR, 290 ms at ORD.

**Keep the checks affordable.** There are now 14 presets. A day at all ten real airports took under three minutes at one-second steps, but `play-motion` steps every 250 ms with every scan on. In `just ci`, run each real airport for three hours with one seed. Leave full days to `just play-motion` and `just play-seeds`.

## 7. Finish

- Run `just ci`, `just play-motion 0..20`, `just play-seeds 100` and `just play-buttons 0..50` one last time.
- Update `AGENTS.md` and `README.md` where they describe anything that changed, and `design/invariants.md` for new or changed invariants.
- End `design/phase-4-1-notes.md` with what was done, what wasn't, every number you tuned, and what Harry should look at first.

## 8. Left out on purpose

- Editing an airport, or making a new one.
- Heathrow's afternoon swap, night closures, noise rules and slots.
- Steep approaches, slopes and high or hot airports.
- Real airline names, logos or colours. The codes in flight numbers are real; the tails stay invented.
- Live weather or live flights.
- Vehicles, cars and boats.
- Different landing runways for different airlines or aircraft sizes.

## 9. Where the facts came from

**Licences.**
- Runway positions, lengths and thresholds are from [OurAirports](https://ourairports.com/data/), which is public domain. Dubai's coordinates there are of the landing thresholds, so I extended the ends to match the published lengths.
- Buildings and surroundings were traced by eye from [OpenStreetMap](https://www.openstreetmap.org/copyright). Its licence, the ODbL, asks for the credit line in T9 and T10. It may also cover the traced data itself. Harry should decide how to state that in the repo, and this isn't legal advice.
- No other map data may be copied in. Some community airport files are under the GPL.

**Traffic.** [ACI figures for 2025](https://transitbarometer.com/busiest-airports/world/) for ORD, ATL, LHR, CDG and JFK. [HKIA](https://www.hongkongairport.com/en/media-centre/press-release/2026/pr_1849) for HKG. [Wikipedia](https://en.wikipedia.org/wiki/San_Francisco_International_Airport) for SFO. [Business Stats](https://businesstats.com/busiest-airports/) for DXB. [AirAdvisor](https://airadvisor.com/en/statistics/airport-congestion) for LGW. London City's 2025 annual performance report for LCY.

**Limits and runway use.**
- LHR: [ACL's summer 2026 declaration](https://www.acl-uk.org/wp-content/uploads/2025/10/S26-Declaration-Appendices-RSL1.pdf), and heathrow.com for its runway use.
- DXB: [ACL's summer 2025 declaration](https://www.acl-uk.org/wp-content/uploads/2024/10/S25-DXB-Capacity-Declaration-20241003.pdf).
- HKG: [Civil Aviation Department](https://www.cad.gov.hk/english/ac_path.html).
- JFK: [Port Authority briefing, September 2024](https://www.panynj.gov/content/dam/port-authority/aircraft-noise/jfkac-presentation-sep-2024.pdf), and Federal Register 2026-12591 for the cap.
- ORD: [FAA briefing, May 2022](https://oharenoise.org/resources/presentations/ad-hoc-daytime-noise-subcommittee/1165-o-hare-daytime-runway-operations-may-12-2022/file), and Federal Register 2026-07665 for the cap.
- SFO: [Simple Flying](https://simpleflying.com/sfo-parallel-landings-banned-faa-capacity-cut/) on the ban, and [WGN](https://wgntv.com/news/traffic/ohare-midway-among-u-s-airports-with-worst-on-time-arrival) on its recovery.
- Wake categories: [SKYbrary](https://skybrary.aero). I confirmed the newer gaps at CDG and HKG only, and assumed them elsewhere.

**My own estimates.** Hourly profiles, aircraft mixes, airline mixes, turnaround times, wind speeds and surprise weights. They are reasonable, not researched to the same standard. Treat every one as **Check**.

## Appendix A. `mod.rs`: the types

```rust file=mod.rs
//! The real airports, as data. Positions are whole metres on the airport's
//! own grid: how far along `grid_deg`, then how far to the left of it.

#[rustfmt::skip]
mod layouts;
#[rustfmt::skip]
mod operations;
#[rustfmt::skip]
mod surroundings;

pub use layouts::LAYOUTS;
pub use operations::{OPERATIONS, Operations, Plan};
pub use surroundings::SURROUNDINGS;

/// A place on an airport's grid: metres along it, and to the left of it.
pub type At = (i32, i32);

/// Which sides of a pier have stands, facing the way it points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    /// Only the left.
    Left,
    /// Only the right.
    Right,
    /// Both.
    Both,
}

/// A runway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    /// The end with the lower number.
    pub low: &'static str,
    /// The other end.
    pub high: &'static str,
    /// True heading of a plane landing on the low end.
    pub heading_deg: u16,
    /// Its middle.
    pub centre: At,
    /// Length of the tarmac.
    pub length_m: u32,
    /// How far in from each end planes may first touch down: low end, high end.
    pub displaced_m: (u16, u16),
    /// Its width.
    pub width_m: u16,
}

/// A pier with stands along it, or a row of stands with no building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pier {
    /// What it is called.
    pub name: &'static str,
    /// The terminal it belongs to, by its place in `terminals`.
    pub terminal: usize,
    /// The middle of the end it starts from.
    pub from: At,
    /// The way it points.
    pub heading_deg: u16,
    /// Its length, width and height. No building stands where the height is 0.
    pub size_m: (i64, i64, i64),
    /// Which sides have stands.
    pub sides: Sides,
    /// Stands on each side, how far along the first is, and the gap between them.
    pub stands: (i64, i64, i64),
}

/// A round terminal with stands about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingData {
    /// The terminal it is, by its place in `terminals`.
    pub terminal: usize,
    /// Its middle.
    pub centre: At,
    /// Radius of the building.
    pub wall_m: i64,
    /// Radius of the stands' middles.
    pub stands_m: i64,
    /// True bearing of the first stand from the middle.
    pub first_deg: u16,
    /// True bearing of the last stand, going anticlockwise.
    pub last_deg: u16,
    /// How many stands.
    pub stands: i64,
    /// Height of the building.
    pub height_m: i64,
}

/// A building without stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hall {
    /// Its middle.
    pub centre: At,
    /// Its length along `heading_deg`.
    pub width_m: i64,
    /// Its length across it.
    pub depth_m: i64,
    /// The way it points.
    pub heading_deg: u16,
    /// Its height.
    pub height_m: i64,
}

/// A row of parking spots for planes waiting for a gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// The first spot.
    pub from: At,
    /// The way the row runs.
    pub heading_deg: u16,
    /// How many spots.
    pub count: i64,
    /// The way the planes face.
    pub nose_deg: u16,
    /// The gap between spots.
    pub pitch_m: i64,
}

/// Where everything on an airport stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirportData {
    /// Three-letter code.
    pub code: &'static str,
    /// True bearing of the grid's first axis: the way most runways run.
    pub grid_deg: u16,
    /// Its runways.
    pub runways: &'static [Strip],
    /// Taxiways, as lines that join wherever they touch or cross.
    pub taxiways: &'static [&'static [At]],
    /// Its piers and rows of stands.
    pub piers: &'static [Pier],
    /// Its round terminal, if it has one.
    pub ring: Option<RingData>,
    /// Other buildings.
    pub halls: &'static [Hall],
    /// Where the tower is, and its height.
    pub tower: (At, u16),
    /// Parking spots.
    pub parking: &'static [Row],
    /// What the terminals are called.
    pub terminals: &'static [&'static str],
}

/// What covers the ground everywhere that nothing else does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// Farmland.
    Fields,
    /// Dense streets and blocks.
    City,
    /// Suburban streets.
    Houses,
    /// Sand.
    Sand,
    /// Open water.
    Sea,
    /// Woodland.
    Trees,
}

/// What a patch of ground is, in the order to draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    /// Sea, lake, dock or reservoir.
    Water,
    /// Land in the sea.
    Land,
    /// High ground.
    Hills,
    /// Marsh.
    Marsh,
    /// Woods and parks.
    Woods,
    /// Suburban streets.
    Houses,
    /// Dense streets and blocks.
    City,
    /// Warehouses and yards.
    Works,
}

/// What a line on the ground is, in the order to draw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Line {
    /// A river too narrow to have banks.
    River,
    /// A railway.
    Railway,
    /// A main road.
    Road,
    /// A motorway.
    Motorway,
}

/// What is round an airport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surroundings {
    /// What covers the ground.
    pub ground: Ground,
    /// The airport's own grass, over everything else here.
    pub fence: &'static [At],
    /// Patches of ground.
    pub areas: &'static [(Area, &'static [At])],
    /// Roads, railways and rivers.
    pub lines: &'static [(Line, &'static [At])],
    /// Places to name, and where.
    pub names: &'static [(&'static str, At)],
    /// Places too far away to see: true bearing and kilometres.
    pub far: &'static [(&'static str, u16, u16)],
}

const fn strip(
    low: &'static str,
    high: &'static str,
    heading_deg: u16,
    centre: At,
    length_m: u32,
    displaced_m: (u16, u16),
    width_m: u16,
) -> Strip {
    Strip {
        low,
        high,
        heading_deg,
        centre,
        length_m,
        displaced_m,
        width_m,
    }
}

const fn pier(
    name: &'static str,
    terminal: usize,
    from: At,
    heading_deg: u16,
    size_m: (i64, i64, i64),
    sides: Sides,
    stands: (i64, i64, i64),
) -> Pier {
    Pier {
        name,
        terminal,
        from,
        heading_deg,
        size_m,
        sides,
        stands,
    }
}

const fn hall(centre: At, width_m: i64, depth_m: i64, heading_deg: u16, height_m: i64) -> Hall {
    Hall {
        centre,
        width_m,
        depth_m,
        heading_deg,
        height_m,
    }
}

const fn row(from: At, heading_deg: u16, count: i64, nose_deg: u16, pitch_m: i64) -> Row {
    Row {
        from,
        heading_deg,
        count,
        nose_deg,
        pitch_m,
    }
}
```

## Appendix B. `layouts.rs`: where everything stands

Measured on each airport's own grid; T1 says how to turn it into compass directions. `strip` is a runway, `pier` a building or a row of stands, `hall` a building without stands, and `row` a line of parking spots.

```rust file=layouts.rs
//! Where everything stands at each airport, in metres on its own grid.
use super::{AirportData, RingData, Sides, hall, pier, row, strip};

/// London Heathrow.
const LHR: AirportData = AirportData {
    code: "LHR",
    grid_deg: 90,
    runways: &[
        strip("09L", "27R", 90, (0, 707), 3901, (307, 0), 45),
        strip("09R", "27L", 90, (63, -708), 3658, (309, 0), 45),
    ],
    taxiways: &[
        &[(-1950, 520), (1950, 520)], &[(-1650, 430), (1699, 430)], &[(-1766, -520), (1892, -520)],
        &[(-1850, -430), (1734, -430)], &[(-1950, 707), (-1950, 520)], &[(1950, 707), (1950, 520)],
        &[(-1766, -708), (-1766, -520)], &[(1892, -708), (1892, -520)], &[(0, 707), (0, 520)],
        &[(975, 707), (1115, 520)], &[(-975, 707), (-1115, 520)], &[(63, -708), (63, -520)],
        &[(978, -708), (1118, -520)], &[(-852, -708), (-992, -520)], &[(-1595, 430), (-1595, 520)],
        &[(-830, 430), (-830, 520)], &[(-430, 430), (-430, 520)], &[(420, 430), (420, 520)],
        &[(1040, 430), (1040, 520)], &[(1650, 430), (1650, 520)], &[(-1595, -430), (-1595, -520)],
        &[(-830, -430), (-830, -520)], &[(-430, -430), (-430, -520)], &[(420, -430), (420, -520)],
        &[(1040, -430), (1040, -520)], &[(1650, -430), (1650, -520)], &[(-1595, -430), (-1595, 430)],
        &[(-1207, -430), (-1207, 430)], &[(-830, -430), (-830, 430)], &[(-430, -430), (-430, 430)],
        &[(1090, -430), (1090, 430)], &[(1440, -430), (1440, 430)], &[(1650, -430), (1650, 430)],
        &[(-430, -40), (100, -40)], &[(-430, 280), (420, 280), (420, 430)], &[(-866, -898), (1892, -898)],
        &[(1892, -708), (1892, -898)], &[(63, -708), (63, -898)], &[(1040, -520), (1040, -898)],
        &[(655, -1399), (1287, -830)], &[(1040, -898), (655, -1398)],
    ],
    piers: &[
        pier("T5A", 0, (-1851, -161), 0, (400, 158, 40), Sides::Right, (5, 50, 75)),
        pier("T5B", 0, (-1390, -236), 0, (457, 50, 14), Sides::Both, (6, 41, 75)),
        pier("T5C", 0, (-1025, -236), 0, (457, 50, 14), Sides::Both, (6, 41, 75)),
        pier("T3 north", 1, (150, 110), 270, (410, 30, 14), Sides::Both, (5, 70, 75)),
        pier("T3 south", 1, (150, -190), 270, (410, 30, 14), Sides::Both, (5, 70, 75)),
        pier("T2B", 2, (1271, -252), 0, (531, 40, 14), Sides::Both, (7, 40, 75)),
        pier("T2A north", 2, (600, 215), 90, (390, 60, 14), Sides::Left, (5, 45, 75)),
        pier("T2A south", 2, (600, -215), 90, (390, 60, 14), Sides::Right, (5, 45, 75)),
        pier("T4", 3, (800, -1470), 48, (610, 60, 14), Sides::Left, (8, 45, 75)),
    ],
    ring: None,
    halls: &[
        hall((225, -40), 130, 420, 90, 24),
        hall((795, 0), 390, 370, 90, 32),
        hall((1115, -1250), 300, 90, 48, 22),
    ],
    tower: ((440, -150), 87),
    parking: &[row((-630, 300), 180, 8, 270, 75), row((800, -1000), 270, 8, 180, 75)],
    terminals: &["T5", "T3", "T2", "T4"],
};

/// London Gatwick.
const LGW: AirportData = AirportData {
    code: "LGW",
    grid_deg: 78,
    runways: &[
        strip("08R", "26L", 78, (5, -20), 3317, (393, 427), 45),
        strip("08L", "26R", 78, (-349, 176), 2561, (321, 416), 45),
    ],
    taxiways: &[
        &[(-1800, 370), (1200, 370), (1270, 300), (1830, 300)], &[(-1654, -20), (-1800, 80), (-1800, 370)],
        &[(-1630, 176), (-1630, 370)], &[(932, 176), (932, 370)], &[(1664, -20), (1663, 170)],
        &[(1080, 170), (1750, 170)], &[(940, 370), (1080, 170)], &[(1750, 170), (1750, 300)],
        &[(5, -20), (5, 370)], &[(834, -20), (1020, 256)], &[(-824, -20), (-1080, 370)],
        &[(-349, 176), (-349, 370)], &[(291, 176), (420, 370)], &[(-989, 176), (-1130, 370)],
        &[(590, 480), (1200, 480)], &[(590, 770), (1200, 770)], &[(1200, 370), (1200, 770)],
        &[(590, 370), (590, 1000)], &[(270, 370), (270, 1000)], &[(590, 770), (860, 870)],
        &[(850, 770), (850, 1300)], &[(1110, 770), (1110, 1300)], &[(1200, 585), (1840, 585)],
        &[(1200, 770), (1300, 585)], &[(1290, 300), (1290, 585)], &[(1110, 1125), (1660, 1125)],
        &[(1110, 905), (1840, 905)],
    ],
    piers: &[
        pier("Pier 5", 0, (980, 1290), 168, (385, 30, 14), Sides::Both, (5, 45, 75)),
        pier("Pier 6", 0, (1140, 625), 258, (460, 30, 14), Sides::Both, (6, 45, 75)),
        pier("Pier 4", 0, (1240, 985), 78, (385, 40, 14), Sides::Left, (5, 45, 75)),
        pier("Pier 2", 1, (1850, 455), 258, (460, 30, 14), Sides::Both, (6, 45, 75)),
        pier("Pier 3", 1, (1850, 770), 258, (385, 30, 14), Sides::Both, (5, 45, 75)),
        pier("Stands 230", 0, (430, 500), 348, (380, 0, 0), Sides::Both, (5, 40, 75)),
    ],
    ring: None,
    halls: &[
        hall((1080, 1400), 260, 120, 78, 26),
        hall((1950, 560), 110, 560, 78, 26),
    ],
    tower: ((1300, 1230), 40),
    parking: &[row((-60, 520), 78, 4, 348, 75), row((-560, 520), 78, 5, 348, 75)],
    terminals: &["North", "South"],
};

/// London City.
const LCY: AirportData = AirportData {
    code: "LCY",
    grid_deg: 93,
    runways: &[
        strip("09", "27", 93, (0, 0), 1508, (0, 0), 30),
    ],
    taxiways: &[
        &[(-870, -95), (754, -95)], &[(-754, 0), (-754, -95)], &[(754, 0), (754, -95)], &[(0, 0), (0, -95)],
        &[(377, 0), (447, -95)], &[(-377, 0), (-447, -95)],
    ],
    piers: &[
        pier("West and East piers", 0, (-700, -225), 93, (1406, 30, 14), Sides::Left, (18, 40, 78)),
    ],
    ring: None,
    halls: &[
        hall((-374, -290), 150, 100, 93, 18),
    ],
    tower: ((-90, -300), 40),
    parking: &[row((-775, -175), 273, 2, 183, 75)],
    terminals: &["Terminal"],
};

/// Paris Charles de Gaulle.
const CDG: AirportData = AirportData {
    code: "CDG",
    grid_deg: 85,
    runways: &[
        strip("08L", "26R", 85, (1324, -1517), 4215, (0, 600), 45),
        strip("08R", "26L", 85, (1480, -1904), 2700, (0, 0), 60),
        strip("09L", "27R", 85, (-1182, 1878), 2700, (0, 0), 60),
        strip("09R", "27L", 85, (-1334, 1495), 4200, (0, 600), 45),
    ],
    taxiways: &[
        &[(-784, -1330), (3432, -1330)], &[(-634, -1230), (3166, -1230)], &[(-3434, 1310), (766, 1310)],
        &[(-3234, 1210), (566, 1210)], &[(-170, -1710), (3080, -1710)], &[(-2782, 1684), (418, 1684)],
        &[(-784, -1517), (-784, -1330)], &[(3432, -1517), (3432, -1330)], &[(-3434, 1495), (-3434, 1310)],
        &[(766, 1495), (766, 1310)], &[(130, -1904), (130, -1710)], &[(2830, -1904), (2830, -1710)],
        &[(-2532, 1878), (-2532, 1684)], &[(168, 1878), (168, 1684)], &[(1324, -1517), (1324, -1330)],
        &[(2378, -1517), (2518, -1330)], &[(270, -1517), (130, -1330)], &[(-1334, 1495), (-1334, 1310)],
        &[(-284, 1495), (-144, 1310)], &[(-2384, 1495), (-2524, 1310)], &[(1480, -1904), (1480, -1710)],
        &[(2155, -1904), (2295, -1710)], &[(805, -1904), (665, -1710)], &[(-1182, 1878), (-1182, 1684)],
        &[(-507, 1878), (-367, 1684)], &[(-1857, 1878), (-1997, 1684)],
        &[(-170, -1710), (-1000, -1600), (-1000, -1330), (-784, -1330)],
        &[(3080, -1710), (3640, -1600), (3640, -1330), (3431, -1330)],
        &[(-2782, 1684), (-3640, 1580), (-3640, 1310), (-3434, 1310)],
        &[(418, 1684), (970, 1580), (970, 1310), (766, 1310)], &[(1000, -1330), (1000, -1710)],
        &[(2000, -1330), (2000, -1710)], &[(-1900, 1310), (-1900, 1684)], &[(-700, 1310), (-700, 1684)],
        &[(-500, -1230), (-500, -1330)], &[(300, -1230), (300, -1330)], &[(1100, -1230), (1100, -1330)],
        &[(1860, -1230), (1860, -1330)], &[(2600, -1230), (2600, -1330)], &[(3000, -1230), (3000, -1330)],
        &[(-2800, 1210), (-2800, 1310)], &[(-1900, 1210), (-1900, 1310)], &[(-1388, 1210), (-1388, 1310)],
        &[(-640, 1210), (-640, 1310)], &[(200, 1210), (200, 1310)],
        &[(-988, 635), (-1012, 772), (-1082, 892), (-1188, 981), (-1319, 1029), (-1457, 1029), (-1588, 981), (-1694, 892), (-1764, 772), (-1788, 635), (-1764, 498), (-1694, 378), (-1588, 289), (-1457, 241), (-1319, 241), (-1188, 289), (-1082, 378), (-1012, 498), (-988, 635)],
        &[(-1388, 1035), (-1388, 1210)], &[(-988, 635), (-640, 635)],
        &[(-640, 1210), (-640, -250), (-420, -470)], &[(-420, -1230), (-420, -250)],
        &[(-640, -250), (2600, -250)], &[(970, 1310), (1470, 1100), (1470, -250)],
        &[(2600, -250), (2600, -1230)], &[(-420, -970), (690, -970)], &[(690, -970), (690, -1230)],
        &[(-420, -420), (1470, -420)], &[(1480, -1230), (1480, -250)], &[(1860, -1230), (1860, -250)],
        &[(2240, -1230), (2240, -250)],
    ],
    piers: &[
        pier("2B and 2D", 1, (-230, -610), 85, (830, 80, 20), Sides::Left, (11, 40, 75)),
        pier("2A and 2C", 1, (-230, -770), 85, (830, 80, 20), Sides::Right, (11, 40, 75)),
        pier("2F", 1, (770, -575), 85, (605, 60, 20), Sides::Left, (8, 40, 75)),
        pier("2E K", 1, (780, -985), 85, (605, 50, 14), Sides::Right, (8, 40, 75)),
        pier("2E L", 1, (1650, -1080), 355, (680, 40, 14), Sides::Both, (9, 40, 75)),
        pier("2E M", 1, (2070, -1080), 355, (680, 40, 14), Sides::Both, (9, 40, 75)),
    ],
    ring: Some(RingData { terminal: 0, centre: (-1388, 635), wall_m: 190, stands_m: 250, first_deg: 145, last_deg: 205, stands: 16, height_m: 30 }),
    halls: &[
        hall((180, -690), 820, 60, 85, 24),
        hall((1070, -780), 560, 130, 85, 24),
        hall((-200, 395), 160, 120, 85, 14),
    ],
    tower: ((-240, 60), 80),
    parking: &[row((-2500, 1040), 85, 8, 175, 75), row((2760, -1000), 175, 1, 85, 75), row((2200, -60), 85, 4, 355, 75)],
    terminals: &["T1", "T2"],
};

/// Dubai International.
const DXB: AirportData = AirportData {
    code: "DXB",
    grid_deg: 121,
    runways: &[
        strip("12L", "30R", 121, (-1014, 198), 4351, (450, 300), 60),
        strip("12R", "30L", 121, (647, -198), 4447, (715, 132), 60),
    ],
    taxiways: &[
        &[(-3420, 0), (3020, 0)], &[(-1826, -385), (3020, -385)], &[(-3476, -485), (1124, -485)],
        &[(-3190, 385), (1162, 385)], &[(-3190, 198), (-3190, 0)], &[(1162, 198), (1162, 0)],
        &[(-3190, 198), (-3190, 385)], &[(1162, 198), (1162, 385)], &[(-1576, -198), (-1576, -385)],
        &[(2870, -198), (2870, -385)], &[(-1014, 198), (-1014, 0)], &[(74, 198), (214, 0)],
        &[(-2102, 198), (-2242, 0)], &[(647, -198), (647, -385)], &[(1759, -198), (1899, -385)],
        &[(-465, -198), (-605, -385)], &[(2870, -198), (2870, 0)], &[(-1826, -485), (-1826, 0)],
        &[(3020, -385), (3020, 0)], &[(2870, -385), (3020, -385)], &[(-2350, -385), (-2350, 0)],
        &[(-300, -385), (-300, 0)], &[(500, -385), (500, 0)], &[(1700, -385), (1700, 0)],
        &[(-3420, 0), (-3420, -960)], &[(-3420, -485), (-3153, -485)], &[(-1826, -385), (-2350, -385)],
        &[(-3420, -960), (850, -960)], &[(-2350, -960), (-2350, -385)], &[(-110, -960), (-110, -385)],
        &[(850, -960), (850, -385)], &[(-1000, -485), (-1000, -385)], &[(-600, -485), (-600, -385)],
        &[(500, -485), (500, -385)], &[(-2120, 485), (-1160, 485)], &[(-2120, 385), (-2120, 485)],
        &[(-1160, 385), (-1160, 485)],
    ],
    piers: &[
        pier("Concourse D", 0, (-3274, -750), 121, (740, 70, 26), Sides::Both, (7, 80, 95)),
        pier("Concourse C", 1, (-2166, -750), 121, (1193, 60, 26), Sides::Both, (12, 75, 95)),
        pier("Concourse B", 1, (-936, -750), 121, (668, 90, 32), Sides::Both, (6, 95, 95)),
        pier("Concourse A", 1, (36, -685), 121, (672, 90, 32), Sides::Both, (6, 98, 95)),
        pier("Terminal 2", 2, (-1900, 640), 121, (680, 50, 14), Sides::Right, (9, 40, 75)),
    ],
    ring: None,
    halls: &[
        hall((-1835, -1100), 260, 120, 121, 24),
        hall((-700, -1110), 620, 110, 121, 26),
        hall((-1560, 740), 500, 70, 121, 18),
    ],
    tower: ((-1350, -1070), 87),
    parking: &[row((1100, -590), 121, 8, 211, 75), row((1950, -590), 121, 8, 211, 75)],
    terminals: &["Terminal 1", "Terminal 3", "Terminal 2"],
};

/// Hong Kong International.
const HKG: AirportData = AirportData {
    code: "HKG",
    grid_deg: 71,
    runways: &[
        strip("07L", "25R", 71, (-392, 1592), 3800, (0, 0), 60),
        strip("07C", "25C", 71, (720, -43), 3800, (172, 177), 60),
        strip("07R", "25L", 71, (395, -1593), 3800, (160, 0), 60),
    ],
    taxiways: &[
        &[(-2292, 1405), (1508, 1405)], &[(-1180, 144), (2620, 144)], &[(-1180, -230), (2620, -230)],
        &[(-1030, -320), (2600, -320)], &[(-1505, -1405), (2295, -1405)], &[(-1355, -1315), (2295, -1315)],
        &[(-2292, 1592), (-2292, 1405)], &[(1508, 1592), (1508, 1405)], &[(-1180, -43), (-1180, 144)],
        &[(2620, -43), (2620, 144)], &[(-1180, -43), (-1180, -230)], &[(2620, -43), (2620, -230)],
        &[(-1505, -1593), (-1505, -1405)], &[(2295, -1593), (2295, -1405)], &[(-392, 1592), (-392, 1405)],
        &[(558, 1592), (698, 1405)], &[(-1342, 1592), (-1482, 1405)], &[(720, -43), (720, 144)],
        &[(1670, -43), (1810, 144)], &[(-230, -43), (-370, 144)], &[(720, -43), (720, -230)],
        &[(1670, -43), (1810, -230)], &[(-230, -43), (-370, -230)], &[(395, -1593), (395, -1405)],
        &[(1345, -1593), (1485, -1405)], &[(-555, -1593), (-695, -1405)], &[(-600, 144), (-600, 1405)],
        &[(1508, 144), (1508, 1405)], &[(-1030, -320), (-1030, -230)], &[(-15, -320), (-15, -230)],
        &[(760, -320), (760, -230)], &[(1430, -320), (1430, -230)], &[(2000, -320), (2000, -230)],
        &[(2470, -320), (2470, -230)], &[(-300, -1405), (-300, -1315)], &[(280, -1405), (280, -1315)],
        &[(760, -1405), (760, -1315)], &[(1430, -1405), (1430, -1315)], &[(2000, -1405), (2000, -1315)],
        &[(-15, -1315), (-15, -320)], &[(280, -1315), (280, -320)], &[(600, -1315), (600, -320)],
        &[(760, -1315), (760, -320)], &[(1100, -1315), (1100, -320)], &[(1430, -1315), (1430, -320)],
        &[(1953, -662), (1564, -273)], &[(1953, -978), (1564, -1367)], &[(1677, -768), (1373, -464)],
        &[(1677, -872), (1373, -1176)], &[(2700, -680), (2000, -680)], &[(2600, -960), (2000, -960)],
        &[(2700, -680), (2600, -560), (2600, -320)], &[(2600, -960), (2600, -1130), (2295, -1315)],
        &[(1430, -820), (1720, -820)], &[(1677, -768), (1720, -820)], &[(1677, -872), (1720, -820)],
    ],
    piers: &[
        pier("Midfield Concourse", 1, (930, -440), 161, (715, 50, 14), Sides::Both, (9, 50, 75)),
        pier("T1 spine", 0, (2640, -820), 251, (610, 50, 26), Sides::Both, (8, 45, 75)),
        pier("T1 north-west", 0, (1900, -800), 296, (480, 40, 22), Sides::Both, (5, 140, 75)),
        pier("T1 south-west", 0, (1900, -840), 206, (480, 40, 22), Sides::Both, (5, 140, 75)),
        pier("T1 north", 0, (2790, -560), 341, (235, 60, 26), Sides::Left, (3, 45, 75)),
        pier("Midfield apron east", 1, (430, -420), 161, (755, 0, 0), Sides::Both, (10, 40, 75)),
        pier("Midfield apron west", 1, (130, -420), 161, (755, 0, 0), Sides::Both, (10, 40, 75)),
    ],
    ring: None,
    halls: &[
        hall((2850, -840), 160, 460, 71, 34),
    ],
    tower: ((1300, -860), 83),
    parking: &[row((-140, -480), 161, 8, 251, 75)],
    terminals: &["Terminal 1", "Midfield"],
};

/// New York John F. Kennedy.
const JFK: AirportData = AirportData {
    code: "JFK",
    grid_deg: 121,
    runways: &[
        strip("04L", "22R", 31, (1031, 147), 3682, (141, 1044), 61),
        strip("04R", "22L", 31, (1945, 573), 2560, (0, 0), 61),
        strip("13L", "31R", 121, (181, 1514), 3048, (276, 314), 61),
        strip("13R", "31L", 121, (-505, -531), 4423, (623, 995), 61),
    ],
    taxiways: &[
       
        &[(-760, -290), (640, -290), (780, -160), (780, 1160), (680, 1250), (-560, 1250), (-800, 1180), (-1130, 1030), (-1400, 820), (-1480, 560), (-1430, 300), (-1180, 60), (-880, -130), (-760, -290)],
        &[(-2716, -400), (1706, -400)], &[(-1343, 1385), (1705, 1385)], &[(885, -1694), (885, 1988)],
        &[(1760, -707), (1760, 1853)], &[(1290, -400), (1290, 1385)], &[(-2716, -531), (-2716, -400)],
        &[(1706, -531), (1706, -400)], &[(-1343, 1514), (-1343, 1385)], &[(1705, 1514), (1705, 1385)],
        &[(1031, -1694), (885, -1694)], &[(1031, 1988), (885, 1988)], &[(1945, -707), (1760, -707)],
        &[(1945, 1853), (1760, 1853)], &[(-505, -531), (-505, -400)], &[(601, -531), (741, -400)],
        &[(-1611, -531), (-1751, -400)], &[(181, 1514), (181, 1385)], &[(943, 1514), (1083, 1385)],
        &[(-581, 1514), (-721, 1385)], &[(1031, 147), (885, 147)], &[(1031, 1068), (885, 1208)],
        &[(1031, -774), (885, -914)], &[(1945, 573), (1760, 573)], &[(1945, 1213), (1760, 1353)],
        &[(1945, -67), (1760, -207)], &[(-760, -400), (-760, -290)], &[(-200, -400), (-200, -290)],
        &[(300, -400), (300, -290)], &[(640, -400), (640, -290)], &[(-560, 1250), (-560, 1385)],
        &[(0, 1250), (0, 1385)], &[(680, 1250), (680, 1385)], &[(780, 300), (885, 300)],
        &[(780, 900), (885, 900)], &[(885, 100), (1760, 100)], &[(885, 1100), (1760, 1100)],
        &[(1760, -707), (1760, -400)], &[(-408, 101), (-467, -325)], &[(-681, 139), (-741, -286)],
        &[(-253, 60), (-18, -382)], &[(-8, 190), (255, -304)], &[(-27, 253), (534, -289)],
        &[(157, 458), (1013, -368)], &[(-1496, 311), (-948, 1124)], &[(-1301, 107), (-921, 671)],
    ],
    piers: &[
        pier("T1 west", 0, (-540, 150), 219, (325, 40, 14), Sides::Both, (4, 60, 75)),
        pier("T1 east", 0, (-150, 160), 183, (400, 40, 20), Sides::Both, (5, 60, 75)),
        pier("T4 B", 1, (54, 366), 165, (712, 40, 20), Sides::Both, (9, 50, 75)),
        pier("T4 A", 1, (150, 640), 141, (315, 40, 14), Sides::Right, (3, 125, 75)),
        pier("T5, T6 and T7", 2, (-470, 1040), 121, (1055, 60, 14), Sides::Left, (14, 40, 75)),
        pier("T5 east", 2, (520, 960), 211, (380, 60, 14), Sides::Left, (5, 40, 75)),
        pier("T8 satellite", 3, (-1270, 400), 65, (445, 40, 14), Sides::Both, (6, 30, 75)),
    ],
    ring: None,
    halls: &[
        hall((-340, 275), 340, 110, 141, 22),
        hall((-80, 555), 240, 110, 141, 26),
        hall((330, 960), 260, 110, 121, 20),
        hall((-880, 470), 200, 120, 65, 20),
    ],
    tower: ((-120, 420), 98),
    parking: &[row((-2200, -215), 121, 8, 31, 75), row((-1500, -215), 121, 4, 31, 75)],
    terminals: &["T1", "T4", "T5", "T8"],
};

/// Chicago O'Hare.
const ORD: AirportData = AirportData {
    code: "ORD",
    grid_deg: 90,
    runways: &[
        strip("09L", "27R", 90, (-596, 2751), 2286, (0, 0), 46),
        strip("09C", "27C", 90, (-431, 1139), 3427, (0, 0), 61),
        strip("09R", "27L", 90, (-429, 648), 3432, (0, 0), 46),
        strip("10L", "28R", 90, (-158, -1001), 3962, (0, 0), 46),
        strip("10C", "28C", 90, (-494, -1374), 3292, (0, 0), 61),
        strip("10R", "28L", 90, (-697, -2315), 2286, (0, 0), 46),
        strip("04L", "22R", 40, (45, 1281), 2286, (0, 0), 46),
        strip("04R", "22L", 41, (1334, -1829), 2461, (0, 0), 46),
    ],
    taxiways: &[
        &[(-1739, 2616), (547, 2616)], &[(-2300, 894), (1400, 894)], &[(-2145, 538), (1287, 538)],
        &[(-745, 448), (1060, 448)], &[(-2139, -880), (1823, -880)], &[(-1939, -720), (1971, -720)],
        &[(-2300, -1188), (1823, -1188)], &[(-2140, -1544), (1152, -1544)], &[(-1840, -2175), (446, -2175)],
        &[(421, -2666), (2036, -808)], &[(-1739, 2751), (-1739, 2616)], &[(547, 2751), (547, 2616)],
        &[(-596, 2751), (-596, 2616)], &[(-24, 2751), (115, 2616)], &[(-1168, 2751), (-1308, 2616)],
        &[(-2144, 1139), (-2144, 894)], &[(1282, 1139), (1282, 894)], &[(-431, 1139), (-431, 894)],
        &[(426, 1139), (566, 894)], &[(-1288, 1139), (-1428, 894)], &[(-2145, 648), (-2145, 538)],
        &[(1287, 648), (1287, 538)], &[(-429, 648), (-429, 538)], &[(429, 648), (569, 538)],
        &[(-1287, 648), (-1427, 538)], &[(-2139, -1001), (-2139, -880)], &[(1823, -1001), (1823, -880)],
        &[(-158, -1001), (-158, -880)], &[(832, -1001), (973, -880)], &[(-1148, -1001), (-1289, -880)],
        &[(-2140, -1374), (-2140, -1188)], &[(1152, -1374), (1152, -1188)], &[(-494, -1374), (-494, -1188)],
        &[(329, -1374), (469, -1188)], &[(-1317, -1374), (-1457, -1188)], &[(-2140, -1374), (-2140, -1544)],
        &[(1152, -1374), (1152, -1544)], &[(329, -1374), (469, -1544)], &[(-1317, -1374), (-1457, -1544)],
        &[(-1840, -2315), (-1840, -2175)], &[(446, -2315), (446, -2175)], &[(-697, -2315), (-697, -2175)],
        &[(-126, -2315), (14, -2175)], &[(-1268, -2315), (-1408, -2175)], &[(527, -2758), (421, -2666)],
        &[(2141, -900), (2036, -808)], &[(1334, -1829), (1228, -1737)], &[(1738, -1365), (1724, -1167)],
        &[(930, -2293), (733, -2307)], &[(45, 1281), (547, 1281)], &[(412, 1719), (547, 1719)],
        &[(-322, 843), (-322, 894)], &[(780, 2157), (547, 2159)], &[(-690, 405), (-815, 538)],
        &[(547, 2616), (547, 894)], &[(-1500, 2616), (-2300, 1700), (-2300, 894)],
        &[(1400, 894), (1400, 538), (1287, 538)], &[(-1000, 894), (-1000, -720)],
        &[(-1600, 894), (-1600, -720)], &[(-2145, 538), (-2300, 538), (-2300, 894)],
        &[(-520, 538), (-520, -720)], &[(-245, 448), (-245, -410), (-160, -410)],
        &[(40, 448), (40, -212), (-160, -212)], &[(-160, -212), (-160, -720)], &[(115, -280), (115, -720)],
        &[(385, -280), (385, -720)], &[(655, -720), (655, -130)], &[(630, -130), (1060, -130)],
        &[(620, 150), (1060, 150)], &[(1060, 538), (1060, -880)], &[(-245, 448), (-245, 538)],
        &[(400, 448), (400, 538)], &[(955, 448), (955, 538)], &[(-1600, -880), (-1600, -720)],
        &[(-520, -880), (-520, -720)], &[(115, -880), (115, -720)], &[(655, -880), (655, -720)],
        &[(1600, -880), (1600, -720)], &[(-2139, -880), (-2300, -880), (-2300, -1188)],
        &[(-1300, -880), (-1300, -1544)], &[(-300, -880), (-300, -2175)], &[(700, -880), (700, -1544)],
        &[(1151, -1544), (1300, -1544), (1300, -1188)], &[(448, -2175), (700, -1900), (700, -1544)],
        &[(1823, -880), (1980, -880), (2036, -808)], &[(421, -2666), (448, -2175)],
        &[(1228, -1737), (1300, -1544)],
    ],
    piers: &[
        pier("Concourse C", 0, (-380, -290), 0, (620, 30, 14), Sides::Both, (8, 45, 75)),
        pier("Concourse B", 0, (-110, -150), 0, (510, 30, 14), Sides::Both, (6, 45, 75)),
        pier("T1 west stands", 0, (-680, -290), 0, (610, 0, 0), Sides::Right, (8, 45, 75)),
        pier("Concourses E and F", 1, (-20, -260), 180, (380, 30, 14), Sides::Both, (5, 40, 75)),
        pier("Concourses G and H", 2, (250, -260), 180, (380, 30, 14), Sides::Both, (5, 40, 75)),
        pier("Concourse K", 2, (520, -260), 180, (380, 30, 14), Sides::Both, (5, 40, 75)),
        pier("Concourse L", 2, (600, 10), 90, (385, 30, 14), Sides::Both, (5, 45, 75)),
        pier("T5 south", 3, (1270, -470), 90, (680, 50, 14), Sides::Right, (9, 40, 75)),
        pier("T5 west", 3, (1230, -130), 180, (305, 50, 14), Sides::Right, (4, 40, 75)),
    ],
    ring: None,
    halls: &[
        hall((330, 60), 420, 300, 90, 22),
        hall((1500, -330), 380, 150, 90, 18),
    ],
    tower: ((420, 300), 79),
    parking: &[row((-900, -600), 90, 4, 0, 75), row((-1500, -600), 90, 6, 0, 75)],
    terminals: &["T1", "T2", "T3", "T5"],
};

/// Hartsfield-Jackson Atlanta.
const ATL: AirportData = AirportData {
    code: "ATL",
    grid_deg: 90,
    runways: &[
        strip("08L", "26R", 90, (232, 1619), 2743, (0, 0), 46),
        strip("08R", "26L", 90, (445, 1320), 3048, (0, 0), 46),
        strip("09L", "27R", 90, (-82, -22), 3776, (0, 152), 46),
        strip("09R", "27L", 90, (-598, -344), 2743, (0, 0), 46),
        strip("10", "28", 90, (-589, -1619), 2743, (0, 0), 46),
    ],
    taxiways: &[
        &[(-1500, 1470), (2090, 1470)], &[(-1500, 1165), (2090, 1165)], &[(-1400, 1085), (850, 1085)],
        &[(-1500, 1470), (-1560, 1320), (-1500, 1165)], &[(2090, 1470), (2090, 1165)],
        &[(-2100, 100), (1960, 100)], &[(-1700, 190), (850, 190)], &[(-2100, -183), (920, -183)],
        &[(-2180, 100), (-2180, -460)], &[(-2100, 100), (-2180, 100)], &[(-2100, -183), (-2180, -183)],
        &[(-2180, -460), (774, -460)], &[(1960, 100), (1960, -183), (920, -183)],
        &[(-640, -460), (-640, -1430)], &[(-1960, -1430), (782, -1430)], &[(-1140, 1619), (-1140, 1470)],
        &[(1604, 1619), (1604, 1470)], &[(232, 1619), (232, 1470)], &[(918, 1619), (1058, 1470)],
        &[(-454, 1619), (-594, 1470)], &[(-1079, 1320), (-1079, 1470)], &[(1969, 1320), (1969, 1470)],
        &[(-1079, 1320), (-1079, 1165)], &[(1969, 1320), (1969, 1165)], &[(445, 1320), (445, 1165)],
        &[(1207, 1320), (1347, 1165)], &[(-317, 1320), (-457, 1165)], &[(445, 1320), (445, 1470)],
        &[(1207, 1320), (1347, 1470)], &[(-317, 1320), (-457, 1470)], &[(-1970, -22), (-1970, 100)],
        &[(1806, -22), (1806, 100)], &[(-82, -22), (-82, 100)], &[(862, -22), (1002, 100)],
        &[(-1026, -22), (-1166, 100)], &[(-1970, -22), (-1970, -183)], &[(1806, -22), (1806, -183)],
        &[(-82, -22), (-82, -183)], &[(862, -22), (1002, -183)], &[(-1026, -22), (-1166, -183)],
        &[(-1970, -344), (-1970, -183)], &[(774, -344), (774, -183)], &[(-598, -344), (-598, -183)],
        &[(88, -344), (228, -183)], &[(-1284, -344), (-1424, -183)], &[(-1970, -344), (-1970, -460)],
        &[(774, -344), (774, -460)], &[(-1960, -1619), (-1960, -1430)], &[(782, -1619), (782, -1430)],
        &[(-589, -1619), (-589, -1430)], &[(97, -1619), (237, -1430)], &[(-1275, -1619), (-1415, -1430)],
        &[(-1332, 190), (-1332, 1085)], &[(-1027, 190), (-1027, 1085)], &[(-705, 190), (-705, 1085)],
        &[(-383, 190), (-383, 1085)], &[(-61, 190), (-61, 1085)], &[(261, 190), (261, 1085)],
        &[(510, 190), (510, 1085)], &[(798, 190), (798, 1085)], &[(-1332, 1085), (-1332, 1165)],
        &[(-705, 1085), (-705, 1165)], &[(-61, 1085), (-61, 1165)], &[(510, 1085), (510, 1165)],
        &[(798, 1085), (798, 1165)], &[(-1600, 100), (-1600, 190)], &[(-1027, 100), (-1027, 190)],
        &[(-383, 100), (-383, 190)], &[(261, 100), (261, 190)], &[(798, 100), (798, 190)],
    ],
    piers: &[
        pier("T gates", 0, (-1476, 255), 0, (755, 30, 14), Sides::Right, (8, 65, 90)),
        pier("Concourse A", 0, (-1188, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
        pier("Concourse B", 0, (-866, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
        pier("Concourse C", 0, (-544, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
        pier("Concourse D", 0, (-222, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
        pier("Concourse E", 1, (100, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
        pier("Concourse F", 1, (654, 255), 0, (755, 30, 14), Sides::Both, (8, 65, 90)),
    ],
    ring: None,
    halls: &[
        hall((-1590, 630), 110, 300, 90, 20),
        hall((900, 630), 110, 300, 90, 24),
    ],
    tower: ((-1680, 450), 121),
    parking: &[row((-250, -600), 90, 8, 180, 75), row((-1250, -600), 90, 7, 180, 75)],
    terminals: &["Domestic", "International"],
};

/// San Francisco International.
const SFO: AirportData = AirportData {
    code: "SFO",
    grid_deg: 118,
    runways: &[
        strip("10L", "28R", 118, (-188, 353), 3618, (0, 91), 61),
        strip("10R", "28L", 118, (-113, 125), 3469, (0, 91), 61),
        strip("01L", "19R", 28, (-99, -97), 2332, (197, 0), 61),
        strip("01R", "19L", 28, (129, -19), 2640, (171, 0), 61),
    ],
    taxiways: &[
        &[(-2100, -30), (1760, -30)], &[(-430, -30), (-255, -205), (-255, -1480), (129, -1480), (129, -1339)],
        &[(-2100, -30), (-2100, 353), (-1997, 353)], &[(-1848, 125), (-2100, 125)],
        &[(-2100, 239), (1500, 239)], &[(1622, 125), (1622, -30)], &[(1760, -30), (1760, 353), (1621, 353)],
        &[(-188, 353), (-188, 239)], &[(716, 353), (857, 239)], &[(-1092, 353), (-1232, 239)],
        &[(-113, 125), (-113, -30)], &[(754, 125), (894, -30)], &[(-980, 125), (-1120, -30)],
        &[(754, 125), (894, 239)], &[(1000, 239), (1000, -30)], &[(-1300, 239), (-1300, -30)],
        &[(-99, -1263), (-255, -1263)], &[(15, -1200), (15, 1069), (-99, 1069)], &[(-255, -205), (-255, -30)],
        &[(-99, 486), (15, 486)], &[(129, 1301), (285, 1301), (285, -30)], &[(15, -900), (-255, -900)],
        &[(15, -450), (-255, -450)], &[(-99, -97), (-255, -97)], &[(-99, -680), (-255, -820)],
        &[(129, -19), (15, -19)], &[(129, 641), (15, 781)], &[(129, -679), (15, -819)],
        &[(-1730, -150), (-430, -150), (-430, -30)], &[(-1730, -150), (-1730, -30)],
        &[(-1000, -150), (-1000, -30)], &[(-1730, -150), (-1730, -430), (-985, -430)],
        &[(-1169, -450), (-1827, -689)], &[(-1107, -721), (-1732, -949)], &[(-1827, -689), (-1732, -949)],
        &[(-1169, -450), (-1080, -430)], &[(-570, -740), (-570, -1400)],
        &[(-255, -1400), (-920, -1400), (-920, -860)],
    ],
    piers: &[
        pier("G gates", 0, (-1150, -590), 278, (535, 40, 14), Sides::Both, (7, 45, 75)),
        pier("F gates", 1, (-960, -290), 298, (535, 30, 14), Sides::Both, (7, 45, 75)),
        pier("E gates", 1, (-860, -330), 118, (380, 60, 14), Sides::Left, (5, 40, 75)),
        pier("C and D gates", 2, (-430, -290), 208, (380, 60, 14), Sides::Left, (5, 40, 75)),
        pier("B gates", 3, (-420, -760), 208, (455, 40, 14), Sides::Both, (6, 40, 75)),
        pier("A gates", 0, (-760, -880), 208, (455, 40, 14), Sides::Both, (6, 40, 75)),
    ],
    ring: None,
    halls: &[
        hall((-700, -560), 330, 260, 118, 22),
        hall((-980, -640), 170, 200, 118, 24),
    ],
    tower: ((-560, -450), 67),
    parking: &[row((-2080, -140), 118, 4, 208, 75)],
    terminals: &["International", "T3", "T2", "T1"],
};

/// Every airport, in the order of the presets.
pub const LAYOUTS: [&AirportData; 10] = [&LHR, &LGW, &LCY, &CDG, &DXB, &HKG, &JFK, &ORD, &ATL, &SFO];
```

## Appendix C. `operations.rs`: how each airport runs

```rust file=operations.rs
//! How each airport is run: its runway plans, wind, traffic and words.
use airport::command::RunwayMode::{self, Landings as L, Mixed as M, TakeOffs as T};

/// Runway ends in use at the same time, and what each is for.
pub type Plan = &'static [(&'static str, RunwayMode)];

/// What makes one airport run as it does.
#[derive(Clone, Copy, Debug)]
pub struct Operations {
    /// Three-letter code.
    pub code: &'static str,
    /// What people call it.
    pub name: &'static str,
    /// Where it is.
    pub place: &'static str,
    /// One line on what makes it different.
    pub note: &'static str,
    /// Runway plans, the preferred first.
    pub plans: &'static [Plan],
    /// How often the wind settles from each direction: weight, degrees, knots. The first is where it starts.
    pub winds: &'static [(u64, u16, u16)],
    /// Arrivals on a normal day.
    pub arrivals_a_day: u32,
    /// Each hour's share of the arrivals, from 06:00.
    pub profile: &'static [u32; 24],
    /// Aircraft types and their weights.
    pub types: &'static [(&'static str, u32)],
    /// Airline designators and their weights.
    pub airlines: &'static [(&'static str, u32)],
    /// Least minutes at the gate.
    pub turnaround_min: u64,
    /// Whether close parallels may land in a stagger when pilots can see far.
    pub staggered: bool,
    /// Types cleared to use a runway shorter than they usually need.
    pub short_field: &'static [&'static str],
    /// Weights of mayday, pan-pan, incident, thunderstorm, fog and wind shift.
    pub surprises: [u64; 6],
}

const EVEN: [u32; 24] = [6, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 7, 6, 4, 2, 0, 0, 0, 0, 1, 4];
const AMERICAN: [u32; 24] = [4, 6, 8, 8, 8, 8, 8, 8, 8, 9, 9, 9, 9, 8, 8, 6, 4, 2, 1, 1, 0, 0, 1, 2];
const NIGHT_HUB: [u32; 24] = [8, 6, 5, 5, 5, 7, 8, 8, 5, 4, 5, 6, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8];
const COMMUTER: [u32; 24] = [8, 12, 10, 7, 6, 6, 6, 6, 6, 8, 10, 12, 12, 9, 6, 3, 0, 0, 0, 0, 0, 0, 0, 0];

const AMERICAN_HUB: &[(&str, u32)] =
    &[("E190", 34), ("B738", 28), ("A320", 18), ("A321", 14), ("B763", 2), ("B788", 2), ("A333", 1), ("B77W", 1)];

/// Every airport, in the order of the presets.
pub const OPERATIONS: [Operations; 10] = [
    Operations {
        code: "LHR",
        name: "Heathrow",
        place: "London, United Kingdom",
        note: "Two runways, always full: one lands, the other takes off",
        plans: &[&[("27R", L), ("27L", T)], &[("09L", L), ("09R", T)]],
        winds: &[(70, 240, 9), (30, 70, 8)],
        arrivals_a_day: 657,
        profile: &EVEN,
        types: &[("A320", 46), ("B788", 13), ("A321", 12), ("B77W", 10), ("A359", 9), ("A333", 5), ("A388", 2), ("B738", 2), ("E190", 1)],
        airlines: &[("BAW", 50), ("VIR", 6), ("EIN", 5), ("DLH", 5), ("AAL", 4), ("UAL", 4), ("SAS", 3), ("KLM", 3), ("SWR", 3), ("IBE", 3), ("AFR", 2), ("DAL", 2), ("QTR", 2), ("UAE", 2), ("AIC", 2)],
        turnaround_min: 60,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "LGW",
        name: "Gatwick",
        place: "London, United Kingdom",
        note: "One runway for everything, and one of the busiest anywhere",
        plans: &[&[("26L", M)], &[("08R", M)], &[("26R", M)], &[("08L", M)]],
        winds: &[(72, 240, 8), (28, 70, 8)],
        arrivals_a_day: 355,
        profile: &EVEN,
        types: &[("A320", 58), ("A321", 14), ("B738", 14), ("B788", 8), ("AT76", 2), ("B77W", 2), ("A359", 1), ("E190", 1)],
        airlines: &[("EZY", 48), ("BAW", 14), ("VLG", 8), ("TOM", 8), ("WUK", 5), ("NOZ", 4), ("RYR", 4), ("EIN", 2), ("TAP", 2), ("UAE", 2)],
        turnaround_min: 50,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "LCY",
        name: "London City",
        place: "London, United Kingdom",
        note: "A short runway between two docks, for small jets only",
        plans: &[&[("27", M)], &[("09", M)]],
        winds: &[(70, 240, 9), (30, 80, 8)],
        arrivals_a_day: 85,
        profile: &COMMUTER,
        types: &[("E190", 92), ("AT76", 4), ("DH8D", 4)],
        airlines: &[("CFE", 78), ("KLM", 7), ("LGL", 5), ("SWR", 4), ("DLH", 3), ("ITY", 3)],
        turnaround_min: 40,
        staggered: false,
        short_field: &["E190"],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "CDG",
        name: "Charles de Gaulle",
        place: "Paris, France",
        note: "Two pairs of runways: the outer ones land, the inner ones take off",
        plans: &[&[("26L", L), ("26R", T), ("27R", L), ("27L", T)], &[("08R", L), ("08L", T), ("09L", L), ("09R", T)]],
        winds: &[(60, 240, 9), (40, 50, 8)],
        arrivals_a_day: 657,
        profile: &EVEN,
        types: &[("A320", 48), ("E190", 12), ("A321", 10), ("B738", 8), ("B77W", 8), ("A359", 6), ("B788", 5), ("A333", 3)],
        airlines: &[("AFR", 54), ("EJU", 9), ("FDX", 5), ("DAL", 4), ("DLH", 3), ("VLG", 3), ("BAW", 2), ("KLM", 2), ("SAS", 2), ("UAE", 2), ("QTR", 1), ("AIC", 1)],
        turnaround_min: 60,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    },
    Operations {
        code: "DXB",
        name: "Dubai International",
        place: "Dubai, United Arab Emirates",
        note: "Big jets from all over the world, right through the night",
        plans: &[&[("30L", L), ("30R", T)], &[("12L", L), ("12R", T)]],
        winds: &[(65, 310, 9), (35, 120, 7)],
        arrivals_a_day: 623,
        profile: &NIGHT_HUB,
        types: &[("B738", 36), ("B77W", 30), ("A388", 13), ("A320", 8), ("A321", 4), ("A359", 4), ("A333", 3), ("B788", 2)],
        airlines: &[("UAE", 50), ("FDB", 32), ("IGO", 4), ("AIC", 3), ("SVA", 2), ("PIA", 2), ("GFA", 2), ("BAW", 1), ("QTR", 1), ("AXB", 3)],
        turnaround_min: 70,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 1, 3],
    },
    Operations {
        code: "HKG",
        name: "Hong Kong International",
        place: "Hong Kong",
        note: "Three long runways on an island made for them",
        plans: &[&[("07L", L), ("07C", T), ("07R", M)], &[("25R", L), ("25C", T), ("25L", M)]],
        winds: &[(70, 80, 10), (30, 250, 8)],
        arrivals_a_day: 541,
        profile: &EVEN,
        types: &[("A333", 22), ("A321", 20), ("A359", 16), ("B77W", 16), ("A320", 14), ("B738", 6), ("B788", 6)],
        airlines: &[("CPA", 38), ("HKE", 14), ("CRK", 8), ("CCA", 4), ("CAL", 4), ("EVA", 4), ("CES", 4), ("CSN", 3), ("SIA", 3), ("HGB", 3), ("FDX", 3), ("UPS", 3), ("UAE", 2)],
        turnaround_min: 70,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 2],
    },
    Operations {
        code: "JFK",
        name: "John F. Kennedy",
        place: "New York, United States",
        note: "Two pairs of runways that cross, so the wind changes everything",
        plans: &[
            &[("31R", L), ("31L", M)],
            &[("22L", L), ("22R", M), ("31L", T)],
            &[("22L", L), ("22R", M)],
            &[("04R", L), ("04L", M), ("31L", T)],
            &[("04R", L), ("04L", M)],
            &[("13L", L), ("22L", L), ("13R", T)],
            &[("13L", L), ("13R", M)],
        ],
        winds: &[(35, 310, 12), (35, 200, 11), (20, 40, 11), (10, 140, 9)],
        arrivals_a_day: 636,
        profile: &AMERICAN,
        types: &[("A320", 24), ("A321", 22), ("E190", 20), ("B738", 10), ("B763", 5), ("B788", 5), ("A333", 5), ("B77W", 5), ("A359", 3), ("A388", 1)],
        airlines: &[("JBU", 32), ("DAL", 30), ("AAL", 12), ("EDV", 10), ("RPA", 6), ("BAW", 3), ("VIR", 2), ("AFR", 2), ("UAE", 1), ("DLH", 1), ("KAL", 1)],
        turnaround_min: 55,
        staggered: true,
        short_field: &[],
        surprises: [3, 3, 2, 2, 1, 3],
    },
    Operations {
        code: "ORD",
        name: "O'Hare",
        place: "Chicago, United States",
        note: "Eight runways, six in use at once, and more flights than anywhere",
        plans: &[
            &[("27R", L), ("27C", L), ("28C", L), ("27L", T), ("28R", T), ("22L", T)],
            &[("09L", L), ("09C", L), ("10C", L), ("09R", T), ("10L", T), ("04R", T)],
        ],
        winds: &[(58, 260, 10), (37, 80, 10), (3, 190, 14), (2, 360, 14)],
        arrivals_a_day: 1_174,
        profile: &AMERICAN,
        types: AMERICAN_HUB,
        airlines: &[("UAL", 34), ("SKW", 22), ("AAL", 22), ("ENY", 10), ("GJS", 4), ("DAL", 3), ("FFT", 2), ("JBU", 1), ("BAW", 1), ("DLH", 1)],
        turnaround_min: 45,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 2],
    },
    Operations {
        code: "ATL",
        name: "Hartsfield-Jackson",
        place: "Atlanta, United States",
        note: "More passengers than anywhere, on five parallel runways",
        plans: &[
            &[("26R", L), ("27L", L), ("28", M), ("26L", T), ("27R", T)],
            &[("08L", L), ("09R", L), ("10", M), ("08R", T), ("09L", T)],
        ],
        winds: &[(65, 290, 8), (35, 90, 8)],
        arrivals_a_day: 1_106,
        profile: &AMERICAN,
        types: AMERICAN_HUB,
        airlines: &[("DAL", 64), ("EDV", 14), ("SWA", 8), ("SKW", 4), ("FFT", 4), ("AAL", 3), ("UAL", 2), ("AFR", 1), ("KLM", 1)],
        turnaround_min: 45,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 3, 1, 1],
    },
    Operations {
        code: "SFO",
        name: "San Francisco International",
        place: "San Francisco, United States",
        note: "Two close pairs that cross in the middle, and fog off the bay",
        plans: &[
            &[("28R", L), ("28L", L), ("01L", T), ("01R", T)],
            &[("19R", L), ("19L", L), ("10L", T), ("10R", T)],
            &[("28R", M), ("28L", M)],
        ],
        winds: &[(90, 280, 14), (10, 160, 14)],
        arrivals_a_day: 570,
        profile: &AMERICAN,
        types: &[("A320", 24), ("A321", 22), ("E190", 20), ("B738", 14), ("B788", 6), ("B77W", 5), ("A359", 4), ("B763", 2), ("A333", 2), ("A388", 1)],
        airlines: &[("UAL", 46), ("SKW", 16), ("ASA", 10), ("SWA", 7), ("DAL", 7), ("AAL", 6), ("JBU", 3), ("BAW", 1), ("SIA", 1), ("CPA", 1), ("ANA", 1), ("KAL", 1)],
        turnaround_min: 50,
        staggered: true,
        short_field: &[],
        surprises: [3, 3, 2, 1, 4, 1],
    },
];
```

## Appendix D. `surroundings.rs`: what is round each airport

Shapes that reach the edge of the map run well beyond it on purpose, so that no edge shows.

```rust file=surroundings.rs
//! What is round each airport, in metres on its own grid. Drawn from OpenStreetMap, © its contributors.
use super::{Area, Ground, Line, Surroundings};

/// London Heathrow.
const LHR: Surroundings = Surroundings {
    ground: Ground::Fields,
    fence: &[(2090, -840), (1900, -970), (1480, -1010), (1110, -1400), (840, -1550), (590, -1430),
        (480, -1160), (160, -1000), (-870, -970), (-1180, -840), (-1970, -840), (-1920, -390), (-1990, -180),
        (-1980, 280), (-2020, 450), (-2150, 580), (-2150, 840), (2150, 840), (2150, 580), (1820, 370),
        (1720, 120), (1750, -280), (2090, -580)],
    areas: &[
        (Area::Water, &[(-3130, -1520), (-2360, -1580), (-2380, -2310), (-2440, -2950), (-3330, -2950),
            (-3310, -2140)]),
        (Area::Water, &[(-2230, -1660), (-1590, -1660), (-1510, -1980), (-1360, -2730), (-1590, -2950),
            (-2340, -2950)]),
        (Area::Water, &[(-5620, 0), (-4370, 0), (-3920, -70), (-3750, -400), (-3770, -900), (-4040, -1650),
            (-4200, -2310), (-5620, -2390)]),
        (Area::Houses, &[(-1300, 2090), (-720, 2090), (-680, 1760), (-800, 1470), (-1260, 1590)]),
        (Area::Houses, &[(150, 2500), (530, 2500), (610, 1960), (240, 1920)]),
        (Area::Houses, &[(1440, 2340), (2190, 2420), (2270, 1670), (2100, 1220), (1650, 1260), (1440, 1760)]),
        (Area::Houses, &[(2940, 1510), (4560, 2010), (6420, 2010), (6420, -570), (3930, -570), (3600, 260),
            (3100, 1090)]),
        (Area::Houses, &[(-5620, 1510), (-3870, 1470), (-3460, 680), (-3540, 260), (-4040, 220), (-5620, 350)]),
        (Area::Houses, &[(-3040, -820), (-2500, -820), (-2500, -1230), (-2960, -1230)]),
        (Area::Houses, &[(-1460, -1690), (-470, -1730), (110, -2060), (280, -2950), (280, -4470),
            (-1300, -4470), (-1380, -2310)]),
        (Area::Houses, &[(1610, -1730), (2850, -1810), (4560, -1900), (6420, -1900), (6420, -4470),
            (780, -4470), (1030, -2640)]),
        (Area::Works, &[(-1220, 1410), (1610, 1340), (1610, 1010), (-1220, 1010)]),
        (Area::Works, &[(-3210, 2500), (-2300, 2500), (-2420, 1760), (-3040, 1920)]),
        (Area::Works, &[(3100, -650), (4100, -730), (4020, -1560), (3100, -1480)]),
        (Area::Woods, &[(-2300, 2500), (-1300, 2500), (-1380, 1670), (-2130, 1340), (-2380, 1510)]),
        (Area::Woods, &[(2270, 2500), (3430, 2500), (3270, 1760), (2520, 1670)]),
    ],
    lines: &[
        (Line::Motorway, &[(-1800, 3170), (-2460, 1920), (-2960, 1090), (-3210, 100), (-3380, -570),
            (-3660, -1320), (-4000, -2310), (-4540, -3640)]),
        (Line::Motorway, &[(-5620, 2750), (-2710, 2630), (690, 2690), (2190, 2520), (3350, 2380), (6420, 1590)]),
        (Line::Motorway, &[(610, 2670), (590, 1220)]),
        (Line::Road, &[(-5620, 2090), (-4370, 1800), (-2960, 1420), (-880, 1220), (610, 1090), (2690, 1080),
            (4560, 600), (6420, 100)]),
        (Line::Road, &[(6420, 840), (4560, 220), (2940, -360), (1610, -1150), (1360, -1730), (940, -2480),
            (280, -2730), (-1880, -3470)]),
        (Line::Road, &[(-2200, 1420), (-2380, 680), (-2200, -900), (-2380, -1980), (-2710, -3640)]),
        (Line::Railway, &[(2100, -2950), (3930, -2480), (6420, -1900)]),
    ],
    names: &[("Harmondsworth", (-1010, 1840)), ("Sipson", (360, 2210)), ("Harlington", (1820, 1920)),
        ("Stanwell", (-800, -2310)), ("Bedfont", (2190, -2230)), ("King George VI Reservoir", (-2840, -2310)),
        ("M25", (-3290, -240)), ("M4", (1440, 2630))],
    far: &[("Central London", 80, 23), ("Windsor", 279, 10)],
};

/// London Gatwick.
const LGW: Surroundings = Surroundings {
    ground: Ground::Fields,
    fence: &[(-1850, -150), (-1840, 430), (-880, 440), (-580, 590), (-10, 600), (160, 760), (230, 1060),
        (610, 1080), (930, 1520), (1250, 1510), (1360, 1290), (1690, 1190), (1820, 1000), (2070, 840),
        (2070, 280), (1890, 70), (1860, -150)],
    areas: &[
        (Area::Houses, &[(1390, 2570), (2180, 2660), (2720, 3230), (4030, 2950), (3520, 1350), (2960, 740),
            (2310, 880), (2170, 1420), (1580, 1890)]),
        (Area::Houses, &[(-2490, 1640), (-1910, 1520), (-1930, 1050), (-2260, 1080), (-2460, 1340)]),
        (Area::Houses, &[(350, 2110), (800, 2010), (790, 1760), (340, 1850)]),
        (Area::Works, &[(0, -1320), (1490, -960), (1730, -1180), (1450, -2490), (0, -2350)]),
        (Area::Houses, &[(-1430, -1450), (-150, -1460), (-30, -2490), (-260, -3580), (-2390, -3120)]),
        (Area::Houses, &[(1910, -1390), (2930, -1430), (2760, -2250), (1820, -2220)]),
        (Area::Houses, &[(4240, -1710), (5140, -1900), (5000, -2560), (4180, -2380)]),
        (Area::Woods, &[(-4760, 1820), (-3460, 1460), (-3520, 790), (-4950, 920)]),
        (Area::Woods, &[(-3240, 2530), (-2920, 2420), (-2920, 2030), (-3260, 2020)]),
        (Area::Woods, &[(2200, -420), (2930, -240), (2990, -760), (2570, -1100), (2100, -920)]),
        (Area::Woods, &[(3150, 400), (3560, 310), (3480, -270), (3090, -270)]),
        (Area::Woods, &[(-2740, 3280), (-2290, 3350), (-2150, 2810), (-2630, 2570)]),
        (Area::Woods, &[(-3170, -1160), (-2720, -1090), (-2750, -1600), (-3170, -1590)]),
        (Area::Woods, &[(3000, -1110), (3330, -1180), (3060, -1800), (2900, -1600)]),
        (Area::Woods, &[(-1210, 2440), (-600, 2480), (-520, 2040), (-1130, 1990)]),
        (Area::Woods, &[(-4020, 40), (-3500, 100), (-3460, -500), (-3980, -560)]),
        (Area::Woods, &[(4360, 1260), (4960, 1300), (4920, 710), (4290, 760)]),
        (Area::Woods, &[(-1600, -640), (-1160, -560), (-1080, -1010), (-1530, -1080)]),
    ],
    lines: &[
        (Line::Motorway, &[(5490, 2980), (4520, 1220), (3970, 310), (3640, -730), (3150, -1820), (2870, -2450),
            (2360, -4130)]),
        (Line::Motorway, &[(3950, 360), (3200, 650), (2050, 870)]),
        (Line::Road, &[(510, 2280), (1180, 1970), (1510, 1560), (2020, 900), (2120, 360), (1900, -360),
            (1570, -590), (390, -510), (40, -1160), (-160, -1800), (-590, -3510)]),
        (Line::Road, &[(500, 4040), (510, 2280)]),
        (Line::Road, &[(-2340, 1140), (-1770, 590), (-1880, -150), (-1460, -350), (-260, -330), (390, -510)]),
        (Line::Railway, &[(2850, 3880), (2180, 610), (1800, -1020), (1190, -3880)]),
        (Line::River, &[(-1000, 380), (-590, 510), (-390, 1070), (320, 1560), (880, 1780), (1380, 1760),
            (1060, 2640), (990, 3940)]),
    ],
    names: &[("Horley", (2850, 1830)), ("Charlwood", (-2250, 1340)), ("Crawley", (590, -1960)),
        ("Lowfield Heath", (550, -370)), ("M23", (4050, 640)), ("Brighton Main Line", (1700, -1510))],
    far: &[("Central London", 6, 40), ("Brighton", 175, 37)],
};

/// London City.
const LCY: Surroundings = Surroundings {
    ground: Ground::City,
    fence: &[(-920, -200), (-810, 60), (810, 60), (730, -300), (50, -300), (-470, -400)],
    areas: &[
        (Area::Water, &[(-3740, -660), (-2280, -670), (-1820, -770), (-1240, -720), (-540, -660), (-120, -720),
            (220, -830), (390, -880), (800, -800), (1170, -650), (1360, -430), (1550, -90), (1660, 200),
            (1810, 590), (1950, 970), (2090, 1220), (2780, 1880), (3630, 1430), (2640, 550), (2160, -180),
            (1870, -620), (1640, -880), (1310, -1060), (660, -1200), (70, -1210), (-590, -1200),
            (-1210, -1230), (-1710, -1200), (-2260, -1120), (-3710, -1120)]),
        (Area::Water, &[(-1030, 200), (1050, 210), (1160, 180), (1080, -280), (-200, -230), (-210, -160),
            (-940, -160)]),
        (Area::Water, &[(-3570, 120), (-1100, 200), (-1080, -20), (-3550, -150)]),
        (Area::Woods, &[(-590, 750), (10, 820), (-10, 460), (-550, 460)]),
        (Area::Woods, &[(-1480, -540), (-1310, -530), (-1280, -690), (-1470, -720)]),
        (Area::Woods, &[(1190, 1300), (1820, 1250), (1800, 750), (1570, 320), (1410, 320), (1260, 720)]),
        (Area::Works, &[(-2060, 280), (-1340, 320), (-1330, 210), (-2060, 180)]),
        (Area::Works, &[(-630, -410), (-90, -470), (-80, -660), (-620, -640)]),
    ],
    lines: &[
        (Line::Road, &[(-1590, 400), (-1090, 390), (-550, 390), (-10, 390), (570, 390), (990, 400),
            (1100, 220), (1120, -110), (1050, -410), (620, -560), (370, -550), (-300, -440), (-890, -220),
            (-1060, -140), (-1070, 390)]),
        (Line::Road, &[(1100, 1800), (1040, 1000), (1050, 400)]),
        (Line::Railway, &[(-3580, 320), (-1590, 410), (-1080, 250), (-670, 330), (-90, 420), (570, 400),
            (1120, 340), (1110, 760), (790, 1050), (370, 1040)]),
        (Line::Railway, &[(-3540, -420), (-2300, -380), (-1670, -430), (-1180, -360), (-930, -210),
            (-520, -210), (-140, -300), (530, -330), (1030, -450)]),
    ],
    names: &[("Royal Albert Dock", (170, 200)), ("Royal Victoria Dock", (-1820, 60)),
        ("King George V Dock", (770, -250)), ("River Thames", (-480, -920)), ("Thames Barrier", (-1210, -960)),
        ("Silvertown", (-1130, -500)), ("North Woolwich", (640, -510)), ("Beckton", (240, 1210))],
    far: &[("Canary Wharf", 271, 5), ("City of London", 276, 10)],
};

/// Paris Charles de Gaulle.
const CDG: Surroundings = Surroundings {
    ground: Ground::Fields,
    fence: &[(3710, -1620), (3350, -1730), (3030, -2030), (-70, -2030), (-370, -1780), (-1040, -1660),
        (-1070, -1310), (-900, -1080), (-820, -680), (-900, -280), (-1060, -60), (-1310, 140), (-1630, 230),
        (-1990, 710), (-2250, 920), (-2640, 1060), (-3690, 1260), (-3710, 1610), (-3030, 1760), (-2730, 2010),
        (370, 2010), (690, 1710), (1020, 1640), (1250, 1340), (1530, 1150), (1620, 520), (1780, 300),
        (2070, 80), (2460, 10), (2670, -230), (2750, -730), (2910, -950), (3180, -1160), (3670, -1260)],
    areas: &[
        (Area::Water, &[(3980, -1200), (3820, -2240), (3630, -2230), (3710, -1440)]),
        (Area::Water, &[(-1920, -2440), (-1520, -2410), (-1520, -2740), (-1900, -2750)]),
        (Area::Houses, &[(-3880, -210), (-2960, -250), (-2910, -690), (-3290, -1010), (-3870, -600)]),
        (Area::Houses, &[(1840, 870), (2670, 880), (2890, 340), (2150, 400)]),
        (Area::Houses, &[(-750, -3070), (660, -3110), (530, -4500), (-860, -4380)]),
        (Area::Houses, &[(3390, -3000), (4500, -2830), (6020, -2960), (5850, -4970), (3230, -4740)]),
        (Area::Houses, &[(-330, 2640), (280, 2630), (260, 2350), (-310, 2380)]),
        (Area::Houses, &[(1390, 2750), (1870, 2710), (1880, 2320), (1390, 2310)]),
        (Area::Works, &[(-2990, -590), (-2200, -620), (-2240, -2060), (-2000, -2350), (-3040, -2700),
            (-3080, -1640)]),
        (Area::Works, &[(-3990, -2000), (-3370, -1960), (-3370, -2990), (-4420, -2900)]),
        (Area::Works, &[(1840, 1350), (2650, 1630), (2860, 1000), (2060, 940)]),
        (Area::Woods, &[(2950, 2050), (3090, 1680), (2900, 1520), (2770, 1800)]),
        (Area::Woods, &[(3440, 600), (3690, 490), (3390, 80), (3220, 180)]),
        (Area::Woods, &[(-760, -2280), (-380, -2400), (-760, -3220), (-1200, -3180)]),
        (Area::Woods, &[(-4700, -90), (-4180, -230), (-4160, -930), (-4780, -960)]),
    ],
    lines: &[
        (Line::Motorway, &[(-880, 3960), (-1520, 2170), (-2090, 640), (-2540, -460), (-3240, -1450),
            (-3920, -2270), (-4590, -2880), (-5540, -3710)]),
        (Line::Motorway, &[(-6190, 2930), (-4470, 2520), (-3610, 2310), (-1600, 2180), (-550, 2220),
            (950, 2240), (1540, 1990), (1690, 1190), (1850, 520), (2620, 230), (3720, -220), (4660, -910),
            (6110, -1920)]),
        (Line::Road, &[(6180, -1130), (4560, -2090), (3320, -2730), (2170, -3850)]),
        (Line::Road, &[(-3170, -2680), (-2040, -2870), (-1370, -2140), (30, -2260), (1270, -2110),
            (2570, -2310), (3880, -2340), (4560, -2090)]),
        (Line::Railway, &[(890, 3810), (640, 760), (590, -1000), (810, -2330), (1330, -3400), (1770, -4430)]),
        (Line::Railway, &[(610, -80), (-750, -90), (-1810, -210), (-2710, -440), (-3150, -1460),
            (-3300, -4170)]),
    ],
    names: &[("Roissy-en-France", (-3420, -470)), ("Le Mesnil-Amelot", (2300, 630)),
        ("Tremblay-en-France", (-80, -3480)), ("Mitry-Mory", (4050, -3400)), ("A1", (-3540, -1860)),
        ("TGV line", (1110, -2970))],
    far: &[("Paris", 223, 23), ("Disneyland Paris", 134, 22)],
};

/// Dubai International.
const DXB: Surroundings = Surroundings {
    ground: Ground::Sand,
    fence: &[(-3550, -500), (-3390, 320), (-3210, 460), (-2240, 500), (-1840, 840), (-1290, 840), (-1000, 520),
        (-740, 460), (1180, 460), (1600, 120), (3020, 80), (3090, 0), (3070, -440), (2680, -500), (2500, -660),
        (1390, -660), (1130, -720), (880, -1020), (40, -1020), (-190, -1080), (-370, -1220), (-1040, -1220),
        (-1390, -1120), (-1710, -1220), (-1970, -1220), (-2170, -1080), (-2400, -1020), (-3460, -1020)],
    areas: &[
        (Area::City, &[(-2030, 1020), (-2480, 2230), (3100, 5580), (5740, 1190), (3110, 590), (1640, 410),
            (1040, 1180), (70, 1260), (-930, 1290)]),
        (Area::City, &[(-5320, -2640), (-3250, -1400), (-2450, -1450), (-1840, -1400), (-1150, -1510),
            (-450, -1370), (140, -1190), (1060, -1090), (1530, -1160), (2920, -1140), (3420, -1960),
            (-1750, -5070), (-1750, -3430), (-2360, -3120), (-4760, -3570)]),
        (Area::Water, &[(-4640, -3780), (-2500, -3340), (-1830, -3480), (-1750, -5070), (-3300, -6000)]),
        (Area::Woods, &[(-3470, -2800), (-2530, -2300), (-2110, -2830), (-2160, -3210), (-3130, -3360)]),
    ],
    lines: &[
        (Line::Motorway, &[(-5880, -1710), (-3310, -1300), (-2480, -1400), (-1890, -1320), (-1190, -1430),
            (-500, -1300), (90, -1110), (1020, -1020), (1480, -1090), (2280, -1010), (3500, -930)]),
        (Line::Motorway, &[(-3870, -1070), (-2940, -1920), (-2460, -2480), (-1960, -2730), (-1630, -2820),
            (-870, -2900), (130, -3170)]),
        (Line::Road, &[(-2060, 1070), (-930, 1290), (70, 1260), (960, 1200), (1590, 1080), (2200, 890),
            (2890, 960), (5310, 1910)]),
        (Line::Road, &[(-990, 1860), (90, 1940), (940, 1930), (1730, 2010), (5000, 2430)]),
        (Line::Road, &[(840, 3730), (920, 1950), (880, 1500), (1090, 1000), (1580, 300), (3110, 590)]),
        (Line::Railway, &[(-4910, -3310), (-2940, -1920), (-2380, -1440), (-1950, -1220), (-1110, -1100),
            (-430, -1180), (540, -1160), (1350, -1100), (2780, -910)]),
        (Line::Railway, &[(-1290, 1890), (60, 1990), (960, 1900), (4930, 2530)]),
    ],
    names: &[("Al Garhoud", (-1290, -1980)), ("Al Qusais", (810, 2380)), ("Al Twar", (1990, 1120)),
        ("Dubai Creek", (-2320, -3650))],
    far: &[("Burj Khalifa", 238, 11), ("Sharjah", 26, 12)],
};

/// Hong Kong International.
const HKG: Surroundings = Surroundings {
    ground: Ground::Sea,
    fence: &[(-2350, 1720), (1570, 1720), (1590, 300), (1710, 220), (2680, 190), (2700, -180), (2870, -280),
        (2890, -480), (2990, -580), (2980, -1110), (2700, -1140), (2420, -1320), (2360, -1720), (-1560, -1720),
        (-1570, -1380), (-1370, -1240), (-220, -1210), (-170, -1110), (-210, -470), (-330, -390),
        (-1040, -390), (-1250, -240), (-1220, 210), (-800, 220), (-680, 300), (-700, 1290), (-800, 1340),
        (-2320, 1340)],
    areas: &[
        (Area::Land, &[(-2720, 1760), (-2650, 1220), (-400, 1200), (-360, 660), (-550, 360), (-1740, 200),
            (-1860, -150), (-1220, -440), (-1240, -990), (-1990, -1580), (-1720, -1890), (-200, -2200),
            (1080, -3030), (1860, -3040), (2320, -2480), (2870, -2010), (3180, -1470), (4110, -1420),
            (4110, -480), (3580, -300), (3010, 290), (2120, 1310), (1980, 1760), (1660, 1870)]),
        (Area::Land, &[(4400, -580), (5600, -890), (5430, -1850), (4860, -1920), (4020, -1300)]),
        (Area::Land, &[(-2250, -2860), (-1430, -2360), (170, -2650), (790, -3120), (960, -3960), (1420, -4320),
            (1750, -4110), (1720, -3440), (2540, -3340), (3640, -3190), (4480, -2630), (5360, -2740),
            (5350, -3520), (6540, -3670), (11730, -4670), (9400, -11440), (-6920, -5820), (-2990, -3480)]),
        (Area::Hills, &[(-1980, -2820), (50, -3000), (570, -3570), (780, -4290), (-390, -8060), (-6340, -6020),
            (-2750, -3560)]),
        (Area::Hills, &[(4050, -4250), (6380, -4130), (11530, -5260), (9400, -11440), (1240, -8630),
            (2950, -5170)]),
        (Area::City, &[(1770, -3490), (2520, -3390), (3670, -3460), (4210, -3780), (3200, -4080),
            (2610, -4660), (1790, -4770), (1380, -4240)]),
        (Area::Works, &[(4580, -2730), (5260, -2840), (5190, -3400), (4410, -3390)]),
        (Area::Hills, &[(6460, 80), (6800, -40), (6510, -720), (6220, -430)]),
        (Area::Hills, &[(-820, 4340), (-410, 4010), (-510, 3320), (-750, 3400), (-700, 3910)]),
    ],
    lines: &[
        (Line::Motorway, &[(-11180, 740), (-6780, -1620), (-5500, -2460), (-2630, -2080), (-460, -2200),
            (1660, -3230), (2260, -2460), (3070, -1430), (3750, -1340), (4360, -1090)]),
        (Line::Motorway, &[(2180, -2690), (2650, -3770), (3630, -3970), (4800, -3590), (6580, -3550),
            (11810, -4440)]),
        (Line::Motorway, &[(6850, 4440), (5910, 200), (5630, -1010), (5060, -1330)]),
        (Line::Railway, &[(3130, -670), (2890, -1760), (2170, -2820), (2480, -3510), (3690, -3800),
            (5580, -3600), (11750, -4620)]),
    ],
    names: &[("Tung Chung", (2420, -4080)), ("Lantau Island", (-740, -3770)), ("Lantau Island", (4910, -4800)),
        ("Zhuhai–Macao Bridge", (-6140, -2040)), ("Pearl River Delta", (-3360, 3390))],
    far: &[("Central, Hong Kong", 98, 25), ("Macau", 252, 40)],
};

/// New York John F. Kennedy.
const JFK: Surroundings = Surroundings {
    ground: Ground::City,
    fence: &[(1160, -1890), (900, -1890), (810, -1710), (810, -790), (730, -670), (-2920, -660), (-2920, -400),
        (-2750, -330), (-2350, -320), (-2220, -140), (-1580, -160), (-1340, -70), (-1380, 140), (-1570, 290),
        (-1550, 590), (-1470, 860), (-1130, 1190), (-1210, 1310), (-1550, 1390), (-1550, 1650), (730, 1660),
        (800, 1730), (810, 2010), (900, 2190), (1160, 2190), (1210, 1680), (1560, 1650), (1680, 1730),
        (1690, 1890), (1810, 2060), (2070, 2060), (2070, -900), (1810, -900), (1620, -670), (1190, -710)],
    areas: &[
        (Area::Water, &[(-8460, -4850), (-4620, -2420), (-4020, -1730), (-3020, -1040), (-3060, -780),
            (-890, -770), (710, -870), (880, -1830), (2180, -1160), (2040, -430), (2600, 500), (3030, 1350),
            (3100, 1750), (2400, 2210), (2420, 2460), (2910, 2340), (3330, 1880), (3270, 1260), (3260, 780),
            (2810, 160), (2500, -500), (2460, -1230), (2250, -2070), (4180, -5270), (-4920, -10740)]),
        (Area::Water, &[(-3940, 230), (-3740, 290), (-3090, -790), (-3060, -1070), (-3230, -990)]),
        (Area::Marsh, &[(-3320, -2110), (-2660, -1950), (-1540, -2930), (-590, -4210), (20, -5420),
            (-760, -5880), (-2270, -4550), (-2240, -3820), (-2910, -2810)]),
        (Area::Marsh, &[(360, -2260), (730, -1890), (1600, -1750), (2030, -2080), (1670, -2860), (800, -3180),
            (400, -2710)]),
        (Area::Marsh, &[(-530, -2440), (-330, -2080), (-100, -2070), (50, -2920), (-320, -2790)]),
        (Area::Marsh, &[(1040, 2700), (1750, 3290), (2440, 2530), (2230, 2290), (1450, 2410)]),
        (Area::Marsh, &[(2530, 3170), (3290, 3280), (3920, 2240), (4140, 1080), (3750, 1430), (3000, 2390)]),
        (Area::Marsh, &[(-8780, -4330), (-4230, -1480), (-4090, -1720), (-8570, -4670)]),
        (Area::Works, &[(3810, 1230), (3480, 800), (3260, 190), (3800, 280), (4090, 570)]),
    ],
    lines: &[
        (Line::Motorway, &[(-10390, -1640), (-6180, 180), (-5130, 400), (-2680, 1820), (-1490, 2590),
            (70, 3530), (1860, 4480), (7110, 7520)]),
        (Line::Motorway, &[(-3890, 4040), (-2520, 1560), (-2460, 770), (-2140, 140), (-1300, -70)]),
        (Line::Motorway, &[(-1840, 2200), (-1460, 1370), (-770, 1190), (-420, 810)]),
        (Line::Road, &[(-2520, 1560), (-1360, 2370), (780, 2360), (2230, 2290), (3120, 1990), (3800, 1340),
            (4350, 140), (5390, -2180)]),
        (Line::Road, &[(-6630, 1330), (-4490, -1050), (-3800, -1810), (-2740, -2590), (-1860, -3470),
            (-1230, -3920), (280, -5260)]),
        (Line::Railway, &[(-4230, 180), (-3410, -980), (-2460, -2070), (-1410, -3320), (360, -5210)]),
        (Line::Railway, &[(-2920, 2620), (-110, 3830), (2780, 4920), (7660, 6610)]),
    ],
    names: &[("Jamaica Bay", (-1560, -2000)), ("Howard Beach", (-5280, -920)), ("Rosedale", (2560, 3900)),
        ("Inwood", (3830, -170)), ("JoCo Marsh", (1170, -2420)), ("Belt Parkway", (-3850, 1230))],
    far: &[("Manhattan", 307, 21), ("Rockaway Beach", 204, 7)],
};

/// Chicago O'Hare.
const ORD: Surroundings = Surroundings {
    ground: Ground::City,
    fence: &[(490, -2990), (-30, -2530), (-480, -2440), (-2040, -2440), (-2130, -1770), (-2340, -1500),
        (-2370, -860), (-2190, -620), (-2100, -170), (-2190, 280), (-2370, 520), (-2370, 1730), (-2020, 2160),
        (-1940, 2890), (750, 2890), (830, 2470), (1010, 2230), (1080, 1690), (1480, 1270), (1480, 490),
        (1570, 40), (2370, -830)],
    areas: &[
        (Area::Works, &[(-8240, 3450), (-2890, 3450), (-2890, 680), (-8240, 680)]),
        (Area::Works, &[(-8240, 380), (-3490, 80), (-2890, -410), (-2890, -1700), (-8240, -1500)]),
        (Area::Woods, &[(3250, 4840), (3950, 4840), (4040, 2660), (4740, 1470), (4740, 830), (3550, 930),
            (3150, 2360)]),
        (Area::Woods, &[(3550, 530), (4840, 530), (4940, -2990), (5530, -4570), (4240, -4570), (3950, -2890),
            (3550, -2100)]),
        (Area::Works, &[(870, -1700), (2260, -1300), (2360, -2100), (1670, -2490), (1070, -2490)]),
    ],
    lines: &[
        (Line::Motorway, &[(-2300, 4440), (-320, 3650), (870, 3160), (1960, 2460), (2960, 1770), (3650, 980),
            (5380, 680), (8600, 580)]),
        (Line::Motorway, &[(3050, 4840), (3150, 2070), (3050, 580), (2960, -510), (2460, -1700), (2060, -2490),
            (1570, -3250), (870, -4570)]),
        (Line::Motorway, &[(780, 380), (1570, -110), (2460, 480), (3150, 780), (4240, 680)]),
        (Line::Motorway, &[(-1700, 3450), (-2590, 2560), (-2670, 880), (-2670, -1700), (-2300, -2390),
            (-1110, -2590), (-810, -3250), (-610, -4570)]),
        (Line::Motorway, &[(-8240, 680), (-5270, 530), (-4180, 530), (-3290, 180), (-2670, -510)]),
        (Line::Railway, &[(-8240, -1200), (-5270, -1850), (-3490, -2190), (-2790, -2390), (-1900, -2590),
            (-1010, -2890), (-320, -4570)]),
        (Line::Railway, &[(1370, 4840), (2160, 1370), (2660, -610), (2960, -2100), (3750, -4570)]),
        (Line::River, &[(3550, 4840), (3900, 2560), (4240, 1670), (4240, 680), (3800, -110), (3950, -1100),
            (3850, -2290), (4640, -4570)]),
    ],
    names: &[("Rosemont", (2460, 1790)), ("Bensenville", (-3140, -2690)), ("Schiller Park", (2860, -2490)),
        ("Elk Grove Village", (-4180, 2360)), ("Des Plaines River", (4090, -810)), ("I-90", (1570, 2710)),
        ("I-294", (2660, -1300))],
    far: &[("Downtown Chicago", 116, 26), ("Milwaukee", 0, 118)],
};

/// Hartsfield-Jackson Atlanta.
const ATL: Surroundings = Surroundings {
    ground: Ground::Trees,
    fence: &[(-2160, -1750), (-2160, -1490), (-1900, -1240), (-1850, -1010), (-1980, -670), (-2250, -480),
        (-2250, 120), (-1990, 210), (-1760, 440), (-1590, 1120), (-1630, 1340), (-1340, 1750), (1800, 1750),
        (2150, 1510), (2160, 1140), (1860, 950), (1730, 610), (1780, 380), (2030, 120), (2020, -220),
        (1150, -300), (640, -720), (630, -1150), (980, -1490), (980, -1750)],
    areas: &[
        (Area::Houses, &[(-2420, 3320), (-1090, 3320), (-1200, 2100), (-1860, 1540), (-2530, 1430),
            (-3530, 2100)]),
        (Area::Houses, &[(-90, 3650), (2350, 3650), (2350, 2380), (1240, 2650), (580, 2760), (-90, 2880)]),
        (Area::Houses, &[(4460, -900), (5850, -790), (8340, -790), (8340, -3230), (4350, -2560)]),
        (Area::Houses, &[(-7750, 660), (-4750, 540), (-4530, -680), (-7750, -790)]),
        (Area::Houses, &[(-1420, -2450), (-310, -2340), (-310, -5120), (-1640, -5120)]),
        (Area::Houses, &[(3460, 3650), (5020, 3650), (5020, 2430), (3570, 2430)]),
        (Area::Works, &[(2680, 2880), (3350, 2880), (3910, -560), (3570, -2900), (2460, -2780), (2680, -560),
            (2570, 990)]),
        (Area::Works, &[(-4080, -340), (-3200, -120), (-3090, -1230), (-3860, -1340)]),
        (Area::Works, &[(-90, -2670), (800, -2450), (1800, -2900), (1020, -3670), (-90, -3670)]),
    ],
    lines: &[
        (Line::Motorway, &[(1580, 4980), (580, 3210), (-760, 2320), (-1640, 1540), (-2420, 880), (-2860, -120),
            (-2920, -1230), (-3200, -1620), (-4080, -1560), (-5420, -1620), (-5860, -340), (-7750, 990)]),
        (Line::Motorway, &[(-7750, -1900), (-5420, -1680), (-4080, -1620), (-3090, -1730), (-1640, -2060),
            (-760, -1840), (800, -790), (1690, -230), (2460, -180), (3680, -340), (4460, 660), (5460, 1880),
            (6350, 4980)]),
        (Line::Motorway, &[(2800, 4980), (2960, 2880), (2680, 1770), (2410, 660), (2350, -340), (2520, -1450),
            (2800, -2900), (3240, -5120)]),
        (Line::Road, &[(580, 2760), (1690, 2430), (2350, 1430), (2240, 100), (1690, -230)]),
        (Line::Road, &[(-2980, -560), (-1860, -680), (-2420, -1560), (-1090, -1900), (1690, -2010),
            (3910, -1680), (8340, -790)]),
        (Line::Railway, &[(-1530, 4980), (-1980, 2210), (-2420, 660), (-3750, -340), (-5190, -1230),
            (-7750, -1900)]),
        (Line::Railway, &[(1690, 3650), (3130, 2650), (3460, 990), (3800, -560), (3740, -5120)]),
    ],
    names: &[("College Park", (-2200, 2210)), ("Hapeville", (1460, 3040)), ("Forest Park", (5350, -1680)),
        ("I-85", (-1310, 1770)), ("I-285", (130, -1290)), ("I-75", (2630, 1540))],
    far: &[("Downtown Atlanta", 15, 14), ("Stone Mountain", 54, 32)],
};

/// San Francisco International.
const SFO: Surroundings = Surroundings {
    ground: Ground::Houses,
    fence: &[(-1760, -1020), (-1900, -700), (-1790, -560), (-1810, -290), (-2140, -180), (-2160, 390),
        (-2060, 480), (-310, 490), (-230, 610), (-230, 1130), (-50, 1160), (0, 1360), (350, 1330), (350, 610),
        (430, 490), (1680, 480), (1830, 370), (1780, -100), (390, -100), (290, -150), (260, -1400),
        (150, -1550), (-960, -1460), (-990, -940), (-1070, -820)],
    areas: &[
        (Area::Water, &[(-3670, 6220), (-2080, 3000), (-2720, 2420), (-2920, 1890), (-2560, 1430),
            (-1900, 1770), (-1520, 1500), (-1940, 1160), (-1690, 690), (-1150, 800), (-990, 1180),
            (-260, 1150), (0, 1110), (500, -60), (460, -1330), (1200, -1360), (2200, -1900), (2560, -1890),
            (3490, -1400), (4540, -900), (5200, -790), (5910, -110), (10330, 1700), (5380, 11020)]),
        (Area::Water, &[(-6360, -3340), (-4870, -3450), (-4320, -3580), (-3460, -4080), (-2550, -4430),
            (-1980, -5050), (-1040, -6140), (-1510, -6390), (-2540, -5350), (-3390, -4880), (-4350, -4430),
            (-5910, -4180)]),
        (Area::Hills, &[(-5910, -4180), (-4350, -4430), (-3390, -4880), (-2540, -5350), (-1510, -6390),
            (-7570, -9610), (-10300, -4480)]),
        (Area::Woods, &[(-3640, -2620), (-2880, -2450), (-2770, -3110), (-3340, -3170)]),
        (Area::Woods, &[(-2410, -2680), (-1800, -2240), (-1550, -2940), (-2110, -3240)]),
        (Area::Woods, &[(-6090, -690), (-5440, -350), (-4780, -240), (-5000, -950), (-5520, -1100)]),
        (Area::Woods, &[(-5880, -1540), (-5370, -1380), (-4690, -1980), (-5390, -2470)]),
        (Area::Works, &[(-4590, 1660), (-3010, 2500), (-2940, 1820), (-2700, 1350), (-3340, 890), (-4050, 870)]),
        (Area::Works, &[(560, -1400), (1220, -1410), (2180, -1970), (1450, -1830), (380, -1620)]),
    ],
    lines: &[
        (Line::Motorway, &[(-5160, 3630), (-3780, 1370), (-3100, 660), (-2270, -570), (-1550, -1150),
            (-450, -1400), (540, -1470), (1970, -1910), (2820, -2170), (5150, -2490)]),
        (Line::Motorway, &[(-3100, 660), (-4190, -220), (-4970, -1230)]),
        (Line::Motorway, &[(-8140, 10), (-6380, -600), (-5520, -1100), (-4560, -1550), (-3650, -2140),
            (-3670, -2990), (-3130, -3780), (-2270, -4280), (-80, -5030)]),
        (Line::Road, &[(-7430, 1820), (-5800, 780), (-4550, 10), (-3540, -770), (-1770, -1620), (-190, -2340),
            (1330, -2960), (3430, -3760)]),
        (Line::Railway, &[(-5470, 2860), (-3940, 330), (-2830, -750), (-1490, -1480), (-10, -2240),
            (1270, -2400), (3880, -2800)]),
    ],
    names: &[("San Bruno", (-3390, -1050)), ("Millbrae", (-1010, -2950)), ("Burlingame", (3200, -1970)),
        ("South San Francisco", (-3550, 1500)), ("San Francisco Bay", (2440, 1930)), ("US-101", (80, -1500))],
    far: &[("San Francisco", 349, 18), ("San Jose", 125, 53)],
};

/// The surroundings of every airport, in the order of the presets.
pub const SURROUNDINGS: [&Surroundings; 10] = [&LHR, &LGW, &LCY, &CDG, &DXB, &HKG, &JFK, &ORD, &ATL, &SFO];
```

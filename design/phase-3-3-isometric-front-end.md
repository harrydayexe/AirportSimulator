# Phase 3-3: the isometric front end

> [!summary] In short
> Phase 3-2 gave the browser a live airport and a plain debug map. This phase builds the page people will actually use: a full-screen isometric airport, drawn with three.js, with buttons that disrupt it and a panel that shows it recovering. There is one ready-made airport, with a single terminal between two parallel runways, and nothing to customise yet. Four small changes to `play` come first, because today's scene geometry can't be drawn as solid buildings. TypeScript still only draws.

**Status: draft for review.** Written against commit `6e760f7` on the `phase-3` branch.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page. `crates/airport` is a pure state machine for one airport. `crates/play` wraps it in a live session with endless traffic, seeded surprises, a clock and aircraft motion. `crates/play-wasm` exposes that session to the browser. The page `#live` (`web/src/LiveView.tsx`) is a top-down debug map of it. The demo is an airport that people disrupt on purpose, to watch it recover. It is not a game and has no score.

**Before you start.**
1. Read `AGENTS.md`, then `design/phase-3-2-play-crate-and-live-session.md`, sections 3 to 5.
2. Read `crates/play/src/scene.rs`, `motion.rs`, `surprise.rs`, `session.rs`, `view.rs` and `preset.rs`, and all of `crates/play-wasm/src`.
3. Read `web/src/live.ts`, `LiveView.tsx` and `main.tsx`.
4. Read all of this plan once, then run `just ci` and check it passes.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing.
- **Rust does every calculation.** TS turns decimetres and tenths of a degree into scene units, and draws. Working out a route, a time, a rule or a sentence belongs in `play`. Camera movement, picking the plane nearest the pointer, and easing a colour are drawing, and stay in TS.
- **Keep `play` deterministic:** no floats, clocks, hash maps or threads. Never silence the lints.
- **Don't change the `airport` crate.** If it seems necessary, stop and ask.
- Write self-documenting code. Doc comments on public items; no inline comments that explain or warn.
- Conventional Commits, such as `feat(play):`, `feat(play-wasm):` and `feat(web):`.

**Stop and ask Harry if** two rules here contradict each other, the airport has to change, or the look in section 4 can't be reached within the budget in section 6. Numbers marked **Check** are first guesses: tune them once you see them moving, and say what you changed.

**What has been tested.** F1 and F2 were prototyped on a scratch copy of `6e760f7`: the exact layout in section 3, its taxi routes and the 60-gate preset. It passed `motion_seeds` (M1 to M6) for 100 seeds of a disrupted 24-hour day, and the three existing presets passed 25 seeds each with F1's fix. Forced blends were 1.0% of movements on the new preset. The look was tried as a small three.js sketch, which Harry liked. Nothing else here has been built.

## 1. What changes, and why

| Finding | Where | What it means here |
|---|---|---|
| Piers point away from the nearest runway. With a terminal between the parallels, the pier runs across the other runway, and the planner stops with an M5 failure. | `scene.rs` `pier_heading` | The new preset sets its own geometry (F2). |
| Planes taxi along the pier's centreline to reach a gate. | `motion.rs` `gate_assigned`, `pushed_back` | They would drive through the building once it is drawn. Stands need lanes behind them (F2). |
| Planes waiting for a gate stand on the outer side of the runway, and cross it to get there and back. | `scene.rs` `spot_of` | The new layout has a waiting apron between the runways (F2). |
| A departure rerouted while it is about to move up its line can jump to its new place. The old presets' lines are too tightly spaced for M3 to notice. | `motion.rs` `rerouted` | A real bug. Fix it first (F1). |
| Headings snap at corners and between legs. | `track.rs` `along_path`, `Leg::at` | Barely visible as a dot, obvious on a 3D plane (F3). |
| Storms and fog that end by themselves exist only as random surprises. | `surprise.rs` | The buttons need the same thing on demand (F4). |

## 2. Decisions

| Decision | Detail |
|---|---|
| **One airport** | Two parallel runways with one terminal between them. No airport picker or editor on the page. Don't name it after a real airport. |
| **Both runways take landings and take-offs** | One runway for each looks tidier but can't cope. In the prototype a normal day with a landing runway and a take-off runway had 36 to 47 diversions; with both mixed it had none. |
| **3D meshes, not sprites** | Runways can point any way and planes turn and climb, so sprites would need many images of each type. |
| **Plain three.js** | No React wrapper for it. The frame loop already runs outside React, and React keeps the buttons and panels. |
| **Shapes built in code** | No model files, textures or 3D tools. |
| **Planes drawn larger than life** | The airport is 3.9 km wide, so a true-scale A320 would be about 13 pixels long on a laptop. |
| **The debug page stays** | It is the reference to check the new page against. The Raft and runway pages stay too, reached from a small menu. |

## 3. The airport

`Preset::MidfieldTerminal`, added at the end of the enum as number 3. Positions are metres east and north of the centre.

```
 09L ==================================================== 27R    y  700
     |                         |                        |
     +-----+--+---+--+---------+--------+--+---+--+-----+        y  590  taxiway
 departures|  | P |  |       P    |        P  |  | waiting       aprons and piers
   apron   |  | =====+=== terminal ======+==== |  |  apron       y    0
           |  | P |  |       P    |        P  |  |
     +-----+--+---+--+---------+--------+--+---+--+-----+        y -590  taxiway
     |                         |                        |
 09R ==================================================== 27L    y -700
```

### Configuration

| Item | Value |
|---|---|
| Runways | `09L/27R`, 3,900 m, centre (0, 700). `09R/27L`, 3,660 m, centre (0, -700). Both `Mixed`. |
| Terminal | One, 60 gates, `position_m` (600, 0). The engine uses this point only for taxi times. It is off-centre on purpose: at (0, 0), arrivals would cover the drawn route far too fast. |
| `stand_cap` | 60 |

**How it behaves** (three seeds each, Normal traffic, average delay over the last hour):

| Run | Average delay | Diversions in 24 hours |
|---|---|---|
| Left alone | At most about 90 s at the times sampled | 0 |
| `09L/27R` closed for an hour at 09:00 | Peaks at 19 to 22 min, 5 to 7 min by noon, normal by 14:00 | 1 or 2 |
| Everything stopped for 30 min at 09:00 | Peaks at 26 to 27 min, about 5 min by noon, normal by 14:00 | 1 to 4 |

That is the story the page tells: calm, then a disruption, then a recovery you can watch. Fewer gates spoil it. At 40 the gates jam on an ordinary morning. Busy traffic overloads this airport without any help, which is fine as an option but not as the default.

### Taxiways

Every line below is an edge of a taxi graph. `±` means one edge for each sign.

| Edges | From | To |
|---|---|---|
| Parallel taxiways | (-1950, 590) and (-1830, -590) | (1950, 590) and (1830, -590) |
| Runway end links | (±1950, 590) and (±1830, -590) | (±1950, 700) and (±1830, -700) |
| Exits, at each runway's centre | (0, ±590) | (0, ±700) |
| Crossings | (±740, -590) | (±740, 590) |
| Stand lanes, `x` = ±170, ±270, ±610 | (`x`, ±95) | (`x`, ±590) |
| Apron lanes, `y` = ±230, ±440 | (±740, `y`) | (±1940, `y`) |

Nothing on the ground ever crosses a runway.

### Places

| Place | Where |
|---|---|
| **Gates** | Three north-south piers at `x` = 0, -440 and 440, numbered in that order, 20 gates each. Rows at \|`y`\| = 95, 195, 295, 395, 495. Each stand is 75 m from the pier's centreline with its nose to the building. Within a pier, count row by row outwards: north-west, north-east, south-west, south-east. |
| **Pushback** | Straight back onto the stand lane, 170 m from the pier's centreline. |
| **Departures apron** | The 48 remote stands, west side. Column `c` at `x` = -(840 + 100`c`). Four rows: `y` = 330, 130, -130, -330, backing onto lanes `y` = 440, 230, -230, -440. Noses towards `y` = 0. |
| **Waiting apron** | The mirror image, east side. The northern runway uses the two northern rows and the southern runway the two southern rows, so two planes never share a spot. More columns are added eastwards if needed. |
| **Lines for take-off** | Place 0 is the threshold. Place 1 is at the runway end link on the parallel taxiway. Each later place is 100 m further along the taxiway towards the centre. Planes in line face the runway's end; the one at place 0 faces down the runway. |

The airport assigns the lowest free gate, so the piers fill in number order. The third pier fills only when things get busy, which makes congestion visible.

### Buildings

| Building | Footprint (m) | Height (m) |
|---|---|---|
| Piers, three | 30 wide, `y` from -540 to 540 | 14 |
| Link | `x` from -440 to 440, 40 deep, centred on `y` = 0 | 14 |
| Main hall | 120 × 80, centred on (0, 0) | 26 |
| Control tower | 14 × 14, centred on (675, 0), with a wider cab on top | 70 |

## 4. The look

A calm, daylight model airport: flat colours, simple shapes, soft ground shadows, no textures.

| Element | Value |
|---|---|
| Scene units | 1 unit = 10 m, so decimetres ÷ 100. East is `+x`, up is `+y`, north is `-z`. |
| Camera | Orthographic. It sits at the target plus (300, 480, 560) and looks at the target. It never rotates. |
| Camera views | Airport: the whole field. Gates: the terminal. Runway: the approach end of a runway in use. |
| Grass, tarmac, runway | `#b7c79c`, `#a3a8ab`, `#5b6068` |
| Markings, walls, roofs | `#eef0ee`, `#cfe0e8`, `#f7f5ef` |
| Runway closed, inspected | `#b8493d`, `#c9912f` |
| Storm background | `#7d8a7a` |
| Lights | One hemisphere light and one warm directional light. |

The sketch used an old three.js release. Colour handling and light strength have changed since, so match these colours by eye rather than trusting old light values.

### Planes

One low-poly shape per size, all from the same recipe: a cylinder fuselage, cones for the nose and tail, swept wings, a tailplane, a fin and engines. The nose points along `+x`.

| Shape | Types | Drawn length × span (m) |
|---|---|---|
| Light | C172, PC12 | 28 × 28 |
| Turboprop | AT76, DH8D | 50 × 50 |
| Narrow | E190, A320, B738, A321 | 68 × 66 |
| Wide | B763, A333, B788, A359, B77W | 84 × 82 |
| Jumbo | A388 | 92 × 90 |

These sizes fit the stand and lane spacing in section 3. Don't enlarge them without changing it.

### The screen

- **Scene:** fills the window.
- **Top strip:** clock, headline, wind, runways in use, and speed controls.
- **Bottom bar:** disruption buttons.
- **Right panel, which can be hidden:** the recovery chart first, then stats, then the event log.
- **Bottom right corner of the scene:** a small airspace map (F11).
- **Selected plane:** a small card.

Status is never shown by colour alone: a closed runway also gets a label, and an emergency gets a ring and a label.

## 5. How three.js fits

A short guide to the terms the tickets use.

- **Scene, camera, renderer.** The scene is a tree of objects. The camera says where you look from. The renderer draws the scene to a `<canvas>` once per animation frame, from scratch.
- **Mesh.** A shape (its *geometry*, a list of triangles) with a surface (its *material*).
- **Orthographic camera.** Far things don't get smaller. That is what gives the isometric look.
- **Draw call.** One instruction from the processor to the graphics card. Too many of these is the usual cause of a slow scene, more often than too many triangles.
- **`InstancedMesh`.** Draws many copies of one mesh in a single draw call, each with its own position, rotation and colour. Every plane of one shape is one of these.

```mermaid
flowchart LR
    subgraph RS [Rust]
        S[Session]
    end
    subgraph TS [TypeScript]
        L[session loop]
        SC[AirportScene, three.js]
        UI[React bar and panel]
    end
    L -- tick --> S
    S -- frame columns --> L
    S -- airfield, stats, events --> L
    L -- every frame --> SC
    L -- 4 times a second --> UI
    UI -- commands --> S
```

React never renders per frame. The loop hands each frame straight to `AirportScene`, and updates React state a few times a second.

## 6. Performance budget

| Measure | Limit |
|---|---|
| Draw calls | 40 |
| Triangles | 100,000 with 110 planes |
| Pixel ratio | At most 2 |
| Frame rate | 60 fps on a laptop with 100 planes |

The prototype never had more than about 110 aircraft at once on Normal, or 175 on Busy.

## 7. Build order

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 | F1 | Reroutes that never jump. |
| 2 | F2 | The new airport, visible on the debug page. |
| 3 | F3 | Planes that turn instead of snapping. |
| 4 | F4 | Storms, fog, wind shifts and maydays on demand. |
| 5 | F5 | Everything else the page needs from the API. |
| 6 | F6 | An empty full-screen page with a running session. |
| 7 | F7 | The airport, standing still. |
| 8 | F8 | Planes moving. **The first version worth showing.** |
| 9 | F9 | Controls, panel and plane selection. |
| 10 | F10 | Weather, closures and emergencies you can see. |
| 11 | F11 | The airspace map. |
| 12 | F12 | Fallbacks, performance and tidying. |

## 8. Tickets

Names in code are suggestions unless a rule depends on them.

### F1. Reroutes that never jump
*Needs: nothing · Small*

**Why.** `rerouted` assumes a taxiing departure ends its taxi at its current `line_place`. After `shuffle_after`, it doesn't: the track reaches the *old* place first and then shuffles up. The new route then starts from a point the plane hasn't reached.

**Build.** In `rerouted`, take the old point from the track itself, as its position at `old_ready`, instead of from `scene.line_place(old, old_place)`.

**Tests.** A departure moved up its line while taxiing, then rerouted before it arrives, is continuous throughout. Write the test so that it fails on today's code.

**Done when.** The test passes and `just play-motion 0..50` passes on every preset.

### F2. The midfield airport
*Needs: F1 · Large*

**Why.** This is the airport the page draws. It needs geometry that keeps planes out of buildings and off active runways.

**Build.**
- `Preset::MidfieldTerminal` as in section 3, in `play`, in `play-wasm` (number 3) and in the CLI's `--preset`. Leave `SessionOptions::default()` alone, so existing seeds and records keep their meaning.
- **`play::taxi::TaxiGraph`**: a list of east-west and north-south edges, and `route(from, to) -> Vec<Point>`.
  - Edges join wherever they touch or cross.
  - `from` and `to` first snap to the nearest point on any edge, by east-west plus north-south distance. Ties go to the lowest point.
  - The route is the shortest by length. Break ties by point order, so it is the same every time.
  - Drop points in the middle of a straight run. Add `from` and `to` themselves if they were off the graph.
- **A scene is one of two kinds.** The three existing presets keep today's geometry and routes exactly. The new one has a `TaxiGraph` and its own places. Prefer one enum inside `Scene` over checks spread through `motion.rs`.
- **Motion** uses the scene's routes for: runway to gate, runway to waiting apron, waiting apron to gate, pushback to line, one line to another, and moving up a line. In the new airport a taxi out starts from the pushed-back point. It no longer passes through the terminal's point.
- `line_heading` takes the place as well as the end.
- **`Layout` gains** `buildings` (kind, footprint, height) and `aprons` (rectangles), empty for the old presets. `taxi_points` gives the graph's edges, each once.

**Tests.**
- Add the preset to `Preset::ALL`, so the existing seed sweeps cover it.
- `taxi_lines_are_as_long_as_the_engine_assumes` applies only to the old presets, because routes here are longer than the engine's straight measure. For the new one, check instead that every route stays on the graph.
- `no_two_places_overlap_and_none_is_on_a_runway`: lines from opposite ends of one runway may share places here, because only one end is in use at a time.
- No taxi edge passes within 45 m of a building, and no route touches a runway except at its own end link or exit.
- `TaxiGraph`: a route worked out by hand, a start off the graph, start and end on one edge, and the same answer every time where two routes tie.

**Done when.** `just play-motion 0..100` passes on every preset, forced blends stay under 2% of movements, and the debug page shows planes using the lanes and aprons.

### F3. Turn, don't snap
*Needs: F2 · Small*

**Why.** A plane that flips 90° between frames looks broken.

**Build.** In `play::track`, integers only:
- **Along a path**, the heading is the direction from a point 30 m behind to a point 30 m ahead, both kept within the path. Positions don't change, so every anchor and time stays exact.
- **Between legs**, the heading eases from the old leg's last heading to the new one over 8 s of sim time, or half the leg if that is shorter, by the shorter way round. **Check.**
- **In a blend**, the heading eases across the blend instead of switching halfway.
- Take-off rolls and landings start exactly on the runway's heading.

**Tests.** Over a disrupted day on every preset, no aircraft on the ground turns more than 45° in 1 s of sim time. Update the headings expected by existing tests, and nothing else about them. If a position changes, something is wrong.

**Done when.** The tests pass and M1 to M6 still hold.

### F4. Disruptions on demand
*Needs: nothing · Medium*

**Why.** One click should start a storm that ends by itself, exactly as a surprise storm does.

**Build.**
- `Session::trigger(kind: SurpriseKind) -> CommandResult`, exported to JS with a mirror enum.
- It uses the same code as surprises. Its random draws come from a stream of its own, `TAG_TRIGGERS = 4`, so pressing a button never changes which surprises come later.
- Log it as a new `UserCommand` variant, `{ "trigger": "fog" }`. The commands it causes are not logged, because replaying the trigger causes them again. Old records still replay.
- When it can't happen, refuse it and say why:

| Case | Message |
|---|---|
| No arrival waiting, for a mayday | "No arrival is waiting to land" |
| No flight waiting, for a pan-pan | "No flight is waiting" |
| Storm already on | "There is already a thunderstorm" |
| Fog already down | "It is already foggy" |
| No runway open, for an incident | "Every runway is already closed" |

- **Overlapping storms.** A storm that starts before the runways have dried from the last one must cancel the pending `Dry` and schedule its own. Today the old one would dry the runways mid-storm. Surprises get the same fix.
- The alert's `EventLine` names its flight or runway, so the page can point to it.

**Tests.** A trigger and its replay reach the same fingerprint. Later surprises are the same with and without a trigger in between. Each refusal. Two storms 20 minutes apart keep the runways wet until the second has dried.

**Done when.** The tests pass, and `just play-seeds` still replays every record.

### F5. The rest of the API
*Needs: F2, F4 · Medium*

**Why.** The page shows things that only Rust should work out.

**Build.**

| Addition | What it is |
|---|---|
| `Speed::X10` | Number 6, at the end. The page starts at 10×: a landing takes about 3 s on screen and a storm 1 to 3 minutes. **Check.** |
| `Session::skip(minutes)` | Runs the session forward at once, at most 24 hours. The day starts at 06:00 with empty gates, so the page skips 75 minutes and opens on a busy airport. Not logged, because time never is. |
| `RosterEntry.shape` | Light, Turboprop, Narrow, Wide or Jumbo, from a table beside the aircraft types in `play`. A test checks that every type has one. |
| `RosterEntry.livery` | 0 to 7, from the flight's airline letters. TS has eight invented tail colours. No real airline's colours or logos. |
| `Airfield.headline` | The most important thing now, in words, such as "Thunderstorm: all movements stopped until 09:40", "09L/27R closed until 10:15" or "Normal operations". Priority: storm, ground stop, no runway open, runway closed, inspection, fog, normal. |
| `Airfield.runwayUse` | Such as "Using 27L and 27R". |
| `Airfield.stormUntilS`, `fogUntilS` | When each ends, if on. Fog's is empty if the user has already cleared it. |
| `Session::card(id)` | For the selected plane: flight, type in words, what it is doing in words ("Waiting to land", "Taxiing to gate 14"), delay in words, and `canDeclare`. Empty once the plane has gone. |

`airfield_version` changes whenever any of the `Airfield` fields would.

**Done when.** Each has a native test, and `web/src/play.test.ts` compares the new preset, a trigger and a skip between wasm and native.

### F6. The page and the loop
*Needs: F5 · Medium*

**Why.** The debug page's loop is mixed into its view. Two pages need it.

**Build.**
- Move the session, frame loop, commands and "simulation stopped" handling out of `LiveView.tsx` into a `useSession` hook. Both pages use it. The debug page behaves as before.
- A new page, `#airport`, which is the default. It fills the window with no header. The other pages move behind a small menu.
- Load `airport_sim_wasm` only when a page that needs it opens. The airport page must not wait for it.
- A page that isn't showing doesn't tick or draw.

**Done when.** `#airport` shows the clock running over an empty background, and every other page works as before.

### F7. The airport, standing still
*Needs: F6 · Medium*

**Why.** Get the camera, colours and scale right before anything moves.

**Build.**
- Add `three` and `@types/three`, pinned exactly.
- `web/src/airport/scene.ts`: a class `AirportScene` that takes a canvas and a `PlainLayout`, with `update(frame)`, `setAirfield(airfield)`, `setView(view)`, `resize()` and `dispose()`. It knows nothing about React or the session.
- Ground, taxiways, aprons, runways with centrelines, threshold bars and numbers, stand markings, and buildings, all from `Layout`. Merge everything of one colour into one mesh. Give each runway a mesh of its own, because its colour changes.
- Lift each flat layer a little above the one below, so they don't flicker against each other.
- The camera of section 4. Use three.js's `MapControls` with rotation off: drag to pan, wheel or pinch to zoom, kept within the airfield. The three views glide into place in half a second, or jump if the user prefers reduced motion.
- `dispose()` frees every geometry, material and the renderer. React's strict mode mounts twice in development, so this is exercised at once.

**Done when.** The airport matches section 3 when compared with the debug page's ground view, resizing works, and mounting and unmounting ten times leaves `renderer.info.memory` where it started.

### F8. Planes
*Needs: F3, F7 · Medium*

**Why.** This is the demo.

**Build.**
- `web/src/airport/models.ts` builds the five shapes of section 4. For each, two `InstancedMesh`es, body and tail paint, plus one flat dark see-through copy as its shadow. That is 15 draw calls for every plane.
- Each frame, for each row of the columns:

```ts
position.set(x / 100, z / 100, -y / 100);
rotation.y = Math.PI / 2 - (heading / 10) * (Math.PI / 180);
```

- Count planes into each shape as you go, then set each mesh's `count`. Start with room for 256 of each and grow if needed.
- Set `frustumCulled = false` on these meshes. three.js works out their bounds once and would hide them when they move.
- The shadow lies on the ground and slides away from the plane as it climbs, which is what shows height.
- Create the matrix, vector and colour objects once and reuse them. A frame should allocate almost nothing in TS.

**Tests.** With `bun test`, which needs no browser: heading 0 points the nose north and 900 east, each shape measures what section 4 says, and 110 planes stay inside the triangle budget.

**Done when.** At 10× planes land, taxi round the terminal, park nose-in, push back, queue and leave, and match the debug page at the same seed and time.

**Show Harry this version before going on.**

### F9. Controls, panel and selection
*Needs: F8 · Medium*

**Why.** People need to break things, and see what happened.

**Build.**
- **Top strip:** clock, `headline`, wind with an arrow, `runwayUse`, pause and speeds of 1×, 5×, 10×, 20× and 60×. Space toggles pause.
- **Disruption bar:**

| Button | Does |
|---|---|
| Close a runway | Choose the runway, then 15, 30 or 60 minutes. While closed, the button reopens it. |
| Thunderstorm, Fog, Wind shift | `trigger`. While a storm or fog is on, the button shows when it ends. |
| Ground stop | On and off, for all movements. |
| Mayday | `trigger(Mayday)`, then selects that plane. |

- A refused command shows its message by the bar for a few seconds. Never hide the reason.
- **Panel:** the recovery chart, stats and event log, sharing components with the debug page where they fit. In the chart, mark when each disruption began. Read the `dataviz` guidance if it is available to you.
- **More options:** traffic level, surprise level, gates open, seed and new session, and record export and import. These sit behind one button.
- **Selection:** a click picks the plane nearest the pointer on screen, within 24 pixels. It shows `card(id)` beside the plane, refreshed four times a second. If `canDeclare`, the card offers Pan-pan and Mayday. Escape or a click on nothing clears it.

**Done when.** Someone who has never seen the project can close a runway, watch the queue build and see the delay fall again, without instructions.

### F10. Make disruptions visible
*Needs: F9 · Medium*

**Why.** The scene should tell you what is wrong before you read a word.

**Build.**
- **Closed runway:** tinted, with a cross at each end and a label giving its reopening time. **Inspection:** the same in amber.
- **Storm:** the light dims over a second and rain falls, drawn as one set of line segments.
- **Fog:** a pale haze over the canvas, under the controls. Planes must stay visible.
- **Wet:** darker tarmac.
- **Emergency:** a ring round the plane and a label with its flight, red for a mayday and amber for a pan-pan.
- **Closed gates:** greyed stand markings.
- Labels are HTML placed over the canvas. Only emergencies, closed runways and the selected plane get one.
- If the user prefers reduced motion, rain is a still pattern and rings don't pulse.

**Done when.** Each disruption can be told apart in a still screenshot, and in greyscale.

### F11. The airspace map
*Needs: F9 · Small*

**Why.** Planes wait to land about 13 km out, far beyond the view. Without this, the clearest sign of a disruption, a growing stack of waiting planes, is invisible.

**Build.** A small 2D canvas in the corner showing the whole scene from above: runways, holding fixes and airborne planes, with emergencies marked. Reuse the debug page's drawing code. Redraw it ten times a second. A click selects a plane, as in F9.

**Done when.** Closing a runway makes the stack visibly grow and then shrink.

### F12. Finish
*Needs: F10, F11 · Small*

**Build.**
- If WebGL isn't available or the context is lost, say so plainly and link to the debug page.
- Meet the budget in section 6. With `?debug` in the address, show frame rate, draw calls and triangles.
- Every control works by keyboard, has a visible focus ring and a name for screen readers. The event log announces alerts only.
- A window 1,024 px wide or more is fully supported. Below that the panel starts hidden and nothing overlaps.
- Update `AGENTS.md` and `README.md`: the new page, `web/src/airport/`, the taxi graph, and which drawing jobs belong in TS.

**Done when.** `just ci` passes, the budget is met on Normal traffic, and an hour at 60× neither slows down nor grows in memory.

## 9. Left out on purpose

- Any airport customisation: the runway editor, other presets on this page, and real airports. The taxi graph is a step towards them.
- Runway roles that switch automatically, such as one runway for landings until the other closes. It would look good, but it needs a rule for changing back under pressure.
- Taxiing planes avoiding each other. The airport doesn't model it, so two planes sometimes overlap. In a 12-hour run of the prototype it was about 6 pairs for every 1,000 aircraft-minutes on the ground. It is worst when a long take-off line reaches back past the terminal.
- Sound, phone layouts, night lighting, moving cameras that follow a plane, and sharing by link.
- Removing the Raft page or crates.

## 10. Finished when

- F1 to F12 are done and `just ci` passes.
- The page opens on a working, busy airport with no setup.
- A closure, a storm and a mayday can each be started in at most three clicks, seen in the scene, and followed to recovery in the chart.
- TS has no routes, timing, rules or status wording in it.

After this comes customisation: choosing presets, then drawing runways.

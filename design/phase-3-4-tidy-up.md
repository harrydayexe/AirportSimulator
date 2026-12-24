# Phase 3-4: tidy up

> [!summary] In short
> The first version of the airport page works. This phase fixes what stood out after playing with it, before any customisation. Three tickets change the page: the mayday highlight, the side panel and the plane card. Four change the simulation: holding, landing, mayday stops and traffic. The riskier simulation changes have been prototyped, and their numbers are below.

**Status: ready to build.** Written against commit `0274975` on the `phase-3` branch.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page. `crates/airport` is a pure state machine for one airport. `crates/play` wraps it in a live session with endless traffic, seeded surprises, a clock and aircraft motion. `crates/play-wasm` exposes that session to the browser. The page is `#airport`, in `web/src/airport/`; `#live` is a flat debug map of the same session. People disrupt the airport on purpose, to watch it recover. It is not a game.

**Before you start.**
1. Read `AGENTS.md`, then `design/phase-3-3-isometric-front-end.md`, sections 2 to 6.
2. Read all of this plan once.
3. Make a branch called `phase-3-4` from `phase-3`. Save this note there as `design/phase-3-4-tidy-up.md`, without its frontmatter.
4. Run `just ci` and check it passes.

**Harry is asleep while you work, so don't stop to ask.**
- When something is unclear, take the simplest choice that fits section 1. Write it down in `design/phase-3-4-notes.md`, with what you chose and why.
- If a ticket can't be finished, leave the branch passing without it. Note what blocked it, and go on to the next ticket that doesn't need it.
- Commit after each ticket, or more often. Don't push, merge or open a pull request.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing.
- **Rust does every calculation, and writes every word about what is happening.** TS only draws.
- **Keep the simulation crates deterministic:** no floats, clocks, hash maps or threads. Never silence the lints.
- **The Raft version must behave as it does now.** T5 and T6 change the `airport` crate, which it shares. Every new setting there has a `serde` default that keeps today's behaviour. New state must derive `Hash`, so fingerprints may change; decisions and timings must not.
- Enums used by the browser only grow at the end.
- Write self-documenting code. Doc comments on public items; no inline comments that explain or warn.
- Conventional Commits, such as `fix(play):`, `feat(airport):` and `feat(web):`.

Numbers marked **Check** are first guesses. Tune them if they look wrong, and say so in the notes.

**What has been tested.** T1, T4, T5 and T6 were prototyped together in Rust on a scratch copy of `0274975`. T7 was tested by setting the arrival rates by hand. T2 and T3 have not been built. The `airport` crate's own tests were not finished against the prototype, so run them early in T5 and T6. The prototype code was rough and has been thrown away, but its method and numbers are in the tickets.

## 1. Decisions

| Topic | Decision |
|---|---|
| **Side panel** | Stats boxes first, then the charts, then a short list of disruptions. Nothing else. |
| **Plane details** | A card in a fixed place on the left. It doesn't follow the plane, and it is not a 3D model. The ring round the selected plane stays. |
| **Finding a plane by name** | Moves out of the panel to a small button in the top strip. It is the only way to pick a plane by keyboard. |
| **Holding** | One ring round the whole airport, shared by every waiting plane. |
| **Landing** | Jets turn off three-quarters of the way down. Propeller planes still turn off at the centre. |
| **Maydays** | About two in three stop on the runway for 5 to 15 minutes. The rest taxi off. A 5-minute inspection follows either way. |
| **Traffic** | Worked out from the airport's runways and gates. Quiet, Normal and Busy are shares of that. |

## 2. Build order

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 | T1 | The mayday highlight ends when the plane parks. |
| 2 | T2 | The simpler side panel. |
| 3 | T3 | A fixed plane card. |
| 4 | T4 | Planes circling the airport while they wait. |
| 5 | T5 | Longer landing rolls. |
| 6 | T6 | Maydays that block the runway for a while. |
| 7 | T7 | Traffic that suits each airport. |

## 3. Tickets

Names in code are suggestions.

### T1. End the emergency when the plane parks
*Needs: nothing · Small*

**Why.** `Track::emergency` in `crates/play/src/motion.rs` is set when a flight declares, and nothing ever clears it. The plane keeps its ring and label at the gate, and then through its next flight.

**Build.** In `Planner::observe_output`, handle `Output::Parked`: clear the track's emergency and push its roster entry again, so the ring and label go. Do nothing for a plane that has no emergency.

**Tests.** An arrival declares a mayday, lands and parks. It is flagged up to the moment it parks, not after, and not on its onward flight. A departure's pan-pan still lasts until it leaves the scene.

**Done when.** The tests pass.

### T2. The side panel
*Needs: nothing · Medium*

**Why.** The panel shows too much, and its events are plain lines of text.

**Build.**
- Order in `SidePanel.tsx`: stats boxes, the three charts, the disruptions list.
- Remove from the airport page: "As a table", "Find a plane" (T3 moves it) and the event log. The debug page keeps its event log. Remove "As a table" there too, since the chart is shared.
- Keep the hidden live region that announces alerts to screen readers. It uses the session's events, not the log.
- **Disruptions become data.** Replace `History::mark_s` and `mark_text` with a list the session returns:

| Field | What it is |
|---|---|
| `kind` | Runway closed, Ground stop, Thunderstorm, Fog, Wind shift, Mayday, Pan-pan |
| `at_s` | When it began |
| `ended_s` | When it ended; empty while it lasts |
| `text` | As now, such as "09L/27R closed" or "Mayday BAW12" |
| `detail` | "Ongoing", "Until 10:15" where the end is known, or "Lasted 32 min". Empty for a wind shift, which is a moment. |

- When each one ends:

| Kind | Ends when |
|---|---|
| Runway closed | `RunwayOpened` with no closure left. A second closure of a runway that is already closed adds no new row. |
| Ground stop, Thunderstorm | `GroundStopLifted` for the same reason |
| Fog | Visibility is no longer low |
| Mayday, Pan-pan | The plane parks, diverts or takes off |

- Send the list with the panel's data, four times a second, so a row changes as soon as its disruption ends.
- **Each row:** a small icon for its kind, the text in bold, the time it began, and `detail` in a quieter colour. Ongoing rows come first and stand out with a tinted background as well as their wording. Then the latest ended ones. Show at most six; the list scrolls if more are ongoing.
- Draw the icons as inline SVG, as the menu button does. Add no icon library.
- Pointing at a row, or focusing it, highlights its line on all three charts.
- Use the page's existing colours and spacing. It must read well in light and dark, and never rely on colour alone.

**Tests.** Native tests for each kind's start and end, a runway closed twice, and two disruptions that overlap. `web/src/play.test.ts` compares the list between wasm and native.

**Done when.** The panel holds only those three parts. Closing a runway adds an ongoing row that turns into "Lasted 30 min" by itself.

### T3. The plane card
*Needs: T2 · Small*

**Why.** A card that follows a moving plane is hard to read.

**Build.**
- `PlaneCard` sits in a fixed place on the left, below the top strip. Remove `placeCard` and the `adrift` prop from `AirportPage.tsx`.
- It never covers the disruption bar. Count it in the scene's insets with `data-covers="left"`, so that the views still centre in the space left.
- Keep the ring round the selected plane, on the scene and on the airspace map.
- Show the flight, the type, what it is doing and its delay, then two new lines from `Session::card`: its gate or runway, and its onward flight with the time it is due. Leave out a line that doesn't apply. The Pan-pan and Mayday buttons stay.
- **Find a plane:** a popover in the top strip, next to Options, with the same list as before. Choosing a flight selects it and closes the popover.
- `AirspaceMap`'s `aria-label` still says the finder is in the panel. Correct it.

**Done when.** The card stays still while its plane moves at 60×, and a plane can be found and selected using only the keyboard.

### T4. One holding ring round the airport
*Needs: nothing · Medium*

**Why.** Planes wait in tight 1.5 km circles beside each final approach fix. They should circle the whole airport.

**Watch out.** The airport calls a plane to land only about 145 to 160 seconds before touchdown for a jet. Wherever it is on the ring, it must get onto final and down in that time without flying absurdly fast. A ring as wide as today's fixes, about 13 km, is too big. 6 km works.

**Build, in `crates/play`.**
- **The ring.** Centred on the average of the runways' centres. Radius 6 km, or 3.5 km beyond the furthest threshold if that is more. Clockwise, one lap in 380 s, which is about 100 m/s. It replaces the hold centre of each runway end.
- **Levels.** One set of levels for the airport, not one per end. Height is 1,000 m plus 300 m for each level, going back to the bottom after eight levels. Today's stacks have no top: at 50 arrivals an hour on the single-runway preset, one grew so tall that the speed check stopped the simulation.
- **Flying in.** An arrival aims for the point on the ring nearest the approach side of the end it expects, and joins there if it hasn't been called.
- **Changing runway ends.** Waiting planes stay where they are, because the ring serves every end. `move_hold` is no longer needed. Go-arounds return to the ring.
- **Joining final.** When called, try joining points on the final from 3 km to 11 km out, every 500 m. For each:
  - Go straight to the joining point if that needs a turn of 100° or less onto final.
  - Otherwise fly a circuit: first to a point 2 km to the side of the joining point, on the side the plane is on, then to the joining point, then down.
  - Choose the one whose speed is nearest the type's approach speed plus 15%. Never plan above `APPROACH_JOIN_DM_S`.
  - Keep today's fallback for a plane not yet in the scene.
- **The map.** `Layout` gives the ring's centre and radius instead of the holding fixes. The airspace map and the debug map draw it as one faint circle, in place of the dots. Change nothing else about the airspace map.

**Prototype results.** Four seeds of a disrupted day and of a busy one, on every preset: M1 to M6 held, and 0.9% of movements in the disrupted days were forced blends. Jets joined at 84 m/s in the middle of the range and 130 m/s at most.

**Tests.** From every whole degree of the ring, for every runway end on every preset and every aircraft type, the way down is within the speed cap and ends on the runway's heading. A plane that is waiting when the runways turn round doesn't jump. Rework the hand-worked numbers in `tests/motion.rs` that used the old holding fix.

**Done when.** `just play-motion 0..50` passes, forced blends stay under 2%, and closing a runway fills a visible ring on the airspace map.

### T5. Longer landing rolls
*Needs: T4 · Medium*

**Why.** Every plane stops dead at the exact centre of the runway, whatever its size.

**Build, in `crates/airport`.**
- `RunwayConfig::jet_exit_percent: Option<u8>`, from 50 to 100, empty by default. It says how far down the runway jets turn off. Empty means the centre, as today.
- `AircraftType::jet`: true for every type except C172, PC12, AT76 and DH8D.
- **Time on the runway** for a jet with a far exit is the longer of today's figure and the time to slow evenly from its approach speed to 15 m/s over that distance. For an A320 on the 3,900 m runway that is about 68 s, up from 50 s. The wet and `exit_extra_ms` additions still apply.
- **Where it leaves the runway** is one function in `layout.rs`, used by both the airport and the scene. Store the point with the plane as it rolls out, and time its taxi from there instead of from the runway's centre.
- `GroundConfig::detour_m: u32`, 0 by default: how much further than the straight measure every taxi is, in and out.

**Build, in `crates/play`.**
- `MidfieldTerminal` sets `jet_exit_percent` to 75 on both runways, moves its taxi point from (600, 0) to (0, 0), and sets `detour_m` to 600. The off-centre point was a workaround that a far exit breaks. The other presets keep the centre exit.
- Four new edges in the midfield taxi graph, from each runway to its parallel taxiway: at `x` = ±975 for `09L/27R` and ±915 for `09R/27L`. Update the edge count and the layout test.
- A new speed profile for the roll: slowing evenly to a fifth of the first speed instead of to a stop, so jets roll through the turn-off. Progress is `(5f - 2f²) / 3`.

**Prototype results.**

| Midfield airport, Normal traffic, three seeds | Before | After T5 and T6 |
|---|---|---|
| Worst average delay on a calm day | 2.2 min | 3.0 min |
| Worst average delay after closing `09L/27R` for an hour at 09:00 | 22 min | 25 min |
| Fastest taxi in | 19 m/s | 20 m/s |

Without `detour_m`, some planes taxied at 35 m/s and turned too sharply on the ground.

**Tests.** The exit point and time on the runway worked out by hand for an A320 and an AT76, at both ends. A runway without the setting gives exactly today's times. A short runway never gives less than today's time. The airport's random invariant tests include the new settings.

**Done when.** `just play-motion 0..50` and `just play-seeds 300` pass, and jets visibly roll past the terminal before turning off.

### T6. Maydays that stop on the runway
*Needs: T1, T5 · Medium*

**Why.** A plane in trouble lands and taxis away at once. Often it should stop while the emergency services deal with it.

**Build, in `crates/airport`.**
- `AirportConfig::max_mayday_stop_ms`, 0 by default, with an upper limit of an hour in `data.rs`.
- `Command::DeclareEmergency` gains `stops_ms`, 0 by default: how long the plane will stand on the runway if it lands. The airport can't draw random numbers, so the caller chooses. Refuse a stop above the maximum, or any stop with a pan-pan.
- The stop counts as time on the runway everywhere that time is used: gaps on this runway and on crossing ones, when the runway is next free, and landings already on approach behind it, which go around. `longest_gap` must allow for the longest stop the configuration permits.
- `Output::Landed` gains `stopped_ms`. The inspection starts once the plane has moved off.
- The runway's snapshot says which flight is standing on it, if one is.

**Build, in `crates/play`.**
- Every preset sets the maximum stop to 15 minutes and `mayday_inspection_ms` to 5 minutes. The runway is then shut for 5 to 20 minutes, where today it is always 15.
- Choose the stop from the session's seed and the flight's name, on a stream of its own: one in three doesn't stop, and the rest stop for 5 to 15 minutes. **Check.** The result is the same whether a surprise, the Mayday button or the plane card declared it, and no other random draw changes.
- The plane rolls to its exit, stands there on the runway, then taxis off. Give the stand its own phase, added at the end of `Phase`, with a colour in `PHASE_COLOURS`. Allow it in M1 and M5 as `Rollout` is.
- Words, in place of "being inspected" while the plane stands there:
  - Headline, runway label and plane card: "BAW12 stopped on 27L, emergency services attending".
  - Don't say when it will end, because nobody there would know.
- The end of a stop changes the airfield with no output from the airport. Mark the airfield stale then, as `refresh_airfield` does for inspections, or the paranoid check fails.
- The scene shows the runway in the inspection colour from touchdown until it reopens.

**Prototype results.** 240 maydays over 20 days on the four presets, with every assertion on: no failures, and an inspection after each. On the midfield airport, one every two hours pushed the average delay to 6.6 minutes at worst, with no diversions.

**Tests.** By hand: a mayday that stops for ten minutes, when the runway reopens, and a landing behind it that goes around. A crossing runway waits too. A stop above the maximum is refused. With the maximum at 0 the airport gives exactly the outputs it does today. The airport's random invariant tests include stops.

**Done when.** `just ci`, `just play-seeds 300` and `just play-buttons 0..100` pass. Pressing Mayday a few times shows both a plane that stops and one that taxis off.

### T7. Traffic that suits the airport
*Needs: T5 · Medium*

**Why.** Normal means 30 arrivals an hour everywhere. That suits the midfield airport, but on the single-runway preset it diverts 73 planes on a calm day.

**Build, in `crates/play`.** A new module, `demand.rs`.
- **What the gates can take**, in arrivals an hour: gates × 60 ÷ (turnaround in minutes + 15).
- **What the runways can take**, in movements an hour. Half of them are arrivals. Add up the runways in order, each by its closest tie to an earlier one:

| Runway | Adds |
|---|---|
| The first, or independent of every earlier one | 58 |
| Medium parallel of an earlier one | 42 |
| Close parallel of an earlier one | 22 |
| Crosses one earlier runway | 11 |
| Crosses two or more | 0 |

- **Capacity** is the lower of the two. Normal traffic reaches it in the busiest hour, so the daily average is capacity × 118 ÷ 192, from the hours in `feed::PROFILE`. Quiet is half of that and Busy is one and a half times it. Work these out from `PROFILE` instead of writing 118 and 192. Round to the nearest whole arrival, halves up, once at the end.
- **Types:** only those whose `runway_m` fits the airport's longest runway, keeping their relative shares.
- `Feed` takes the average rate and the mix. The rates in `TrafficLevel::arrivals_per_hour` go.
- The Options popover shows each level's rate, such as "Normal, 30 arrivals an hour", in words from Rust.

**What it should give**, in arrivals an hour:

| Preset | Quiet | Normal | Busy | Diversions a day on Normal, now and after |
|---|---|---|---|---|
| Single runway | 6 | 12 | 18 | 73, then 0 |
| Close parallels | 10 | 20 | 30 | 42, then 0 |
| Parallels and crossing | 10 | 20 | 30 | 0, then 0 |
| Midfield terminal | 15 | 30 | 44 | 0, then 0 |

These come from three seeds of a calm day. On parallels and crossing, the worst average delay falls from 48 minutes to 2.

**Tests.** The table above. A small city airport, with one 1,508 m runway and 18 gates, gets 9 arrivals an hour on Normal and only AT76, DH8D and PC12. On Normal with no surprises, no preset diverts anyone in a day.

**Done when.** The tests pass, and `just play-seeds 300` passes.

## 4. Finish

- Run `just ci`, `just play-motion 0..50`, `just play-seeds 300` and `just play-buttons 0..100` one last time.
- Update `AGENTS.md` and `README.md` where they describe anything that changed, and `design/invariants.md` for new or changed invariants.
- End `design/phase-3-4-notes.md` with what was done, what wasn't, every number you tuned, and what Harry should look at first.

## 5. Left out on purpose

- Any customisation of the airport. T7 prepares for it.
- Several exits per runway, or a choice of exit by weight, wind or a wet surface.
- Fire engines or other vehicles in the scene.
- Changes to the airspace map beyond the ring.
- Removing the Raft page, and putting the site online.

After this comes the layout generator: working out a terminal, stands and taxiways for any set of runways.

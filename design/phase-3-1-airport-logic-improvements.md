# Phase 3-1: airport logic improvements

> [!summary] In short
> The new demo is an airport that people can interfere with. Users get controls that disrupt normal operations, and the demo shows how well the airport recovers. There is no score. Before building it, the `airport` crate needs to model more than the runway. Part 1 gives flights a full life: approach, landing, gate, turnaround, taxi and take-off. It also makes runway layout matter. Part 2 adds fuel, weather, separate stops and rush hours. All of it stays inside `Airport::apply`, so it stays deterministic and the Raft code should not need to change.

**Status: draft, updated with the answers in section 8.** No questions are open. Reviewed against commit `c8bcab5`.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page that runs it as WebAssembly. `crates/airport` is a pure state machine with one entry point, `Airport::apply(&Command) -> Vec<Output>`. Time moves only through `Command::AdvanceTime`. This plan changes that crate. It comes before a new browser demo, where people will disrupt an airport and watch it recover.

**Before you start.**
1. Read `AGENTS.md`, then `crates/airport/src/state.rs`, `data.rs` and `separation.rs`, then section 7 of `design/invariants.md`.
2. Read all of this plan once. Later tickets explain why earlier ones are shaped as they are.
3. Run `just ci` and check it passes.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing.
- **Keep it deterministic.** No floats, clocks, hash maps or randomness in the airport. Never silence the lints that ban them.
- **Never panic on input.** Anything a command, scenario or config can cause is rejected. Assertions are only for bugs. An unbounded loop is as bad as a panic: `AdvanceTime` may jump 100 years.
- **Changed state must derive `Hash`**, so it stays in the fingerprint.
- Aviation numbers go in `data.rs`. Tests show their arithmetic, as `rules.rs` does. Never copy the airport's answer into a test as the expected value: work it out from the rules.
- `tests/invariants.rs` must not call the airport's own logic. Write each new rule there a second time, independently.
- Write self-documenting code. Use doc comments on public items, and no inline comments that explain or warn.
- Use Conventional Commits. Adding a required field or an enum variant is a breaking change.

**Stop and ask Harry if** a rule here contradicts another, a test listed as unchanged has to change, or a number marked "Check" turns out to be wrong.

**What has been tested.** AL2's scheduler, and AL7's gaps between two runways, were prototyped on a scratch copy and run against the real tests. The prototype was rough and wasn't kept. Everything else is design only. Expect to find gaps there.

## 1. Where the airport stands today

The airport models the runway and nothing else. A landing is decided at the moment the aircraft crosses the threshold, and the aircraft vanishes once it leaves the runway. A departure appears at the runway, ready to roll.

| Gap | Why it matters in the demo |
|---|---|
| No approach | There is nothing to draw before touchdown, and closing a runway never disturbs a plane that is about to land. |
| No gates or taxiing | Arrivals and departures are unrelated, so delays never carry over from one to the other. |
| No runway positions | Crossings are listed by hand, and twelve runways side by side all count as independent. |
| Wind is twitchy | A wind of 1 knot moving from 179° to 181° turns runway 09/27 round instantly. |

Five things were measured on a scratch copy, using the default aircraft mix:

| Question | Result |
|---|---|
| What if crossing runways could alternate? | A flooded X rises from 60 to 76 movements an hour. An earlier, rougher test of three runways also showed no loss. |
| Is one runway for landings and one for take-offs better? | No. Two flooded parallels handle 88 an hour split, against 123 mixed. |
| Are two close parallel runways worth having? | Yes. A flooded pair handles about 80 an hour, against 60 for one runway and 123 for two far apart. |
| Does the size of the clock step change the result? | Yes, today. 55 of 60 disrupted runs changed with the tick. With AL2's design none did. |
| How many gates does an airport need? | With a 60-minute turnaround, 30 arrivals an hour keep at least 30 gates full. |

## 2. Decisions this plan makes

| Decision | Choice | Why |
|---|---|---|
| When a landing is decided | At the start of final approach, about 2½ minutes out for an A320 | It matches the 6 nautical mile final the separation rules already use. |
| Drawing approaches | From the airport's own state | Replaces the earlier idea of running a second copy of the airport 4 minutes ahead. |
| What can break an approach | The runway becoming unusable, arrivals being stopped, or an emergency needing the slot | An ordinary flight never bumps another. |
| Gates | Optional. An airport with no `ground` section behaves as it does today | Existing scenarios and tests keep working. |
| What users control on the ground | The number of gates, before and during a run | Enough to cause a jam. More controls can come later. |
| Turnaround time | One fixed time for every aircraft | Simple to begin with. |
| Misuse | Any command, in any order, is applied or rejected. It never breaks the airport | Users are expected to try to disrupt it. |
| Closing a runway | Every closure has a reopening time | An airport that never reopens isn't much of an airport. |
| No runway a plane can use | The plane diverts, emergencies included | Simple, and nothing circles for hours. |
| Running out of fuel | Never happens. A plane diverts or declares an emergency first | The demo is about recovery. |
| Landing and take-off runways | A setting per runway: landings, take-offs or mixed. Mixed is the default | Splitting costs capacity, so it should be the user's choice. |
| Randomness | None in the airport. Anything random arrives in a command | Keeps replicas identical. |
| Clock steps | The airport steps from one decision to the next, whatever the tick | A speed control can't change the outcome. |
| Positions | Whole metres, using the existing sine table | Floats are banned. |

## 3. The life of a flight

```mermaid
stateDiagram-v2
    [*] --> Holding: landing requested
    Holding --> Approach: slot found
    Approach --> Landed: crosses threshold
    Approach --> Holding: goes around
    Approach --> Diverted: no runway to use
    Holding --> Diverted: no runway, or waited too long
    Landed --> WaitingForGate: no gate free
    Landed --> Gate: gate free
    WaitingForGate --> Gate: gate frees up
    Gate --> TaxiOut: turnaround done
    TaxiOut --> RunwayQueue: reaches the runway
    RunwayQueue --> Departed: slot found
    Departed --> [*]
    Diverted --> [*]
```

The landing flight and the departing flight keep separate identifiers, as in real life. They are the same aircraft, joined by the turnaround.

## 4. What changes in the interface

These are suggested shapes, added by the tickets in section 6. Every new field has a default, so today's scenario files still load. The one exception is `reopens_ms`, which is required so that no closure can be open-ended.

```rust
pub struct RunwayConfig {
    // existing fields, plus
    pub centre_m: Option<(i32, i32)>,
    pub mode: RunwayMode,               // Mixed, Landings, TakeOffs
}

pub struct GroundConfig {               // AirportConfig.ground: Option<GroundConfig>
    pub terminals: Vec<Terminal>,       // name, position_m, gates
    pub turnaround_ms: Ms,
}

pub enum Command {
    // existing commands, plus
    RequestLanding { /* existing */ onward: Option<Onward>, hold_ms: Option<Ms> },
    CloseRunway { /* existing */ reopens_ms: Ms },
    SetRunwayMode { runway: String, mode: RunwayMode },
    SetGates { terminal: String, gates: u16 },
    SetWind { /* existing */ gust_kt: Option<u16> },
    GroundStop { /* existing */ scope: StopScope },             // All, Arrivals, Departures
    SetConditions { visibility: Visibility, surface: Surface },
}

pub enum Output {
    // existing outputs, plus
    ApproachStarted { flight, runway, at_ms, lands_ms },
    WentAround { flight, runway, at_ms, reason },
    WaitingForGate { flight, at_ms },
    Parked { flight, gate, at_ms },
    PushedBack { flight, gate, runway, at_ms, reaches_runway_ms },
    Cancelled { flight, at_ms },
    GatesChanged { terminal, gates, at_ms },
    RunwayModeChanged { runway, mode, at_ms },
}
```

Each output that starts a movement also says when it ends, so the demo can animate it without guessing.

## 5. Build order

| Step | Ticket | What you have afterwards |
|---|---|---|
| 1 | AL1 | A flight's place in the queue is separate from when it can move. |
| 2, 3 | AL2, AL3 | Planes fly an approach, and go around or divert when something goes wrong. Closures end by themselves. Tick size no longer changes the result. |
| 4 | AL4 | Runways and terminals have positions. |
| 5, 6 | AL5, AL6 | Gates, taxiing and turnarounds. Delays carry over. |
| 7, 8 | AL7, AL8 | Crossing and parallel runways behave properly, with a mode for each runway. |
| 9 | AL9 | Wind changes are realistic. **Part 1 ends here. Enough to start the demo.** |
| 10 to 13 | AL10 to AL13 | Separate stops, fuel, weather and rush hours. |

## 6. Tickets

Names in code are suggestions unless a rule depends on them. "Today" means commit `c8bcab5`.

### Part 1: the core

#### AL1. Separate "when it asked" from "when it can move"
*Needs: nothing · Small*

**Why.** `Flight::ready_ms` does several jobs in `state.rs`. It orders the queue, sets the earliest move, starts the delay count and starts the hold limit. A plane that goes around (AL3) can't land for a while, but must keep its place, its delay count and its deadline.

**Build.** Give `Flight` four fields in place of one:

| Field | Meaning | Changes later? |
|---|---|---|
| `filed_ms` | The clock when the request arrived | Never |
| `asked_ms` | `max(earliest_ms, filed_ms)`. Orders the queue, starts the delay and the hold limit | Never |
| `ready_ms` | It can't move before this. Starts equal to `asked_ms` | Yes, AL3 raises it |
| `seq` | Its tie-breaker in the queue | Only when an emergency is declared, as today |

- `QueueKey` becomes `priority, asked_ms, seq`.
- `perform`, `hold_deadline`, `divert_overdue` and invariants A3 and A10 use `asked_ms`.
- `QueuedFlight::ready_ms` in the snapshot keeps its name and reports `asked_ms`.

**Done when.** Every existing test passes unchanged.

#### AL2. Approaches
*Needs: AL1 · Large. The hardest ticket here*

**Why.** Today a landing is decided as the plane crosses the threshold, so there is no approach to draw or to interrupt. This ticket makes the airport commit to a landing when the plane starts its final approach.

**The approach.** It lasts `gap_ms(final_approach_nm, approach_speed_kt)`. For an A320 on a 6-mile final that is 157,665 ms.

**New state.**
- `RunwayState::approaches`: the landings this runway has committed to, in time order. Each holds the flight, `lands_ms`, and the end it is landing on.
- `FlightStatus::Approach(runway)`. A flight is in the queue or in one approach list, never both.
- Two values worked out once in `Airport::new`: the longest approach of any aircraft type, and the longest gap between any pair of types and kinds on any runway.

**Replace the scheduler.** `Claim`, `sealed`, `gap_behind`, `runway_time` and `schedule` all go. The new one builds a plan for each runway every time it runs. Only approaches already started are kept between runs.

```text
advance_time(now):
    floor = clock
    loop:
        clock = floor
        next = schedule(floor)          # the next moment something will be decided
        divert_overdue()
        if next exists and next <= now: floor = next
        else: break
    clock = now
    perform every committed landing due by now
    divert_overdue()

schedule(floor):                        # clock == floor
    if any ground stop: return none
    horizon = clock + longest_approach
    limit   = horizon + longest_gap
    plan[r] = last arrival, last departure and committed landings on r, in time order
    for each flight in queue order:
        if ordinary and asked_ms > limit: note(clock + longest_gap); stop
        if ordinary, not on its first walk, and its (kind, type) is closed:
            note(clock + longest_gap); skip
        (r, t) = the active, long-enough runway with the earliest time; ties go to the first listed
        if none, or t is past its hold deadline: skip. It claims nothing
        if ordinary and t > limit: close its (kind, type); note(clock + longest_gap); skip
        start = t - approach for a landing, t for a take-off
        if start <= clock:
            landing:  commit it, emit ApproachStarted
            take-off: remove it from the queue, perform it at t
        else: note(start)
        add (t, kind, type) to plan[r]  # whether or not it was decided
    return the earliest noted time
```

**The earliest time for a flight on one runway.**
1. Start from the latest of `ready_ms`, `floor`, the end of any inspection, and `busy_until` of each crossing runway.
2. For a landing, also at least `floor + approach`, except on the flight's first walk (`floor == filed_ms`).
3. Compare with every slot in the plan. It must be either far enough behind that slot, or far enough ahead that the slot isn't delayed. If it is neither, move it to just behind that slot.
4. Repeat step 3 until nothing moves it. Time only goes up, so this ends.

**Rules that are easy to get wrong.**
- **Record undecided slots too.** They protect flights further forward in the queue from those behind.
- **Check every slot, not just the neighbours.** Wake from a landing still applies across a take-off in between.
- **The first-walk exception** covers flights that give less notice than an approach takes. They count as already on final. It keeps the hand-worked numbers in `rules.rs`.
- **Closing a (kind, type)** is safe because plans only gain slots during the ordinary part of the walk, so a later flight of the same kind and type can't do better. Without it, a long queue makes the walk far too slow. AL3 and AL5 each change when this is safe, and say how.
- **`ApproachStarted::at_ms` is never before `floor`.** For a flight on its first walk the approach would have started earlier, so report `floor`.
- **A mayday landing's slot** needs its runway time plus the inspection behind it, as `gap_behind` does today.
- **Emergencies break approaches.** An emergency landing ignores ordinary committed landings when finding its time, except those due at or before the moment it would start its own approach. Those have already landed. When it commits, any ordinary landing too close to it goes around. Emergency take-offs never break an approach.
- **Only `AdvanceTime` starts approaches or moves planes.** Other commands may only break an approach.
- **Landings and take-offs are performed in time order**, so `last_arrival` and `last_departure` are always the latest.

**Breaking an approach, in this ticket.** The plane goes back in the queue with the same `asked_ms` and `seq`, and emits `WentAround`. It may start again at once. AL3 adds the delay. Break approaches when the runway stops being active or changes end, when a ground stop starts, or when a landing ahead becomes a mayday and its inspection would cover them. `DeclareEmergency` must work for a flight on approach. That flight keeps its slot.

**The property to aim for: tick size must not matter.** Stepping from decision to decision means the same commands at the same times give the same outputs however often the clock ticks. Today they don't: in a scratch test, 55 of 60 disrupted runs changed with the tick. With this design none did, across ticks of 1 s, 7 s, 60 s and none at all. A speed control in the demo then can't change the outcome.

**Worked examples.** One runway, A320s, requests filed at time 0, times in ms:

| Case | Expected |
|---|---|
| A lands from 600,000 | Approach starts 442,335, lands 600,000 |
| D departs from 590,000, A lands from 600,000 | D goes at 590,000. A's approach starts 472,335 and it lands at 630,000 |
| Ground stop from 0 to 300,000, A lands from 100,000 | Approach starts 300,000, lands 457,665 |
| A lands from 300,000, E from 330,000, E declares mayday at 200,000 | At 200,000 A goes around and E starts its approach. E lands 357,665. Inspection runs to 1,307,665, when A lands |

The last case must be a test of its own. In a scratch run, the random checker missed this rule being broken for the first 60 seeds.

**Tests.** A prototype of this design gave these results on `tests/rules.rs`:
- **52 of 67 pass unchanged**, including every hourly rate and wake gap. If yours break, the design has drifted.
- **5 fail only because there is an extra `ApproachStarted` output:** `a_departure_waits_for_the_arrival_to_turn_off`, `a_flight_cannot_move_before_it_asked`, `a_pan_pan_can_be_upgraded_but_a_mayday_cannot_be_downgraded`, `a_request_for_the_past_is_ready_now`, `no_inspection_when_the_airport_sets_none`.
- **8 change because a delayed plane must now fly its approach:** `a_new_runway_waits_for_the_crossing_one_to_clear`, `an_aircraft_waits_for_a_runway_long_enough`, `every_runway_out_of_limits_stops_the_airport_until_the_wind_drops`, `movements_resume_only_when_every_ground_stop_is_lifted`, `nothing_moves_during_a_ground_stop`, `nothing_moves_on_a_closed_runway`, `overlapping_closures_are_lifted_separately`, `turning_the_runway_round_does_not_reset_separation`. Work the new numbers out by hand.
- **`the_tick_is_part_of_the_run` reverses.** Both ticks now give the fine-tick order. Rename it, and correct the module docs in `state.rs` that say the tick matters.
- **`the_demo_never_sends_a_command_that_is_refused` passes but is slow in a debug build.** Check how long the suite takes.

In `tests/invariants.rs`, teach the checker, without calling the airport's own code, that every landing follows its own approach, to the same runway end and at the promised time; that an approach is full length unless the flight gave short notice; and that the "emergencies first" bound for a landing includes flying the approach.

Add a test that runs random scenarios at several tick sizes and compares the outputs. Compare them sorted, or fix an order for outputs at the same instant.

**Speed.** The prototype took 2 to 30 µs per 1-second tick in a release build. Today's code takes 0 to 4 µs. Much worse than the prototype means the closing rule is wrong.

**Done when.** The tests above pass, 5,000 random seeds pass (`AIRPORT_SEEDS=0..5000`), and tick size makes no difference.

#### AL3. Go-arounds and closures
*Needs: AL2 · Medium*

**Build.** Going around costs time, closures end by themselves, and planes with nowhere to land divert.

**Go-arounds.**
- `ready_ms` becomes the time it went around plus `GO_AROUND_MS` (12 minutes). `asked_ms` and `seq` don't change.
- If it can't be back before its hold deadline, it diverts at once with `DivertReason::HoldLimit`.
- **Fix AL2's closing rule.** A plane that went around has a `ready_ms` later than its `asked_ms`, so planes behind it may be able to land sooner. Only a flight whose `ready_ms` equals its `asked_ms` may close its (kind, type).
- `WentAround` gains a reason: `RunwayClosed`, `RunwayChanged`, `Stopped`, `Emergency` or `Inspection`.
- A plane that has crossed the threshold always finishes its landing. One broken approach doesn't affect the others.

**Closures.**
- `CloseRunway` gains a required `reopens_ms`. `RunwayState::closures` becomes a map from `Reason` to reopening time. `RunwayClosed` reports the time.
- Reject a time that isn't after the clock, or is more than 24 hours ahead, with `RejectReason::InvalidTime`.
- Closing again for the same reason replaces the time. The same time again changes nothing and says nothing.
- A closure ends at exactly its time and emits `RunwayOpened`. `OpenRunway` can still end it early.
- Reopening times join the loop in `advance_time`: the next moment is the earlier of the next decision and the next reopening.
- `policy::maintenance` now sends one command for each closure, not two.

**No runway to use.**
- A runway is usable for a plane if it has no closures, its crosswind is within limits, and it is long enough. An inspection doesn't make a runway unusable.
- An arrival with no usable runway diverts with a new `DivertReason::NoRunway`. This includes emergencies.
- For planes that are holding or on approach, this happens as soon as the last usable runway goes. They emit `Diverted` only, not `WentAround`.
- A plane still on its way (`asked_ms` in the future) is checked when the clock reaches `asked_ms`. That time joins the loop too.
- Departures wait.

**At one instant, do things in this order:** runways reopen, planes with no runway divert, then `schedule` runs. A runway that reopens at the moment a plane arrives can take it.

**Tests that change.** `an_emergency_never_diverts` and `every_runway_out_of_limits_stops_the_airport_until_the_wind_drops` no longer describe the rules. Tests and generators that close a runway need a reopening time. The random checker says a diversion is always at the hold limit and never an emergency, so update that too.

**Done when.**
- There is a test for each go-around reason.
- On two runways with an A320 due on each at 300,000, closing one at 200,000 makes its plane go around and land on the other at 920,000.
- Closing every runway diverts every plane holding or on approach. A flight due after the reopening time still lands. Take-offs resume at exactly the reopening time.
- Results still don't depend on the tick.

#### AL4. Positions
*Needs: nothing · Medium*

**Build.** `RunwayConfig` gains `centre_m: Option<(i32, i32)>`. From positions, work out which runways cross and how far apart parallels are. Put this in a new `layout.rs`.

**Axes.** Metres, `x` east and `y` north. Heading 0 is north and 90 is east, as today. No floats: use `SIN_E4`, extended to all angles.

**Formulas.** For centre `(cx, cy)`, heading `h`, length `L`:
- Half-length vector: `(sin h × L / 20,000, cos h × L / 20,000)`, with `sin` and `cos` scaled by 10,000. Use `i64` and round towards zero.
- The `low` end's threshold is the centre minus that vector, because a plane using `low` flies along `heading_deg`. The `high` end's threshold is the centre plus it.
- Two runways cross if their segments share any point, touching included. Use the standard orientation test with integer cross products.
- Headings are near-parallel if they differ by 15° or less, ignoring which way round the runway is. So 5° and 178° are 7° apart.
- The spacing of a near-parallel pair is the distance from one centre to the other runway's centreline. Work it out from each side and take the smaller, so order doesn't matter.

**Rules.**
- Either every runway has a position or none does.
- With positions, crossings are worked out, and a non-empty `crossings` list is a `ConfigError`. Without them, today's list is used.
- Positions must be within 20,000 m of the origin.
- Until AL7, only crossings have any effect.
- The runway editor, later, should keep parallel runways at least 210 m apart. The airport accepts less.

**Example.** The demo airport, with 09L/27R centred at (0, 700), 09R/27L at (0, −700) and 18/36 at (500, 0). Runway 09L runs from (−1950, 700) to (1950, 700), and 18 from (500, 1200) to (500, −1200). 18/36 crosses both others. The parallels are 1,400 m apart.

**Done when.** The demo airport with those positions has the same crossing masks as its hand-written list, and random pairs give the same answer in either order.

#### AL5. Gates and taxiing
*Needs: AL3, AL4 · Large*

**Build.** A new `ground.rs` holding what happens between landing and take-off. It is on only if the config has `ground`. Without it, nothing changes.

**Config.** `GroundConfig { terminals, turnaround_ms }` and `Terminal { name, position_m, gates }`.
- Between 1 and 8 terminals, with unique, non-empty names and between 1 and 200 gates each.
- `turnaround_ms` is from 1 minute to 24 hours. The default is 60 minutes.
- `ground` needs runway positions.

**Taxi time.** The distance is the difference in `x` plus the difference in `y`. The time is `(metres × 3,600,000) / (TAXI_KT × 1,852)` ms, rounded up. At 15 knots, 700 m takes 90,713 ms. Departures add `START_UP_MS` (4 minutes) at pushback.

**Arrivals.**
1. When the plane is clear of the runway (`vacated_ms`), it takes the free gate with the shortest taxi from the runway's centre. Ties go to the terminal listed first, then the lowest gate number.
2. The gate is taken from that moment. `Parked` is emitted when it arrives.
3. If no gate is free, emit `WaitingForGate`. The plane joins one first come, first served line for the whole airport. It never blocks a runway.
4. When a gate frees up, the first plane in line takes it and taxis from the runway it landed on.
5. The plane stays for `turnaround_ms`, then leaves and frees the gate. Until AL6, it then disappears from the simulation.

**Departures.**
1. With `ground`, a departure's `earliest_ms` is when it leaves its stand. Unlinked departures start from a remote stand at the first terminal and use no gate.
2. At pushback it is given a runway: the active, long-enough one with the smallest total of taxi time plus 60 s for each departure already given that runway and not yet gone. Ties go to the first listed.
3. It joins the queue with `asked_ms` and `ready_ms` set to when it reaches the runway, and it may only use that runway.
4. If its runway stops being active, choose again and add the taxi time between the two runways' take-off ends. If none is active, it waits and chooses when one is.
5. If no runway is active at pushback time, it stays where it is until one is.
6. **Fix AL2's closing rule again.** Departures are now tied to a runway, so close by kind, type and given runway.

**Changing gates.** `SetGates { terminal, gates }`, from 0 to 200, emits `GatesChanged`. Gate number `n` is open if `n <= gates`. A plane at a gate that closes stays until it leaves, and the gate then stays shut. An unknown terminal, or too many gates, is rejected.

**Time.** Parking, leaving and pushback times join the loop in `advance_time`. With `ground` on, so does the next committed landing. Otherwise a long clock step could perform a landing and only then find that its parking time has already passed.

At one instant: runways reopen, planes park, planes leave gates, waiting planes take gates, planes with no runway divert, then `schedule` runs.

**Done when.**
- With two gates, the third arrival lands, waits, and takes a gate at the moment the first plane leaves.
- Setting gates to 0 parks nobody new, and raising it again clears the line in order.
- An airport without `ground` gives exactly the same outputs as before this ticket.
- Results still don't depend on the tick.

#### AL6. Turnarounds
*Needs: AL5 · Medium*

**Why.** This is what makes delays spread. A late arrival now means a late departure.

**Build.** `RequestLanding` gains `onward: Option<Onward { flight, earliest_ms }>`. The same aircraft leaves as that flight.

**Rules.**
- The onward identifier is reserved when the landing is accepted. It counts as accepted and gets its own `Accepted` output. If it is already used, reject the whole request and change nothing. At an airport without `ground`, reject with a new reason.
- It pushes back at the later of `earliest_ms` and the end of its turnaround, and holds its gate until then. Emit `PushedBack`.
- Its delay counts from when it would have reached the runway had it pushed back at `earliest_ms`. This needs one more field on `Flight`, `due_ms`. For every other flight `due_ms` equals `asked_ms`.
- If the arrival diverts, emit `Cancelled` for the onward flight and count it in a new `Stats::cancelled`.
- Declaring an emergency for a flight that hasn't pushed back is rejected with `UnknownFlight`.

**Traffic.** Add an option to `TrafficParams`, off by default, that links flights. When on, each arrival has an onward flight due 60 to 90 minutes after it asks to land. Unlinked departures are generated only for the first hour. When off, `generate` must give exactly the traffic it gives today for the same seed, so don't draw any extra random numbers.

**Done when.** A one-hour stop on landings makes later departures late by an amount worked out by hand in a test, and a diverted arrival cancels its onward flight.

#### AL7. Runways that affect each other
*Needs: AL2, AL4 · Medium*

**Why.** Today crossing runways are never used together, so an X is no better than one runway. Parallels never affect each other, however close they are.

**Build.** Give each pair of runways a relation, and use it to find the gap between a movement on one and a movement on the other.

| Relation | When | Landing then landing | Take-off then take-off | Landing then take-off | Take-off then landing |
|---|---|---|---|---|---|
| Crossing | Segments meet | Runway time | Runway time | Runway time | Runway time |
| Close | Near-parallel, under 760 m | Approach gap | Departure separation | 0 | Time to fly 2 nautical miles |
| Medium | Near-parallel, 760 to 1,034 m | Approach gap | 0 | 0 | 0 |
| Independent | Everything else | 0 | 0 | 0 | 0 |

- **Runway time** is how long the first plane occupies its runway, plus the inspection after a mayday landing. That keeps today's decision that an inspection also blocks a crossing runway.
- **Approach gap** and **departure separation** are today's functions, for the same pair of aircraft. They leave out runway time. This is the point of close parallels: a plane rolling out on one doesn't block the other.
- **Time to fly 2 nautical miles** uses the landing plane's approach speed. It is 52,555 ms for an A320.
- Crossing wins if a pair is both crossing and near-parallel. Without positions, pairs in `crossings` are crossing and all others are independent.

**In the scheduler.**
- A flight's earliest time must respect the slots in every runway's plan, not only its own. Use the gap for that pair of runways, in both directions.
- An emergency breaks approaches on related runways too, by the same test.
- The longest gap from AL2 must cover these gaps too.
- Every open runway within its wind limits is active. The search for the best set in `reconfigure` goes away, and so does `busy_until` for crossings.

**Expected rates.** These come from the AL2 prototype. Conditions: the default mix, 100 arrivals and 100 departures an hour, 4 hours, seeds 0 to 9, all runways 3,500 m, no hold limit. Allow 3 an hour either way.

| Layout | Movements an hour |
|---|---|
| One runway | 60 |
| Two crossing | 76 |
| Two close parallels | 80 |
| Two medium parallels | 104 |
| Two independent parallels | 123 |

Wind for these runs: from 135° at 8 knots, with parallels on heading 90 and the crossing runway on heading 180.

**Not prototyped.** Emergencies breaking approaches on a related runway, and three or more related runways on the new scheduler. Test both carefully.

**Done when.** The rates match, `crossing_runways_are_never_used_together` is replaced by tests of the table, and the random checker covers every relation, including "emergencies first" across runways.

#### AL8. Runway modes
*Needs: AL5, AL7 · Small*

**Build.** `RunwayConfig::mode`, which is `Mixed` by default, `Landings` or `TakeOffs`, and a `SetRunwayMode` command that emits `RunwayModeChanged`.

**Rules.**
- A flight's earliest time on a runway is "none" if the mode doesn't allow it. Emergencies may use any runway long enough.
- A change never breaks an approach already under way.
- A departure given a runway that stops allowing take-offs chooses again, as in AL5.
- If no runway accepts landings, arrivals hold and divert at their hold limit. They don't divert at once, because the runways are still usable. The airport doesn't override the user.

**Done when.** With AL7's conditions, two independent parallels split into one landing and one take-off runway handle about 88 an hour, and two close parallels about 79.

#### AL9. Steadier wind
*Needs: AL7 · Medium*

**Why.** Today a runway turns round on any change of sign in the headwind, however small.

**Build.** `SetWind` gains `gust_kt: Option<u16>`. A gust below the wind speed is rejected with `InvalidWind`. Crosswind limits and tailwinds use the gust when there is one.

**Rules.**
- A runway keeps its end until the tailwind there is above 5 knots, then changes to the other.
- Runways within 15° of each other always face the same way. The first listed decides, and each of the others uses the end nearest that direction.
- When a runway changes end, approaches already under way carry on if their tailwind is 10 knots or less and the crosswind is within limits. Otherwise they go around with `RunwayChanged`. This replaces AL2's rule that any change of end breaks an approach.
- While an approach to the old end remains, nothing may be planned ahead of it on that runway. New movements go behind the last one.
- Compare whole numbers scaled by 10,000, as `components` gives them. Exactly 5 knots doesn't change the end, and exactly 10 doesn't break an approach.

**Done when.** On runway 09/27, wind moving between 179° and 181° at 1 knot changes nothing. Wind moving from 090° at 10 knots to 270° at 10 knots turns it round once and lets a plane on approach finish. At 11 knots that plane goes around.

### Part 2: more variety

These are less settled than Part 1. Check the numbers with Harry before merging.

#### AL10. Separate stops
*Needs: AL5 · Small*

**Build.** `GroundStop` gains a scope: `All`, `Arrivals` or `Departures`. `All` is the default, so old scenarios still load.

**Rules.**
- `schedule` no longer returns early during a stop. It skips the flights the stop covers.
- A stop is still tracked by reason. The same reason with a new scope replaces the old one. A lift names only the reason.
- Stopping arrivals breaks ordinary approaches and starts no new ones. Runways stay usable, so planes hold and divert only at their hold limit.
- Emergencies may land during any stop, and their approaches aren't broken. This changes today's rule.
- Stopping departures also stops pushbacks, so planes stay at their gates and gates fill up.

**Done when.** There is a test for each scope, and stopping departures at an airport with few gates makes arrivals wait for a gate.

#### AL11. Fuel
*Needs: AL3 · Medium*

**Build.** `RequestLanding` gains `hold_ms: Option<Ms>`, how long this plane can hold. Without it, the airport's `max_arrival_hold_ms` applies. The traffic generator can draw it from a seeded range, off by default.

**Rules.**
- A holding plane diverts when its time runs out, as today.
- A plane that goes around and can't be back before its time runs out now declares a pan-pan and rejoins with priority, instead of diverting. This replaces AL3's rule. It has used the fuel it would have needed to go elsewhere.
- It is a pan-pan rather than a mayday because a mayday shuts the runway for inspection, which makes no sense for low fuel.
- If there is no usable runway, it still diverts. No plane ever runs out of fuel.

**Done when.** Closing one of two runways with a low-fuel plane on final makes it declare a pan-pan and land on the other ahead of ordinary traffic.

#### AL12. Visibility and wet runways
*Needs: AL3 · Medium*

**Build.** A `SetConditions { visibility, surface }` command, with `Good` or `Low`, and `Dry` or `Wet`.

**Rules.**
- Low visibility raises the minimum distance between landings from 3 nautical miles. A wake gap that is already larger doesn't change.
- A wet runway adds to the time a landing occupies it, and multiplies the length each aircraft needs.
- When conditions get worse, approaches now too close together go around. Otherwise the gap assertion in `perform` would fail on landings planned under the old rules.
- The longest gap from AL2 must be worked out again when conditions change. A value that is too small makes the scheduler skip flights it shouldn't.
- An aircraft that needs more runway than any has when wet counts as having no usable runway, so AL3 applies.

**Numbers.** None are sourced yet. Starting points to check: 6 nautical miles in low visibility, 10 extra seconds and 15% more length when wet.

#### AL13. Rush hours
*Needs: AL6 · Small*

**Build.** `TrafficParams::hourly_weights: Vec<u32>`. For each flight, pick an hour in proportion to its weight, then a time within that hour. The total number of flights doesn't change. This touches `traffic.rs` only.

**Rules.** An empty list must give exactly today's traffic for the same seed. A list that is all zeros, or shorter than the window, is a bug in the caller, so assert.

## 7. Numbers, tests and knock-on effects

### Numbers to enter in `data.rs`

| Value | Use | Where it comes from |
|---|---|---|
| Turnaround, every aircraft | 60 min | A choice, between EUROCONTROL's 2022 medians of 52 min for medium aircraft and 106 min for heavy ones, weighted to the default mix |
| Go-around before landing again | 12 min | A study of large European airports found medians of 11.5 to 16.5 min |
| Parallel runway spacing | 760 m and 1,035 m | ICAO figures, as given by IVAO. Check against the original. |
| Landing's distance when a take-off starts on a close parallel | 2 nautical miles | FAA Order 7110.65, 5-8-4 |
| Tailwind before changing ends | 5 kt | ICAO Doc 4444 noise-abatement limit, as quoted by IFALPA |
| Tailwind limit on approach | 10 kt | **Assumption. Check.** |
| Taxi speed and start-up time | 15 kt and 4 min | **Assumption. Check.** |
| Longest closure | 24 hours | A choice |

### Tests for the whole plan
- **Recovery.** Send a random storm of every disruptive command, undo them all, and check that every flight finishes and the queues, approaches and waiting lines empty. Start it in AL3 and extend it with each new command.
- **Tick size.** Start it in AL2 and run it after every ticket.
- **The random generator** in `tests/invariants.rs` must send each new command, including bad values, and `no_command_can_crash_the_airport` must cover extreme ones.

### Invariants
Update `design/invariants.md` with the ticket that changes each rule. These existing entries change: A2, A3, A4, A7 to A10, A19 to A28, A30 and A31. Number new ones from A37:
- Committed landings on a runway are in time order and far enough apart.
- Every approach is to an active runway and due after the clock.
- Each aircraft is in exactly one stage, and each gate holds at most one aircraft.
- No plane waits for a gate while one is free and open.
- No plane is holding past its `asked_ms`, or on approach, without a usable runway.
- Every closure ends after the clock.
- No onward flight leaves before its turnaround ends.
- `accepted` equals landed, departed, diverted, cancelled and not yet finished added together.

### Outside the `airport` crate
- **`raft` and `node`:** change nothing but test code that builds a changed command. The checkers compare replicas with a single airport, not with the aviation rules. The replica demo will probably come off the site for now, but its code and tests stay and must pass.
- **`cli`:** `describe` in `main.rs` needs a line for each new output.
- **`web`:** add the new outputs to the `Output` type in `sim.ts`. `timeline.ts` can ignore those it doesn't draw. Its count of waiting flights assumes a diversion happens at the hold limit, which AL3 changes.
- **`design/design-proposal.md`:** it limits the aviation to four aspects and says crossing runways are never used together. Update it in AL7.

## 8. Questions and answers

| Question | Answer |
|---|---|
| Can a plane run out of fuel? | No. It diverts, or declares an emergency and lands first. |
| Is there a score? | No. Users disrupt the airport, and the demo shows it recovering. |
| Does the Raft demo need gates? | Not a concern. It will probably come off the site for now. |
| Are close parallels treated as one runway? | Only for wake. AL7 has the corrected rule. |
| What do users control on the ground? | The number of gates. Turnaround time is fixed. |
| What if every runway is shut? | Everything in the air diverts. Closures always have a reopening time. |
| GitHub tickets? | Not needed. |

### Why close parallel runways exist

- **They are common.** A 2015 study counted 28 pairs at US airports. San Francisco's are 750 feet (about 230 m) apart.
- **They still add capacity.** Wake ties the two runways together, but a plane rolling out on one doesn't block the other. One can take landings while the other takes take-offs.
- **They need far less land** than a second runway a kilometre away, and one can stay open while the other is repaired.
- **They are worth less than two distant runways**, and some airports get little from them. The same study says Dubai ran its close pair mostly as a single runway.

## 9. Left out on purpose

- Climb rates, air routes, crews and passengers.
- Reordering the queue to group similar aircraft.
- Planes crossing active runways while taxiing, and taxiway jams.
- Approach paths that converge without the runways crossing.
- Limits on how fast planes may push back.

## 10. Finished when

- Part 1's tickets are done and `just ci` passes.
- The tick size never changes a result.
- A seeded day runs the same natively and in the browser.
- Closing one of two runways with a plane on final makes it go around, land later and leave late on its next flight, all visible in the outputs.
- The recovery test passes for thousands of seeds.

Next comes the live session that lets the browser step the airport and send commands, then the isometric view.

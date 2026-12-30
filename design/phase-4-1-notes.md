# Phase 4-1: notes from building it

What was decided while building `phase-4-1-presets.md`, where the design left a choice open, and every
number that was tuned.

## How it was built

- **Branch.** `phase-4`, as asked, not `phase-4-1`, rebased onto `main` once T1 to T11 were built. No
  pull request was opened.
- **Commits.** One for each ticket, one for each airport that changed in T11, and fixes for what the
  long runs and the review of the finished work found.
- **Tests.** The design puts three hours at each real airport in `just ci`. `main` has since moved every
  simulation to `just sims`, so they run there.

## Choices

**T1, the data**
- `SURROUNDINGS` has no code to match an airport by. A test checks the order instead: each fence must
  go round its own airport's runways.

**T2, the ground**
- Each terminal stands at the middle of its own stands.
- A departure that no arriving plane brings waits in the shared parking. When the parking is full,
  planes stand in line beyond the last row and then in further rows, which may be on grass.
- A queue goes back along the shortest way to the nearest gate, then on along the taxiways, then
  straight on.
- Where a landing leaves its runway is worked out in one place, `airport::layout::exit_point`.

**T3, runway modes**
- A runway that goes on standby finishes the approaches already under way. It is still open, so it
  doesn't count as closed.
- An arrival that only a standby runway could take holds, up to its limit, in case the runway comes
  into use. So when Gatwick closes its runway, planes on approach go around and land on the other one.
  An onward flight that couldn't take off again is refused as `no_suitable_runway`.
- The taxi table replaces both the straight measure and 3-4's detour.
- A displaced threshold may be at most half the runway.
- A runway in a plan turns round only for its own tailwind.

**T4, plans and winds**
- Plans are scored on the steady wind, and their tailwind and crosswind limits are checked on gusts.
- The plan is looked at again after every command and every whole minute.
- Setting a runway's mode by hand stops the planning for the rest of the session.

**T5, surprises**
- If no other usual wind is more than 60° away, any other one is used.
- A shift that would end during a storm ends when the storm lifts.
- Pressing Close runway with nothing left to close says "Every runway in use is already closed".

**T7, drawing**
- M5 lets a forced take-off roll pass over any runway, not only one that crosses its own, because a
  plane cleared before it has lined up starts its roll from wherever it is.
- "Airport" fits the runways, buildings and aprons. "Gates" fits the busiest terminal's stands.
- Planes are drawn at most 72 m wide.

**T8, surroundings**
- A far place's name stands 800 m outside the fence.
- The ground is one mesh, drawn first and without a depth test, because its layers flickered.

**T9 and T10, the picker**
- The catalogue draws layouts without measuring taxi distances, so that it opens quickly.
- An airport takes 0.1 s (Heathrow) to 0.5 s (O'Hare) to start in the browser. Its first frame comes
  0.8 to 1.3 s after the click without a graphics card.
- If the simulation has stopped, choosing another airport leaves the picker up with the reason.
- Choosing another airport while paused starts it at the last running speed, as "New session" does.
- The top strip's runway use may wrap to two lines, or three at O'Hare and Atlanta.

## Numbers that were tuned

| What | From | To | Why |
|---|---|---|---|
| SFO arrivals a day | 570 | 540 | At 570 a calm day's average delay reached 22 minutes. The limit is 15 |
| Dubai's forced moves | 2% | 6% | Twenty disrupted days: 3.1%, the worst 5.3% |
| Heathrow's, Kennedy's and SFO's forced moves | 2% | 4% | Twenty disrupted days: 2.7%, 3.0% and 2.9%. San Francisco's worst was 7.9% |
| The invented single runway's forced moves | 2% | 3% | Twenty disrupted days: 2.2%, as before this phase. All airports used to share one total, which hid it |

Worst average delay on a calm day, over three seeds: LCY 40 s, ATL 113 s, HKG 116 s, CDG 160 s,
LGW 194 s, DXB 218 s, JFK 316 s, ORD 327 s, LHR 492 s, SFO 685 s. None diverted a plane.

## T11, looking at each airport

Each was played for 100 minutes on Normal at 60× (what ten minutes at 10× shows), then Close runway,
Wind shift, Fog and Mayday were pressed in turn, with pictures of every view. A script also listed
every way that passes another runway's queue, and every way much longer than the straight line.

Each was also laid over OpenStreetMap's data. Runway ends agree to within 25 m, and terminals, main
taxiways, water, motorways and railways stand close to where the map has them, apart from what
section 5 simplifies and Dubai's Terminal 2. The map draws two of Hong Kong's runways longer than the
3,800 m it gives for them.

- **LGW.** Two exits at the west end ran almost on top of each other. They now join.
- **LHR.** Nothing to change.
- **LCY.** Nothing to change. Queues reach back along its only taxiway, as in life.
- **DXB.** Terminal 2 stood 690 m too far east. It has moved, with its taxi lane and the fence round it.
  Its planes go round the end of 12L/30R.
- **ATL.** Planes for and from runway 10 drove through 09L's queue. They now join the inner of the two
  taxiways by the concourses, and planes for 08R and 09L join the outer one early.
- **SFO.** Both 01s shared one taxiway, so each queue stood in the other's way: 01L now has a queue of
  its own beside the runway. 28R and 10L have their own ways too. The west ends of the piers' taxi lanes
  are joined, because planes for the International gates looped back round a pier. US-101 ran under the
  airport, and now goes round it.
- **HKG.** Nothing to change.
- **CDG.** Landings on 27R went down the road where 27L's queue stands. A second road beside it takes
  them.
- **JFK.** Nothing to change.
- **ORD.** Planes for 22L drove through 28R's queue. Each now has a taxiway of its own.

- **SFO, later.** Its first plan took off only on the 01s, which are too short for a B77W or an A388, so
  those stayed at their gates until the wind changed and in the end held every gate. 28L now takes
  departures too, and two tests check that no airport leaves a type behind like that.

## The last long runs

`just play-motion 0..20`, `just play-seeds 100` and `just play-buttons 0..50` passed on all 14 airports,
run in parts side by side. The first of them found two planes that turned too fast, both since fixed.

## What wasn't done

- **T12**, holding short before crossing a runway, is optional and was left out. Planes still cross
  runways in use without looking.
- **60 frames a second** couldn't be measured, because there was no graphics card. A frame takes 16 to
  23 draw calls and at most about 63,500 triangles (Atlanta), inside the limits.
- The design's facts marked **Check** are still its own estimates: the landing lengths, the wind splits at
  Dubai, Hong Kong, Kennedy and San Francisco, and O'Hare's third take-off runway in east flow.

## What to look at first

1. San Francisco, the most changed by hand: its taxiways in T11, and 540 arrivals a day.
2. Dubai on a disrupted day, which has the most forced moves.
3. How the repo should credit OpenStreetMap. Every page that shows an airport carries the credit line,
   and `README.md` says what was traced, but section 9 of the design leaves the licence of the traced
   data to you.

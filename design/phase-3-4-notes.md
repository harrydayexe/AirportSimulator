# Phase 3-4: notes from building it

What was decided while building `phase-3-4-tidy-up.md`, where the design left a choice open.

## How it was built

- **Branch.** The work is on `claude/zealous-mendel-13bxcf`, not `phase-3-4`: the session that built
  it could only write to that branch. It was pushed there so that it wasn't lost with the session,
  and no pull request was opened.
- **Commits.** One for each ticket, except that T2 and T3 share one, because both change the panel,
  the top strip and the plane card.

## Choices

**T2, the side panel**
- A pan-pan that becomes a mayday ends its row and begins a new one.
- Starting a stop again for the same reason, with another scope, adds no row.
- Each disruption has a number, so that its row keeps its place on the page. Rows that have ended are
  kept for 24 hours, as long as the charts go back.
- A row that ended within a minute says "Lasted under a minute".

**T3, the plane card**
- The place is empty while a plane flies in, circles, goes round, waits for a gate or diverts, because
  it has neither a gate nor a runway then.
- "Find a plane" is a magnifying glass with that name for screen readers. The words didn't fit the
  strip at 1,400 pixels.
- The headline is cut after three lines, with the whole of it on hover, so that two long notices don't
  stretch the strip. The label on each runway always has the full words.

**T4, the ring**
- Arrivals take the landing ends in turn and join the ring on that end's side, so that both runways
  are fed.
- A plane that goes around rejoins the ring at the point nearest to it.

**T5, landing rolls**
- Each runway says how far down it jets turn off (`jet_exit_percent`), and the ground how much further
  its taxiways lead than the straight measure (`detour_m`). Both default to what the airport did before.
- A plane that rolls through its exit slows evenly to a fifth of its first speed there. The three older
  presets have no jet exit, but their planes roll through the centre in the same way.

**T6, maydays that stop**
- A stop longer than the airport allows, or any with a pan-pan, is refused as `invalid_time`, the
  reason already given for a closure that is too long.
- The snapshot names the runway end as well as the flight, because the words need it and the end in use
  may change while the plane stands there.
- While the plane is still rolling, the runway is "being inspected" with no time. Giving the time then
  would give away how long the stop will be. The time appears once the plane has moved off.
  The alert read out to screen readers as the plane lands has no time in it either. The debug page
  (`#live`) still shows when the inspection ends.
- Closing a runway while a plane stands on it shows the closure in the headline and on the runway's
  label, because that outlasts the stop. The plane's card still says that it has stopped.
- Stops are whole seconds.

**T7, traffic**
- Rates come from the gates an airport is configured with. Closing gates during a session changes
  nothing.
- An airport that no type can use gets no traffic.
- The debug page still lists the levels by name only, because its form is there before the wasm has
  loaded.

## What was done

T1 to T7, all of them, and nothing in them was left out. A fresh reviewer then compared the whole
change with the design. It found one missed requirement (the alert read out as a mayday lands gave
away how long the stop would be) and some smaller things, which are fixed or explained above.

| Check | Result |
|---|---|
| `just ci`, which includes `just play-seeds 300` | Passes: 768 Rust tests, 71 web tests, every seed |
| `just play-motion 0..50` | No invariant broken; 1.0% of movements were forced blends (1,954 of 193,082) |
| `just play-buttons 0..100` | Passes |
| A calm day of Normal traffic, seeds 1 to 3 on every preset | Nobody diverted |

The two sweeps ran the same tests as the recipes, split over the processor's cores.

## Numbers tuned

None of the design's **Check** numbers was changed. The headline's limit of three lines, and the 110
pixels it starts from at the least, are new and were set by eye.

## What to look at first

1. **The ring.** Close both runways at 20× and watch the planes gather, then open one again.
2. **A mayday that stops.** Press Mayday two or three times at 60×. Two in three stop, with the words
   in the headline, on the runway and on the plane's card.
3. **The top strip at your usual window size.** The long new headline is the tightest fit on the page.

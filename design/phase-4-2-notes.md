# Phase 4-2: notes from building it

What was decided while building `phase-4-2-custom-airports.md`, where the design left a choice open,
and everything that was tuned.

## How it was built

- **Branch.** `phase-4`, as asked, on top of phase 4-1. No pull request was opened.
- **Commits.** One for each of T1 to T7, then T8's fixes.
- **Rust.** T1 and T2 are the appendices as given. The later changes to them are under "Tuned".

## Choices

**T5, addresses**
- A code in capitals, or with its runways in another order, is read as the same design. Any other
  code that the page couldn't have written opens the drawing page on the usual first design, with the
  reason.

**T6, the drawing page**
- **The page holds the design**, not the address. The address is rewritten 0.3 s after the last change,
  because browsers limit how often a page may do that and a held key would go over. Opening the airport
  writes it at once.
- **A drag keeps its hold.** What is picked up stays as far from the pointer as it was, so nothing jumps
  when a drag starts, handles included.
- **Under 5 pixels is a click.** It selects a runway, or clears the selection on open ground.
- **A refused runway leaves its reason** until the next press.
- **Hatching** also covers the ground further out than 2,500 m, where no runway may go either. It is
  faint, and grows stronger while a runway is being drawn or moved.
- **"All airports"** at the top right leads back to the picker. The design had only the menu for that.
- The heading takes the focus when the page opens, for screen readers and the keyboard.
- The whole plan is redrawn on every frame of a drag. With four runways round the large terminal that
  kept to 60 frames a second in a headless browser, so nothing was split up.

**T7, the picker and Edit**
- **Custom** leads to the last design drawn on this visit. Its picture always shows the same one.
- An airport opened again unchanged carries on from where it was. A changed one starts afresh at 08:30
  with the same seed, speed, traffic and surprises.

## Tuned

No number of traffic, turnaround, aircraft mix or wind was changed. Two things were wrong and are fixed:

| What was wrong | Fix |
|---|---|
| The lane east of the parking also led to the inner runway's taxiway. That made the queue for its eastern end turn onto the terminal's own taxiway, where planes pass on their way to the outer runway. | The lane stops at the terminal's taxiway, and the runway's taxiway no longer runs on above the parking. `the_way_to_an_outer_runway_stays_out_of_the_queue_for_the_inner_one` holds it. |
| The "Airport" view fitted runways, buildings and aprons, so the taxiway round the end of an inner runway could lie under the side panel. | It fits the taxiways too at a designed airport. Real airports keep their view. |

Before and after, planes on the ground spent this much of their time within 20 m of another, over ten
hours at one seed. The ten real airports lie between 0.08% and 0.35%.

| Design | Before | After |
|---|---|---|
| `small-long/0.750.1500` | 0.17% | 0.17% |
| `medium-wide/0.670.3000/0.-670.3000` | 0.16% | 0.17% |
| `medium-wide/0.1710.3000/0.670.3000` | 0.22% | 0.17% |
| `large-wide/0.670.3000` | 0.33% | 0.33% |
| `large-long/1500.1790.4000/-1500.750.1500/0.-750.4000` | 0.32% | 0.29% |
| `large-wide/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000` | 0.15% | 0.14% |

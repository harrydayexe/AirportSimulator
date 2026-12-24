# Phase 4-2: notes from building it

What was decided while building `phase-4-2-custom-airports.md`, where the design left a choice open,
and everything that was tuned.

## How it was built

- **Branch.** `phase-4`, as asked, on top of phase 4-1. No pull request was opened.
- **Commits.** One for each of T1 to T7, then T8's fixes.
- **Rust.** T1 and T2 are the appendices as given. The later changes to them are under "Tuned".

## Choices

**T5, addresses**
- A code in capitals, with its runways in another order, or with its numbers written another way
  (`+670`, `0670`) is read as the same design. A code that isn't of an airport anyone could draw opens
  the drawing page on the usual first design, with the reason.

**T6, the drawing page**
- **The page holds the design**, not the address. The address is rewritten 0.3 s after the last change,
  because browsers limit how often a page may do that and a held key would go over. Following any link
  on the page writes it at once. Pressing Back within that 0.3 s loses the last change from the history,
  though the Custom card still has it.
- **A drag keeps its hold.** What is picked up stays as far from the pointer as it was, so nothing jumps
  when a drag starts, handles included.
- **Under 5 pixels is a click.** It selects a runway, or clears the selection on open ground.
- **A refused runway leaves its reason** until the next press.
- **Hatching** also covers the ground further out than 2,500 m, where no runway may go either. It is
  faint, and grows stronger while a runway is being drawn or moved.
- **Names** go on the far side of a runway from the terminal, or on the near side where the plan ends
  too soon, as it does on a phone.
- **"All airports"** at the top right leads back to the picker. The design had only the menu for that.
- **Screen readers.** The heading takes the focus when the page opens, and carries the reason if the
  address was bad. The plan is an `application`, so that the arrow keys reach the runways.
- The whole plan is redrawn on every frame of a drag. With four runways round the large terminal that
  kept to 60 frames a second in a headless browser, so nothing was split up.

**T7, the picker and Edit**
- **Custom** leads to the last design drawn on this visit. Its picture always shows the same one.
- An airport opened again unchanged carries on from where it was. A changed one starts afresh at 08:30
  with the same seed, speed, traffic and surprises.

## Tuned

No number of traffic, turnaround, aircraft mix or wind was changed. Four things were wrong and are fixed:

| What was wrong | Fix |
|---|---|
| Every taxi lane, the one east of the parking too, led to the inner runway's taxiway. So the queue for an end near one of them soon turned onto the terminal's own taxiway, where planes pass on their way to the outer runway and the gates. | A runway's taxiway is joined only by the lanes beside the piers that are at least 500 m inside both its ends (`QUEUE_M`), or at its middle if there are none. That leaves room for eight planes. A 3,000 m runway level with the terminal still has every pier's lane. `planes_pass_the_queue_for_the_nearest_runway` holds it. |
| Stretching a runway whose middle was as far along as it may be moved its other end. | It stops growing there instead. |
| The "Airport" view fitted runways, buildings and aprons, so the taxiway round the end of an inner runway could lie under the side panel. | It fits the taxiways too at a designed airport. Real airports keep their view. |
| The names of runways far out were cut off on a small screen. | As under T6. |

Before and after, planes on the ground spent this much of their time within 20 m of another, over ten
hours at one seed. The ten real airports lie between 0.08% and 0.35%.

| Design | Before | After |
|---|---|---|
| `small-long/0.750.1500` | 0.17% | 0.17% |
| `medium-wide/0.670.3000/0.-670.3000` | 0.16% | 0.17% |
| `medium-wide/0.1710.3000/0.670.3000` | 0.22% | 0.17% |
| `large-wide/0.670.3000` | 0.33% | 0.33% |
| `large-long/1500.1790.4000/-1500.750.1500/0.-750.4000` | 0.32% | 0.28% |
| `large-wide/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000` | 0.15% | 0.14% |

The worst case the review found was an inner runway off to one side,
`large-wide/0.1710.3000/800.670.3000`. Over four seeds of 15 hours, planes taxied past one another in the
first eight places of its queue 34 times with the parking lane alone taken away, and 3 times now.

## Done

- **T1 to T8**, all of them.
- **Looked at,** in a headless browser: the five airports T8 lists, each for 100 sim minutes, then with a
  runway closed, a wind shift, fog and a mayday. That was mostly at 60×, not ten minutes at 10×.
- **The page** was tried with a mouse, touch and only the keyboard, in light and dark, from 360 to
  1,600 px wide.
- **Reviewed** against the design by someone who hadn't seen it built. What they found is fixed, or listed
  here.

**Runs on the finished code,** all of which passed:

| Run | What it played |
|---|---|
| `just ci` | Every check, quick test and build |
| `just play-designs` | 200 random designs, a disrupted day each. 1.6% of movements were forced, against a limit of 4% |
| `just sims-web` | Every web seed |
| The long tests in `design`, `buttons` and `unchanged` | The old airports still play their exact days |

The rest of `just sims` passed before the last change to how a design is laid out, which nothing else
uses. The parts were run side by side rather than by the recipes, to save time.

## Not done

- **A real phone and a real screen reader.** Touch was simulated, and nothing was read aloud.
- **Frame rate on a real graphics card.** The headless browser draws in software. A four-runway large
  airport takes 23 draw calls and about 41,000 triangles, well inside the limits.
- **`just play-buttons` and `just play-motion` at full length.** `just sims` runs both for fewer seeds.

## Known

- With more than eight planes waiting, a queue still reaches the terminal's taxiway, and planes for
  elsewhere are drawn through it. The real airports do the same.
- With four runways in use, the top strip takes two lines at 1,440 px, because **Edit** needs room too.

## What Harry should look at first

1. **Drag a runway about** on `#airport/draw`, over the terminal and past another runway. Whether that
   feels right is the hardest thing to judge from here.
2. **`#airport/custom/large-wide/0.670.3000`**, one runway for 80 gates. It should be plainly too few: the
   delay climbs past half an hour within the morning.
3. **`#airport/draw/large-long/1500.1790.4000/-1500.750.1500/0.-750.4000`**, the oddest layout of the five,
   where the short runway is now joined at its middle.

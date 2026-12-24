# Phase 4-2: custom airports

> [!summary] In short
> The airport picker gets a new card, **Custom**. It opens a flat drawing page with a terminal already on it. People choose one of six terminals, draw one to four parallel runways round it, and open the result on the normal airport page. Taxiways, parking and queues are worked out for them. Traffic depends on the terminal, not the runways, so a poor design shows. The Rust is written and tested, in the appendices. The page is still to build.

**Status: ready to build.** Written against commit `efbe015` on `phase-4`.

## How to use this document

**If you are the agent building this, read this section first.** You don't need any earlier conversation.

**The project.** Airport Simulator is a Rust workspace with a React page. `crates/airport` is a pure state machine for one airport. `crates/play` wraps it in a live session with endless traffic, seeded surprises, a clock and aircraft motion. `crates/play-wasm` exposes that session to the browser. The page is `#airport`, in `web/src/airport/`. People disrupt the airport on purpose, to watch it recover. It is not a game, and has no score.

**Before you start.**
1. Read `AGENTS.md`, then `design/phase-4-1-notes.md`.
2. Read sections 1 to 5 here. The appendices are files and patches to take out, not to read line by line.
3. Make a branch called `phase-4-2` from `phase-4`, or from `main` if `phase-4` has been merged. Save this note there as `design/phase-4-2-custom-airports.md`, without its frontmatter.
4. Run `just ci` and check it passes.

**As you work.**
- Do one ticket at a time, in order. Each must leave `just ci` passing. Commit after each, or more often. Don't push, merge or open a pull request.
- When something is unclear, take the simplest choice that fits section 1. Write it down in `design/phase-4-2-notes.md`, with what you chose and why.
- **Rust does every calculation, and writes every word about what is happening.** TS turns pixels into decimetres and draws.
- **Keep the simulation crates deterministic:** no floats, clocks, hash maps or threads. Never silence the lints.
- **The airports there are now must not change.** `crates/play/tests/unchanged.rs` holds the invented ones to exact numbers.
- Enums used by the browser only grow at the end.
- Write self-documenting code. Doc comments on public items; no inline comments that explain or warn.
- Conventional Commits, such as `feat(play):` and `feat(web):`.

Anything marked **Check** is a first guess. Tune it if it looks wrong, and say so in the notes.

**What has been tested.** Appendices A to F were built on a scratch copy of `efbe015` with Rust 1.100, not the pinned 1.97, so a lint may differ. Section 5 has the results. The wasm crate was compiled natively only: its bindings were never generated. The `cli` crate and everything in TypeScript are untested.

## 1. Decisions

| Topic | Decision |
|---|---|
| **Runways** | One to four, all parallel, and at most two on each side of the terminal. |
| **Direction** | Always east to west. The wind is mostly from 250°, sometimes from 080°. |
| **Separation** | At least 1,040 m. That is the engine's 1,035 m limit for independent runways, rounded up to the 10 m drawing grid. Closer runways can't be drawn. |
| **Why so far** | Independent runways need no runway plans and no rules for close parallels. Every runway takes landings and take-offs. |
| **Length** | 1,500 to 4,000 m. Only planes that can use the longest runway come. |
| **Terminal** | Fixed in the middle. Three sizes (20, 48 and 80 gates), each in two shapes. |
| **Taxiways** | Always worked out. The way to an outer runway goes round the ends of the inner one, so no plane crosses a runway. |
| **Traffic** | Set by the terminal: 200, 450 or 800 arrivals a day. Runways don't change it. |
| **Always valid** | A `Design` can't hold a bad airport. A runway put somewhere it can't go moves to the nearest place it can. |
| **First runway** | The page opens with one already drawn, because an airport needs one. It can be moved, stretched and replaced, but the last one can't be removed. |
| **Saving** | The design is in the page's address. Reload, Back, bookmarks and shared links all work, with nothing stored. |
| **During a session** | The airport can't be changed. **Edit** goes back to the drawing page. |

**Why traffic goes by the terminal.** Invented airports now get as much traffic as their runways and gates can take. With that rule a poor design is only sent fewer planes, and looks healthy: a large terminal with one runway would get about 430 arrivals a day in place of 800. With traffic fixed, the runways have to cope with it.

## 2. What the user sees

1. The picker's first card is **Custom**, with a picture of a designed airport.
2. It opens the drawing page: a flat plan with the terminal in the middle, one runway, and a panel beside it.
3. They choose a terminal, then draw, move, stretch and remove runways. Taxiways redraw as they go. Places where no runway may go are hatched.
4. **Open airport** starts it on the normal airport page, with every button, panel and chart there is now.
5. **Edit** in the top strip goes back with the same design. Opening a changed design starts again with the same seed, so that two designs meet the same kind of day.

How well it does is what the side panel and recovery chart already show: delay, diversions, movements and queues.

## 3. Build order

| Step | Ticket | Size | What you have afterwards |
|---|---|---|---|
| 1 | T1 | Small | Airport data that needn't be in a table. Nothing else changes. |
| 2 | T2 | Small | Designs that can be played, in Rust and in wasm, with tests. The code is in the appendices. |
| 3 | T3 | Small | Designs on the command line and in `just sims`. |
| 4 | T4 | Small | Designs in `live.ts`. |
| 5 | T5 | Medium | A designed airport that plays from its address. |
| 6 | T6 | Large | The drawing page. |
| 7 | T7 | Small | The Custom card and the ways between pages. |
| 8 | T8 | Medium | Everything looked at, tuned and written up. |

## 4. Tickets

### T1. Airport data that can be made while running
*Needs: nothing · Small*

**Why.** `AirportData` holds `&'static` lists, and `Field` keeps a reference to it. So only an airport in the tables can have a `Field`.

**Build.** Apply appendix A with `git apply`. It does two things:
- `AirportData<'a>` borrows its lists. The tables become `AirportData<'static>` and don't otherwise change.
- `Field` copies the three things it needs (code, grid bearing and last row of parking) and lets go of the rest.

`Operations` stays `'static`. A designed airport uses one of three constants.

**Done when.** `just ci` and `cargo test --release -p play --test unchanged -- --ignored` pass.

### T2. Designs
*Needs: T1 · Small, as the code is given*

**Build.**
1. Take the new files out of appendices B, C and E.
2. Apply appendix D with `git apply`.
3. Do the same with appendix F, because `play-wasm` won't compile without it.
4. In `crates/cli/src/play.rs`, put `site: preset.into()` where `SessionOptions` had `preset`, and mend what else stops compiling. T3 does the rest there.

**What it adds.**
- `play::Design` (`design.rs`): a terminal and its runways. It is `Copy`, and runways are kept from north to south, so one airport is always one value.
- Ways to change one: `drawn`, `moved`, `stretched`, `without` and `with_terminal`. Each returns another design, or a sentence saying why not.
- `taken`: the bands where no runway may go, for hatching.
- `code` and `parse`: the design as text, such as `medium-wide/0.670.3000/-300.-680.2800`. Each runway is how far east its middle is, how far north, and its length, in metres.
- `play::Site` (`site.rs`): a preset or a design. `SessionOptions.site` replaces `SessionOptions.preset`.

**How a design becomes an airport.** `Drawing` in `design.rs` makes the same data the real airports are written in, and `Field` does the rest.

| Part | Rule |
|---|---|
| Piers | North to south, 320 m apart, with a taxi lane down the middle of each gap. |
| Terminal taxiways | One north and one south of the piers, 82 m from their ends. |
| Parking | Two rows of 8 spots east of the piers. |
| Beside each runway | A taxiway 187 m from it on the terminal's side, with five exits: both ends, the middle, and one a quarter of the way from each end for jets. |
| Nearest runway | Its taxiway is at least 90 m from the terminal's. That makes 560 to 820 m from the middle, by terminal. |
| Inner to terminal | Joined by every taxi lane. |
| Outer to terminal | Joined 300 m past each end of the inner runway and its taxiway, straight to the terminal's own taxiway. It stays out of the inner runway's queue. |

**If you change the rules,** run `just play-designs` (T3) again. Every `Design` must open: a panic in wasm stops the simulation until the page is reloaded.

**Done when.** `just ci` passes, and so do the ignored tests in `design`, `buttons` and `motion_seeds`.

### T3. Designs in the command line and the long tests
*Needs: T2 · Small*

**Build, in `crates/cli`.**
- `airport-sim play --design CODE` plays one design, alone or in a sweep. With `--preset` too, refuse. A bad code gives `Design::parse`'s sentence.
- A sweep that fails names the design by its code, and the replay line uses `--design`.
- The summary's `options` now has `site` where it had `preset`. Nothing in the web tests reads it.

**Build, in the `justfile`.** `just play-designs count="200" hours="24"` runs `the_planner_invariants_hold_at_any_design` with `PLAY_DESIGNS` and `PLAY_MOTION_HOURS`. `just sims` already picks up the new ignored tests, with 20 designs for motion and 60 for buttons. `just play-buttons` plays ten designs a seed, so its default 500 seeds take about a quarter of an hour longer.

**Tests.** `--design` is read, refused with `--preset`, and refused when it is bad. The replay line for a design is right.

**Done when.** `just run play --design large-wide/0.670.3000 --hours 24` prints a summary with diversions in it.

### T4. Designs in the browser's API
*Needs: T2 · Small*

**Already there from T2, in `crates/play-wasm`.** A `Design` class, the `TerminalPlan` enum and `Session.ofDesign(design, options)`. Every change that is refused throws an `Error` with the reason. Run `just wasm` first, as its bindings have never been generated. Check that names are camelCase and that only the seed is a `bigint`.

**Build, in `web/src/live.ts`.** The page keeps a design as its code, and never holds a wasm object between frames.

```ts
/** A plain copy of a design, and what the drawing page shows of it. */
export interface PlainDesign {
  code: string;
  terminal: TerminalPlan;
  runways: { alongM: number; outM: number; lengthM: number }[];
  words: string;
  planesWords: string;
  trafficWords: string;
  layout: PlainLayout;
}

/** The design with this code, or the one the drawing page opens on. Throws if there is none. */
export function readDesign(code?: string): PlainDesign;

/** The design of `code` after `change`, or why it can't be made. */
export function changeDesign(code: string, change: (d: Design) => Design): PlainDesign | string;

/** The south and north edge, in decimetres, of each band where no runway may go. */
export function takenBands(code: string, moving?: number): [number, number][];
```

- Free every wasm object, as `each` and `plainLayout` do.
- `changeDesign` returns the message of an `Error`, but lets a `WebAssembly.RuntimeError` through, because that is a panic.

**Tests, in `play.test.ts`.**
- The default design, and one of each terminal, have the same layout in wasm and natively (`airport-sim play --design … --hours 1`).
- A bad code throws, and a fifth runway gives a sentence.
- A session of a design reaches the same fingerprint as a native one.

### T5. A designed airport at its own address
*Needs: T4 · Medium*

**Addresses.**

| Address | Shows |
|---|---|
| `#airport` | The picker |
| `#airport/lhr` | Heathrow, as now |
| `#airport/draw` | The drawing page, with the default design |
| `#airport/draw/<code>` | The drawing page, with that design |
| `#airport/custom/<code>` | That design, playing |
| `#airport/custom`, or either with a bad code | The drawing page with the default design, and the reason if there is one |

**Build.**
- `pages.ts` reads and writes these. No airport's code may be `draw` or `custom`.
- `useSession.ts`: `Start.preset` and `Live.preset` become `airport: Preset | string`, where a string is a design's code. One design has one code, so `===` still tells whether the airport has changed. `start` calls `Session.ofDesign` for a string and `new Session` for a preset.
- `AirportPage.tsx`: `drawn`, `chosen`, `moveTo` and `last` go by `airport` in the same way. A design's name is "Your airport", in the top strip and the tab title.
- `Options.tsx` shows a design's traffic with `Design.trafficWords`.
- `#live` and its presets stay as they are.

A design has no surroundings. The scene already copes with that, as it did for the invented midfield airport.

**Tests.** Each address in the table, in any case. Codes are lower case, and a code read back is the code written.

**Done when.** `#airport/custom/large-wide/0.1710.3000/0.670.3000/0.-670.3000`, pasted in, opens an airport that plays, with every button working. Reload does the same.

### T6. The drawing page
*Needs: T5 · Large*

**Build, in `web/src/airport/DrawPage.tsx`,** with its plan in `DrawPlan.tsx`.

```
┌──────────────────────────────────────────────────────────────────────────┐
│ [≡]  Design an airport                                                   │
│      Choose a terminal, then draw runways round it.                      │
│ ┌──────────────────────────────────────────────────┐ ┌─────────────────┐ │
│ │ ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │ │ Terminal        │ │
│ │                                                  │ │ [Small|Med|Lge] │ │
│ │     ●══════════ 09L/27R  3,000 m ══════════●     │ │ [Long | Wide  ] │ │
│ │      ╲______│_______│_______│______╱             │ │                 │ │
│ │          │  ▌  │  ▌  │  ▌  │ ▫▫▫▫                │ │ Runways         │ │
│ │        ■ │  ▌  │  ▌  │  ▌  │                     │ │ 09L/27R 3,000 m✕│ │
│ │          │  ▌  │  ▌  │  ▌  │ ▫▫▫▫                │ │ 09R/27L 2,400 m✕│ │
│ │      ╱______│_______│_______│______╲             │ │ [Add a runway]  │ │
│ │     ●════════ 09R/27L  2,400 m ════●             │ │                 │ │
│ │                                                  │ │ 48 gates, …     │ │
│ │ ░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │ │ [Open airport]  │ │
│ └──────────────────────────────────────────────────┘ └─────────────────┘ │
└──────────────────────────────────────────────────────────────────────────┘
```

**The plan** is an SVG of `PlainLayout`, north at the top.
- **View.** Always the same 8,000 × 5,400 m round the terminal, so nothing rescales during a drag. Every design fits in it. Keep the shape, and let the page letterbox it.
- **Order.** Grass, hatched bands, aprons, taxiways, buildings, stands, runways, handles, labels. Use `colours.ts` for the ground, and the page's own variables for the rest.
- **Bands.** Hatch `takenBands` with `--hatch`: faintly always, and more strongly while a runway is drawn or moved. While one moves, pass its number, so its own place is free.
- **Runways** have their name and length beside them, a round handle at each end, and an invisible target at least 24 px tall over them.

**What the pointer does.**

| Action | Calls | Notes |
|---|---|---|
| Drag on the grass | `drawn(x, y, toX, toY)` | A press that moves under 5 px does nothing but clear the selection. |
| Drag a runway | `moved(i, x, y)` | Give the middle of the runway: keep the distance between it and the pointer at the start. |
| Drag a handle | `stretched(i, eastern, x, y)` | |
| Click a runway | | Selects it. |

- **Every step of a drag starts from the design at the start of it.** Keep that design's code and the runway's number, and change that each time. Working from the last step would let the runway drift, and its number can change when it passes another.
- Show the result as it goes. If it is refused, keep the last one and show the reason. Let go to keep it; Escape puts the first one back.
- Make at most one change in each animation frame. Laying out took up to 11 ms natively. If the browser drops frames, redraw only the runway during a drag and the rest when it ends, and say so in the notes.
- After a drag, the runway stays selected. It is the one in the new design that isn't among the others of the old one.
- Capture the pointer, and set `touch-action: none` on the plan, so it works with a finger.

**With the keyboard.** Each runway on the plan can have focus, and is labelled such as "Runway 09L/27R, 3,000 m". Left and right move it 50 m, up and down 10 m, and Shift with left and right moves its eastern end 100 m. Delete removes it. **Add a runway** calls `drawn(-15000, 0, 15000, 0)`, which puts a 3,000 m runway in the nearest free place. A runway can't step over the terminal with the arrow keys: remove it and add another.

**The panel.**
- Terminal: size (Small, Medium, Large) and shape (Long piers, Wide). Together they pick one of the six plans. Changing it calls `withTerminal`, which moves runways out of its way.
- Runways: each with its name, length and a remove button, which is disabled on the last.
- What it comes to, in Rust's words: `words`, `planesWords` and `trafficWords` at Normal.
- One line of help: "Traffic depends on the terminal, so more runways cope better."
- **Open airport**, a link to `#airport/custom/<code>`, so it can also open in a new tab.
- On a narrow screen the panel goes under the plan.

**The address.** After each finished change, `history.replaceState` with `#airport/draw/<code>`, so Back leaves the page and doesn't undo. That fires no `hashchange`, so keep the page's own state as the truth, and read the address only when it changes from outside.

**Tests.** Turning pixels into decimetres and back. Finding the selected runway after a change. Everything else is tested in Rust.

**Done when.** With a mouse, a finger and only the keyboard, someone can build a four-runway airport and open it. It looks at home beside the picker in light and dark, at 360 and 1,600 px wide.

### T7. The Custom card, and getting back
*Needs: T6 · Small*

**Build.**
- **The card** comes first in the picker, in the same style: "Custom", "Your own airport", "Choose a terminal and draw the runways". It has no code, flights or bar. Its picture is drawn by `Previewer`, from the layout of `large-wide/0.1710.3000/0.670.3000/0.-670.3000`. It links to `#airport/draw`, or to the last design of this visit.
- The picker's line becomes "Real runways, usual winds and a normal day's traffic, or an airport of your own."
- **Edit** stands beside the name in the top strip, only for a design. It links to `#airport/draw/<code>`. The session pauses, as it does for the picker, and carries on if the design comes back unchanged.
- "Opening your airport…" shows on the drawing page until the first frame, as on the cards.

**Done when.** Picker, draw, play, edit, play and Back all go where a person would expect, and opening a changed design keeps the seed, speed, traffic and surprises.

### T8. Look at it, tune it, write it up
*Needs: T7 · Medium*

**Look at** these for ten minutes each at 10×, then press Close runway, Wind shift, Fog and Mayday:
1. `small-long/0.750.1500`: one short runway, small planes only.
2. `medium-wide/0.670.3000/0.-670.3000`: the ordinary case.
3. `large-wide/0.670.3000`: far too little runway.
4. `large-long/1500.1790.4000/-1500.750.1500/0.-750.4000`: badly out of line, with long ways round.
5. Four runways round the large terminal.

**Look for** planes overlapping at stands, routes that double back, queues lying across other taxiways, and a view that starts badly framed. A 3,600 m deep airport makes small planes, so check that "Airport", "Gates" and "Runway" all give a good picture.

**Tune,** if they feel wrong, in `design.rs`: arrivals a day, turnaround, aircraft mix and winds, all **Check**. Keep `a_terminal_needs_enough_runways` true.

**Finish.**
- Run `just ci`, `just sims` and `just play-designs`.
- Update `AGENTS.md` (`Site`, `Design`, the drawing page and the new commands) and `README.md`.
- End `design/phase-4-2-notes.md` with what was done, what wasn't, every number you tuned, and what Harry should look at first.

## 5. What the tests showed

**Every check passed** on the scratch copy:
- All of `play`'s quick tests, old and new, and the long ones that hold the old airports to their exact days.
- 300 random designs for layout: nothing overlaps, no taxiway crosses a runway, no queue stands on one, and every pair of runways is independent.
- 400 random designs for three hours each, and 12 for a whole day, against the motion rules M1 to M6, with occasional surprises and a runway closed for 30 minutes.
- 300 random designs for six hours each with buttons pressed at random.

**What a design does.** Planes diverted a day, then the worst average delay in minutes. Each is the mean of five seeds, on Normal traffic, with 3,000 m runways.

| Terminal | Runways | No surprises | Occasional | Frequent |
|---|---|---|---|---|
| Small, 200 a day | 1 | 0, 1 min | 9, 19 min | 38, 36 min |
| | 2 | 0, 0 min | 0, 4 min | 2, 8 min |
| Medium, 450 a day | 1 | 0, 4 min | 37, 30 min | 143, 54 min |
| | 2 | 0, 0 min | 0, 8 min | 5, 16 min |
| | 3 | 0, 2 min | 0, 8 min | 2, 11 min |
| Large, 800 a day | 1 | 220, 51 min | 306, 72 min | 450, 83 min |
| | 2 | 0, 1 min | 0, 17 min | 71, 48 min |
| | 3 | 0, 2 min | 0, 10 min | 3, 16 min |
| | 4 | 0, 2 min | 0, 10 min | 2, 11 min |

So each size has a design that copes and one that doesn't. The fourth runway adds little, which is true to life for this much traffic.

**Speed, natively.** At most 11 ms to lay out a design, and at most 97 ms to start one and skip to 08:30.

**Two things to know.**
- **Forced moves** were 1.2% over whole days, and 2.8% over the first three hours with a runway closed. The limit in the test is 4%, because the test plays three hours.
- **One sharp turn.** An earlier, rougher prototype ran 300 designs on Busy with frequent surprises. In one, a plane joining a queue turned 45.7° in a second, over the limit of 45°. It didn't come up at the settings the tests use. If it does, look at a queueing plane sent on in the middle of a corner.

## 6. Left out on purpose

- Runways in other directions, crossing runways, and any closer than 1,040 m.
- Moving, turning or designing the terminal, or having two.
- Changing the airport during a session.
- Land, water and towns round a designed airport.
- Choosing the wind or the number of flights, beyond the Quiet, Normal and Busy there are now.
- Saved designs, names for them, undo, and comparing two side by side.

Closer runways are the natural next step. The engine already has the rules for them; they need runway plans like the real airports' (one lands, the other takes off) and exits that work between two runways.

## Appendix A. T1: borrowed airport data

A patch for `git apply`, against `efbe015`.

````diff
diff --git a/crates/play/src/airports/layouts.rs b/crates/play/src/airports/layouts.rs
index edf1af3..524a9cd 100644
--- a/crates/play/src/airports/layouts.rs
+++ b/crates/play/src/airports/layouts.rs
@@ -474,4 +474,4 @@ const SFO: AirportData = AirportData {
 };
 
 /// Every airport, in the order of the presets.
-pub const LAYOUTS: [&AirportData; 10] = [&LHR, &LGW, &LCY, &CDG, &DXB, &HKG, &JFK, &ORD, &ATL, &SFO];
+pub const LAYOUTS: [&AirportData<'static>; 10] = [&LHR, &LGW, &LCY, &CDG, &DXB, &HKG, &JFK, &ORD, &ATL, &SFO];
diff --git a/crates/play/src/airports/mod.rs b/crates/play/src/airports/mod.rs
index fdb8ddd..f130664 100644
--- a/crates/play/src/airports/mod.rs
+++ b/crates/play/src/airports/mod.rs
@@ -121,27 +121,27 @@ pub struct Row {
 
 /// Where everything on an airport stands.
 #[derive(Clone, Copy, Debug, PartialEq, Eq)]
-pub struct AirportData {
+pub struct AirportData<'a> {
     /// Three-letter code.
     pub code: &'static str,
     /// True bearing of the grid's first axis: the way most runways run.
     pub grid_deg: u16,
     /// Its runways.
-    pub runways: &'static [Strip],
+    pub runways: &'a [Strip],
     /// Taxiways, as lines that join wherever they touch or cross.
-    pub taxiways: &'static [&'static [At]],
+    pub taxiways: &'a [&'a [At]],
     /// Its piers and rows of stands.
-    pub piers: &'static [Pier],
+    pub piers: &'a [Pier],
     /// Its round terminal, if it has one.
     pub ring: Option<RingData>,
     /// Other buildings.
-    pub halls: &'static [Hall],
+    pub halls: &'a [Hall],
     /// Where the tower is, and its height.
     pub tower: (At, u16),
     /// Parking spots.
-    pub parking: &'static [Row],
+    pub parking: &'a [Row],
     /// What the terminals are called.
-    pub terminals: &'static [&'static str],
+    pub terminals: &'a [&'static str],
 }
 
 /// What covers the ground everywhere that nothing else does.
@@ -215,7 +215,7 @@ pub struct Surroundings {
     pub far: &'static [(&'static str, u16, u16)],
 }
 
-const fn strip(
+pub(crate) const fn strip(
     low: &'static str,
     high: &'static str,
     heading_deg: u16,
@@ -235,7 +235,7 @@ const fn strip(
     }
 }
 
-const fn pier(
+pub(crate) const fn pier(
     name: &'static str,
     terminal: usize,
     from: At,
@@ -255,7 +255,13 @@ const fn pier(
     }
 }
 
-const fn hall(centre: At, width_m: i64, depth_m: i64, heading_deg: u16, height_m: i64) -> Hall {
+pub(crate) const fn hall(
+    centre: At,
+    width_m: i64,
+    depth_m: i64,
+    heading_deg: u16,
+    height_m: i64,
+) -> Hall {
     Hall {
         centre,
         width_m,
@@ -265,7 +271,13 @@ const fn hall(centre: At, width_m: i64, depth_m: i64, heading_deg: u16, height_m
     }
 }
 
-const fn row(from: At, heading_deg: u16, count: i64, nose_deg: u16, pitch_m: i64) -> Row {
+pub(crate) const fn row(
+    from: At,
+    heading_deg: u16,
+    count: i64,
+    nose_deg: u16,
+    pitch_m: i64,
+) -> Row {
     Row {
         from,
         heading_deg,
diff --git a/crates/play/src/airports/places.rs b/crates/play/src/airports/places.rs
index da7ad93..5331d5a 100644
--- a/crates/play/src/airports/places.rs
+++ b/crates/play/src/airports/places.rs
@@ -126,7 +126,7 @@ impl Hall {
     }
 }
 
-impl AirportData {
+impl AirportData<'_> {
     /// A place on the grid in decimetres east and north, to the nearest.
     ///
     /// # Panics
diff --git a/crates/play/src/field.rs b/crates/play/src/field.rs
index 7963e09..84901f6 100644
--- a/crates/play/src/field.rs
+++ b/crates/play/src/field.rs
@@ -437,7 +437,11 @@ fn push_turn(route: &mut Vec<Point>, p: Point) {
 /// The ground of one real airport.
 #[derive(Clone, Debug, PartialEq, Eq)]
 pub struct Field {
-    airport: &'static AirportData,
+    code: &'static str,
+    grid_deg: u16,
+    /// The row of parking that goes on past its marked spots, and where it
+    /// starts.
+    last_row: (Row, Point),
     ways: Taxiways,
     /// Each runway's middle line.
     middles: Vec<(Point, Point)>,
@@ -464,11 +468,11 @@ fn mean(lengths: &[i64]) -> u32 {
 
 /// Place `k` of a row of parking spots, or as many past its end, in the
 /// row itself or `behind` rows further from its taxiway.
-fn place_in(airport: &AirportData, row: &Row, k: i64, behind: i64) -> Berth {
+fn place_in(row: &Row, start: Point, k: i64, behind: i64) -> Berth {
     assert!(k >= 0 && behind >= 0, "place_in: place {k} of row {behind}");
     let nose = u32::from(row.nose_deg) * 10;
     let pitch = row.pitch_m * DM_PER_M;
-    let first = step(airport.point(row.from), nose, behind * pitch);
+    let first = step(start, nose, behind * pitch);
     Berth {
         point: step(first, u32::from(row.heading_deg) * 10, k * pitch),
         heading_dd: row.nose_deg * 10,
@@ -493,7 +497,7 @@ fn paved(heading: u16, stands: &[Stand]) -> Vec<Point> {
 /// The paved ground of `airport`: round each pier, the round terminal and
 /// each row of parking, where `at_gate` and `parked` give its stands.
 fn aprons_of(
-    airport: &AirportData,
+    airport: &AirportData<'_>,
     at_gate: impl Fn(Berth) -> Stand,
     parked: impl Fn(Berth) -> Stand,
 ) -> Vec<Vec<Point>> {
@@ -517,7 +521,7 @@ fn aprons_of(
     }
     for row in airport.parking {
         let stands: Vec<Stand> = (0..row.count)
-            .map(|k| parked(place_in(airport, row, k, 0)))
+            .map(|k| parked(place_in(row, airport.point(row.from), k, 0)))
             .collect();
         aprons.push(paved(row.heading_deg * 10, &stands));
     }
@@ -536,7 +540,7 @@ impl Field {
     /// If some of the taxiways, or a runway's end, quarter or centre, cannot
     /// be reached, or a stand has no taxiway behind it.
     #[must_use]
-    pub fn new(airport: &'static AirportData, runways: &[RunwayGeom], ends: &[EndGeom]) -> Self {
+    pub fn new(airport: &AirportData<'_>, runways: &[RunwayGeom], ends: &[EndGeom]) -> Self {
         let anchors: Vec<Point> = ends
             .iter()
             .flat_map(|end| [end.threshold, end.jet_exit])
@@ -576,7 +580,7 @@ impl Field {
         let parking: Vec<Stand> = airport
             .parking
             .iter()
-            .flat_map(|row| (0..row.count).map(|k| place_in(airport, row, k, 0)))
+            .flat_map(|row| (0..row.count).map(|k| place_in(row, airport.point(row.from), k, 0)))
             .map(|berth| stand(berth, SPOT_LEAST_DM))
             .collect();
         assert!(!parking.is_empty(), "{}: nowhere to wait", airport.code);
@@ -585,8 +589,11 @@ impl Field {
             |berth| stand(berth, PUSHBACK_LEAST_DM),
             |berth| stand(berth, SPOT_LEAST_DM),
         );
+        let last = *airport.parking.last().expect("an airport has parking");
         let mut field = Self {
-            airport,
+            code: airport.code,
+            grid_deg: airport.grid_deg,
+            last_row: (last, airport.point(last.from)),
             middles: runways
                 .iter()
                 .map(|r| (r.low_threshold, r.high_threshold))
@@ -714,7 +721,7 @@ impl Field {
         assert!(
             !places.is_empty(),
             "{}: nowhere to queue for {}",
-            self.airport.code,
+            self.code,
             end.name
         );
         places
@@ -764,10 +771,16 @@ impl Field {
         &self.aprons
     }
 
-    /// The airport it is the ground of.
+    /// The code of the airport it is the ground of.
+    #[must_use]
+    pub fn code(&self) -> &'static str {
+        self.code
+    }
+
+    /// The way most of its runways run.
     #[must_use]
-    pub fn airport(&self) -> &'static AirportData {
-        self.airport
+    pub fn grid_deg(&self) -> u16 {
+        self.grid_deg
     }
 
     /// The spots marked out for planes that wait for a gate.
@@ -787,10 +800,10 @@ impl Field {
         if let Some(&spot) = self.parking.get(i) {
             return spot;
         }
-        let row = self.airport.parking.last().expect("an airport has parking");
+        let (row, start) = &self.last_row;
         let berth = (0..)
             .flat_map(|behind| {
-                (0..row.count + SPOTS_BEYOND).map(move |k| place_in(self.airport, row, k, behind))
+                (0..row.count + SPOTS_BEYOND).map(move |k| place_in(row, *start, k, behind))
             })
             .filter(|berth| self.has_room(berth.point))
             .nth(i - self.parking.len())
diff --git a/crates/play/src/preset.rs b/crates/play/src/preset.rs
index a16554f..9f44dfa 100644
--- a/crates/play/src/preset.rs
+++ b/crates/play/src/preset.rs
@@ -42,7 +42,7 @@ fn in_metres(point: Point) -> At {
 /// The settings of the real airport laid out as `layout` and run as
 /// `operations`, but for its taxi table, which needs the scene. Each terminal
 /// is at the middle of its stands.
-fn real_config(layout: &AirportData, operations: &Operations) -> AirportConfig {
+fn real_config(layout: &AirportData<'_>, operations: &Operations) -> AirportConfig {
     assert_eq!(layout.code, operations.code, "real_config: two airports");
     let runways = layout
         .runways
@@ -183,7 +183,7 @@ impl Preset {
 
     /// Where everything stands, at a real airport.
     #[must_use]
-    pub fn layout(self) -> Option<&'static AirportData> {
+    pub fn layout(self) -> Option<&'static AirportData<'static>> {
         self.row().map(|row| LAYOUTS[row])
     }
 
diff --git a/crates/play/src/scene.rs b/crates/play/src/scene.rs
index 4290257..46be4f3 100644
--- a/crates/play/src/scene.rs
+++ b/crates/play/src/scene.rs
@@ -549,7 +549,7 @@ impl Scene {
     /// # Panics
     /// If the airport has no ground or an unplaced runway: every preset has
     /// both.
-    fn direct(config: &AirportConfig, stand_cap: u16) -> Self {
+    pub(crate) fn direct(config: &AirportConfig, stand_cap: u16) -> Self {
         let ground = config
             .ground
             .as_ref()
@@ -660,7 +660,7 @@ impl Scene {
     }
 
     /// The same runways with the ground of `airport`.
-    fn into_real(mut self, airport: &'static AirportData) -> Self {
+    pub(crate) fn into_real(mut self, airport: &AirportData<'_>) -> Self {
         assert_eq!(
             self.runways.len(),
             airport.runways.len(),
diff --git a/crates/play/src/surroundings.rs b/crates/play/src/surroundings.rs
index 55004f4..ad51397 100644
--- a/crates/play/src/surroundings.rs
+++ b/crates/play/src/surroundings.rs
@@ -62,7 +62,7 @@ impl SurroundingsLayout {
     /// # Panics
     /// If its fence does not go round `middle`.
     #[must_use]
-    pub fn of(airport: &AirportData, surroundings: &Surroundings, middle: Point) -> Self {
+    pub fn of(airport: &AirportData<'_>, surroundings: &Surroundings, middle: Point) -> Self {
         let place = |at: At| xy(airport.point(at));
         let places = |shape: &[At]| shape.iter().map(|&at| place(at)).collect();
         let mut patches: Vec<PatchLayout> = surroundings
diff --git a/crates/play/src/view.rs b/crates/play/src/view.rs
index f5a8c25..8793c9c 100644
--- a/crates/play/src/view.rs
+++ b/crates/play/src/view.rs
@@ -168,11 +168,15 @@ impl Layout {
             taxi_offsets.push(u32::try_from(taxi_points.len() / 2).expect("few points"));
         }
         let (min_x, min_y, max_x, max_y) = edges(&scene.bounds);
-        let real = scene.field().map(Field::airport);
-        let surroundings = real.and_then(|airport| {
-            let row = LAYOUTS.iter().position(|a| a.code == airport.code)?;
+        let real = scene.field();
+        let surroundings = real.and_then(|field| {
+            let row = LAYOUTS.iter().position(|a| a.code == field.code())?;
             let middle = scene.ring.centre;
-            Some(SurroundingsLayout::of(airport, SURROUNDINGS[row], middle))
+            Some(SurroundingsLayout::of(
+                LAYOUTS[row],
+                SURROUNDINGS[row],
+                middle,
+            ))
         });
         let layout = Self {
             runways: scene
@@ -217,7 +221,7 @@ impl Layout {
                 .collect(),
             aprons: scene.aprons.iter().map(|a| outline(a)).collect(),
             taxiway_width_dm: real.map_or(TAXIWAY_WIDTHS_DM.1, |_| TAXIWAY_WIDTHS_DM.0),
-            view_deg: real.map_or(INVENTED_VIEW_DEG, |airport| airport.grid_deg),
+            view_deg: real.map_or(INVENTED_VIEW_DEG, Field::grid_deg),
             plane_percent: real.map_or(100, |_| REAL_PLANE_PERCENT),
             surroundings,
             bounds: (min_x, min_y, max_x, max_y),
diff --git a/crates/play/tests/airports.rs b/crates/play/tests/airports.rs
index 1dcc78c..5565edc 100644
--- a/crates/play/tests/airports.rs
+++ b/crates/play/tests/airports.rs
@@ -160,7 +160,7 @@ fn runways_are_tied_as_in_life() {
 }
 
 /// The corners of each runway's tarmac.
-fn runway_corners(airport: &AirportData) -> Vec<Point> {
+fn runway_corners(airport: &AirportData<'_>) -> Vec<Point> {
     airport
         .runways
         .iter()
````

## Appendix B. T2: `design.rs`

A new file.

**`crates/play/src/design.rs`**

````rust
//! An airport the user designs: a terminal chosen from a few, and up to
//! four parallel runways drawn round it. Everything else is worked out
//! here. A [`Design`] is always a whole airport that can be played: every
//! way of making or changing one either gives another or says why not.

use std::fmt::Write as _;

use airport::AirportConfig;
use airport::data::{MEDIUM_PARALLEL_M, aircraft, aircraft_index};
use serde::{Deserialize, Serialize};

use crate::airports::{
    AirportData, At, Operations, Pier, Plan, Sides, Strip, hall, pier, row, strip,
};
use crate::demand::{Demand, TrafficLevel};
use crate::geom::{DM_PER_M, Point};
use crate::looks::look_of;
use crate::preset::{real_config, set_mayday_stops};
use crate::scene::Scene;

/// The most runways a design may have.
pub const MAX_RUNWAYS: usize = 4;
/// The most runways on one side of the terminal.
const MAX_ON_A_SIDE: usize = 2;
/// The least distance between two runways: enough that neither affects the
/// other, on the grid runways are drawn on.
pub const LEAST_APART_M: i32 = 1_040;
/// The shortest and longest a runway may be.
pub const LENGTHS_M: (i32, i32) = (1_500, 4_000);
/// How far along from the terminal the middle of a runway may be.
const MOST_ALONG_M: i32 = 1_500;
/// How far out from the terminal a runway may be.
const MOST_OUT_M: i32 = 2_500;
/// Runways lie on a grid this fine along their own length and across it.
const ALONG_STEP_M: i32 = 50;
const OUT_STEP_M: i32 = 10;
/// Runways are a multiple of this long.
const LENGTH_STEP_M: i32 = 100;

const _: () = assert!(LEAST_APART_M.unsigned_abs() as u64 >= MEDIUM_PARALLEL_M);

/// How far a runway is from the taxiway beside it.
const TO_TAXIWAY_M: i32 = 187;
/// The least distance between the taxiways of a runway and of the terminal.
const TAXIWAYS_APART_M: i32 = 90;
/// The gap between piers, with a taxi lane down the middle.
const PIERS_APART_M: i32 = 320;
/// The gap between stands along a pier, and from its end to the first.
const STAND_GAP_M: i32 = 75;
const FIRST_STAND_M: i32 = 45;
/// How far the terminal's taxiways are from the ends of its piers.
const PIER_CLEAR_M: i32 = 82;
/// How far past a runway's end the way round it passes.
const ROUND_END_M: i32 = 300;
/// How far a jet's exit runs along the runway before it meets the taxiway.
const EXIT_RUN_M: i32 = 140;
/// Spots in each of the two rows where planes wait for a gate.
const PARKED: i32 = 8;
/// How far the first of them is from the last taxi lane, and the last from
/// the lane beyond it.
const PARKING_CLEAR_M: (i32, i32) = (110, 60);
/// How far the rows are from the taxiway behind them.
const PARKING_BACK_M: i32 = 95;
const RUNWAY_WIDTH_M: u16 = 45;

/// A terminal to build an airport round: a size, in one of two shapes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TerminalPlan {
    /// 20 gates on one long pier.
    SmallLong,
    /// 20 gates on two short piers.
    SmallWide,
    /// 48 gates on two long piers.
    MediumLong,
    /// 48 gates on three shorter piers.
    #[default]
    MediumWide,
    /// 80 gates on four long piers.
    LargeLong,
    /// 80 gates on five shorter piers.
    LargeWide,
}

impl TerminalPlan {
    /// Every plan, in the order of the browser's enum.
    pub const ALL: [Self; 6] = [
        Self::SmallLong,
        Self::SmallWide,
        Self::MediumLong,
        Self::MediumWide,
        Self::LargeLong,
        Self::LargeWide,
    ];

    /// How many piers it has, and stands on each side of one.
    fn piers(self) -> (i32, i32) {
        match self {
            Self::SmallLong => (1, 10),
            Self::SmallWide => (2, 5),
            Self::MediumLong => (2, 12),
            Self::MediumWide => (3, 8),
            Self::LargeLong => (4, 10),
            Self::LargeWide => (5, 8),
        }
    }

    /// Its name in an address.
    fn code(self) -> &'static str {
        match self {
            Self::SmallLong => "small-long",
            Self::SmallWide => "small-wide",
            Self::MediumLong => "medium-long",
            Self::MediumWide => "medium-wide",
            Self::LargeLong => "large-long",
            Self::LargeWide => "large-wide",
        }
    }

    /// How many gates it has.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn gates(self) -> u16 {
        let (piers, side) = self.piers();
        let gates = u16::try_from(2 * piers * side).expect("few gates");
        assert!(gates > 0, "gates: {self:?} has none");
        gates
    }

    /// How an airport with this terminal is run, but for its runways.
    fn operations(self) -> &'static Operations {
        match self {
            Self::SmallLong | Self::SmallWide => &SMALL,
            Self::MediumLong | Self::MediumWide => &MEDIUM,
            Self::LargeLong | Self::LargeWide => &LARGE,
        }
    }

    fn pier_length_m(self) -> i32 {
        2 * FIRST_STAND_M + STAND_GAP_M * (self.piers().1 - 1)
    }

    /// How far out its own taxiways run.
    fn taxiway_m(self) -> i32 {
        self.pier_length_m() / 2 + PIER_CLEAR_M
    }

    /// The nearest a runway may be to its middle.
    fn nearest_runway_m(self) -> i32 {
        let least = self.taxiway_m() + TO_TAXIWAY_M + TAXIWAYS_APART_M;
        let nearest = (least + OUT_STEP_M - 1) / OUT_STEP_M * OUT_STEP_M;
        assert!(
            nearest + LEAST_APART_M <= MOST_OUT_M,
            "nearest_runway_m: {self:?} leaves no room for a second runway"
        );
        nearest
    }
}

/// A runway of a design, on a grid whose middle is the terminal's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct DesignRunway {
    /// How far east of the terminal its middle is, in metres.
    pub along_m: i32,
    /// How far north of the terminal it is, in metres.
    pub out_m: i32,
    /// Its length in metres.
    pub length_m: i32,
}

impl DesignRunway {
    /// Whether it lies on the grid and inside the limits that don't depend
    /// on anything else.
    fn is_drawable(self) -> bool {
        self.along_m % ALONG_STEP_M == 0
            && self.out_m % OUT_STEP_M == 0
            && self.length_m % LENGTH_STEP_M == 0
            && self.along_m.abs() <= MOST_ALONG_M
            && self.out_m.abs() <= MOST_OUT_M
            && (LENGTHS_M.0..=LENGTHS_M.1).contains(&self.length_m)
    }

    /// Its western and eastern ends.
    fn ends_m(self) -> (i32, i32) {
        let half = self.length_m / 2;
        (self.along_m - half, self.along_m + half)
    }
}

/// `value` to the nearest multiple of `step`, kept from `low` to `high`,
/// which are multiples of it.
fn snapped(value: i32, step: i32, (low, high): (i32, i32)) -> i32 {
    assert!(
        low <= high && low % step == 0 && high % step == 0,
        "snapped: from {low} to {high} by {step}"
    );
    let nearest = (value.clamp(low, high) + step / 2).div_euclid(step) * step;
    nearest.clamp(low, high)
}

/// Whole metres of `dm`, however far off the page it is.
fn metres(dm: i64) -> i32 {
    let far = i64::from(4 * MOST_OUT_M);
    let metres = dm.div_euclid(DM_PER_M).clamp(-far, far);
    i32::try_from(metres).expect("a few kilometres")
}

/// Why a runway can't be added or put where it was asked for.
const FULL: &str = "An airport here can have four runways at most";
const NO_ROOM: &str = "There is no room for another runway";
const LAST: &str = "An airport needs a runway";
const BAD_ADDRESS: &str = "That address isn't of an airport anyone could draw here";

/// An airport the user designed. Its runways run east and west, and are
/// kept from north to south, so that one airport is always one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Design {
    terminal: TerminalPlan,
    runways: [Option<DesignRunway>; MAX_RUNWAYS],
}

impl Default for Design {
    /// The airport the drawing page opens on: a medium terminal and one
    /// runway of 3 000 m.
    fn default() -> Self {
        let terminal = TerminalPlan::default();
        let runway = DesignRunway {
            along_m: 0,
            out_m: terminal.nearest_runway_m(),
            length_m: 3_000,
        };
        Self::of(terminal, &[runway]).expect("one runway fits any terminal")
    }
}

impl Design {
    /// The airport with exactly these runways, in any order, or `None` if
    /// they can't be drawn round `terminal`.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn of(terminal: TerminalPlan, runways: &[DesignRunway]) -> Option<Self> {
        let mut ordered = runways.to_vec();
        ordered.sort_unstable_by_key(|r| -r.out_m);
        let fits = (1..=MAX_RUNWAYS).contains(&ordered.len())
            && ordered.iter().all(|r| r.is_drawable())
            && ordered.iter().enumerate().all(|(i, r)| {
                let mut others = ordered.clone();
                others.remove(i);
                is_free(terminal, &others, r.out_m)
            });
        if !fits {
            return None;
        }
        let mut slots = [None; MAX_RUNWAYS];
        for (slot, runway) in slots.iter_mut().zip(ordered) {
            *slot = Some(runway);
        }
        let design = Self {
            terminal,
            runways: slots,
        };
        assert_eq!(design.runways().count(), runways.len(), "of: a runway lost");
        Some(design)
    }

    /// Its terminal.
    #[must_use]
    pub fn terminal(&self) -> TerminalPlan {
        self.terminal
    }

    /// Its runways, from north to south.
    pub fn runways(&self) -> impl Iterator<Item = DesignRunway> + '_ {
        self.runways.iter().flatten().copied()
    }

    /// Its runways but for number `i`, and that one.
    fn split(&self, i: usize) -> (Vec<DesignRunway>, DesignRunway) {
        let mut others: Vec<DesignRunway> = self.runways().collect();
        assert!(i < others.len(), "design: no runway {i}");
        let runway = others.remove(i);
        (others, runway)
    }

    /// The same airport with a runway drawn from `from` to `to`, in
    /// decimetres: along the line of `from`, moved to the nearest place
    /// where it may be.
    ///
    /// # Errors
    /// If there is no room for it.
    pub fn drawn(&self, from: Point, to: Point) -> Result<Self, &'static str> {
        let others: Vec<DesignRunway> = self.runways().collect();
        if others.len() == MAX_RUNWAYS {
            return Err(FULL);
        }
        let (a, b) = (metres(from.0), metres(to.0));
        self.placed(
            others,
            i32::midpoint(a, b),
            metres(from.1),
            a.abs_diff(b).cast_signed(),
        )
    }

    /// The same airport with the middle of runway `i` moved to `to`, or as
    /// near as it may be.
    ///
    /// # Errors
    /// If there is no room for it.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn moved(&self, i: usize, to: Point) -> Result<Self, &'static str> {
        let (others, runway) = self.split(i);
        self.placed(others, metres(to.0), metres(to.1), runway.length_m)
    }

    /// The same airport with one end of runway `i`, the eastern one or the
    /// western, moved to `to`, or as near as it may be.
    ///
    /// # Errors
    /// Never today: a runway may always be some other length where it is.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn stretched(&self, i: usize, eastern: bool, to: Point) -> Result<Self, &'static str> {
        let (others, runway) = self.split(i);
        let (west, east) = runway.ends_m();
        let x = metres(to.0);
        let (fixed, length) = if eastern {
            (west, x - west)
        } else {
            (east, east - x)
        };
        let length = snapped(length, LENGTH_STEP_M, LENGTHS_M);
        let half = if eastern { length / 2 } else { -length / 2 };
        self.placed(others, fixed + half, runway.out_m, length)
    }

    /// The same airport without runway `i`.
    ///
    /// # Errors
    /// If it is the only one.
    ///
    /// # Panics
    /// If it has no runway `i`.
    pub fn without(&self, i: usize) -> Result<Self, &'static str> {
        let (others, _) = self.split(i);
        Self::of(self.terminal, &others).ok_or(LAST)
    }

    /// The same runways round another terminal, moved out where it needs
    /// more room.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn with_terminal(&self, terminal: TerminalPlan) -> Self {
        let mut inner_first: Vec<DesignRunway> = self.runways().collect();
        inner_first.sort_by_key(|r| r.out_m.abs());
        let mut placed: Vec<DesignRunway> = Vec::new();
        for runway in inner_first {
            let out_m = nearest_free(terminal, &placed, runway.out_m);
            let out_m = out_m.expect("every terminal has room for two runways a side");
            placed.push(DesignRunway { out_m, ..runway });
        }
        Self::of(terminal, &placed).expect("each runway was put where it may be")
    }

    /// This airport with `others` and a runway near the place and length
    /// given.
    fn placed(
        &self,
        others: Vec<DesignRunway>,
        along_m: i32,
        out_m: i32,
        length_m: i32,
    ) -> Result<Self, &'static str> {
        let runway = DesignRunway {
            along_m: snapped(along_m, ALONG_STEP_M, (-MOST_ALONG_M, MOST_ALONG_M)),
            out_m: nearest_free(self.terminal, &others, out_m).ok_or(NO_ROOM)?,
            length_m: snapped(length_m, LENGTH_STEP_M, LENGTHS_M),
        };
        let mut runways = others;
        runways.push(runway);
        let placed = Self::of(self.terminal, &runways);
        assert!(placed.is_some(), "placed: {runway:?} is not free");
        placed.ok_or(NO_ROOM)
    }

    /// Where no runway may go, as bands from south to north in decimetres:
    /// for a new one or, given `moving`, for that one.
    ///
    /// # Panics
    /// If it has no runway `moving`.
    #[must_use]
    pub fn taken(&self, moving: Option<usize>) -> Vec<(i64, i64)> {
        let others = moving.map_or_else(|| self.runways().collect(), |i| self.split(i).0);
        let mut bands: Vec<(i64, i64)> = Vec::new();
        let edge = |out_m: i32| i64::from(out_m) * DM_PER_M;
        for out_m in outs() {
            if is_free(self.terminal, &others, out_m) {
                continue;
            }
            match bands.last_mut() {
                Some((_, north)) if *north == edge(out_m) => *north = edge(out_m + OUT_STEP_M),
                _ => bands.push((edge(out_m), edge(out_m + OUT_STEP_M))),
            }
        }
        for band in &mut bands {
            band.1 -= edge(OUT_STEP_M);
        }
        assert!(!bands.is_empty(), "taken: the terminal takes no room");
        bands
    }

    /// The airport as the end of an address, such as
    /// `medium-wide/0.670.3000`: each runway's place along, place out and
    /// length.
    ///
    /// # Panics
    /// Never, unless a check on its own result fails, which would be a bug here.
    #[must_use]
    pub fn code(&self) -> String {
        let mut code = self.terminal.code().to_owned();
        for r in self.runways() {
            let _ = write!(code, "/{}.{}.{}", r.along_m, r.out_m, r.length_m);
        }
        assert!(code.contains('/'), "code: {code} has no runways");
        code
    }

    /// The airport that `code` is the [`Design::code`] of.
    ///
    /// # Errors
    /// If it is of none.
    pub fn parse(code: &str) -> Result<Self, &'static str> {
        let mut parts = code.split('/');
        let terminal = parts.next().and_then(|name| {
            let mut plans = TerminalPlan::ALL.into_iter();
            plans.find(|plan| plan.code() == name)
        });
        let runway = |text: &str| {
            let mut numbers = text.split('.').map(|n| n.parse::<i32>().ok());
            let mut next = || numbers.next().flatten();
            let runway = DesignRunway {
                along_m: next()?,
                out_m: next()?,
                length_m: next()?,
            };
            (numbers.next().is_none() && runway.is_drawable()).then_some(runway)
        };
        let runways: Option<Vec<DesignRunway>> = parts.take(MAX_RUNWAYS + 1).map(runway).collect();
        terminal
            .zip(runways)
            .and_then(|(terminal, runways)| Self::of(terminal, &runways))
            .ok_or(BAD_ADDRESS)
    }

    /// What it comes to in words, such as "48 gates and 2 runways".
    #[must_use]
    pub fn words(&self) -> String {
        let runways = match self.runways().count() {
            1 => "1 runway".to_owned(),
            several => format!("{several} runways"),
        };
        format!("{} gates and {runways}", self.terminal.gates())
    }

    /// Which planes its longest runway is long enough for, in words.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn planes_words(&self) -> String {
        let usual = self.terminal.operations().types;
        let fits = self.types();
        assert!(!fits.is_empty(), "planes_words: nothing can land");
        if fits.len() == usual.len() {
            return "Long enough for every plane that comes here".to_owned();
        }
        let neediest = fits.iter().max_by_key(|(icao, _)| runway_needed(icao));
        let neediest = neediest.map_or("", |(icao, _)| look_of(icao).name);
        format!("Long enough only for planes up to the {neediest}")
    }

    /// The types that come here and their weights: the usual ones that its
    /// longest runway is long enough for.
    fn types(&self) -> Vec<(&'static str, u32)> {
        let longest = self.runways().map(|r| r.length_m.unsigned_abs()).max();
        let longest = longest.expect("a design has a runway");
        let usual = self.terminal.operations().types.iter().copied();
        usual
            .filter(|(icao, _)| runway_needed(icao) <= longest)
            .collect()
    }

    /// The traffic it is sent at `level`: as much as its terminal is meant
    /// for, whatever its runways can take.
    #[must_use]
    pub fn demand(&self, level: TrafficLevel) -> Demand {
        Demand::of_types(self.terminal.operations(), &self.types(), level)
    }

    /// The winds and surprises it has.
    #[must_use]
    pub fn operations(&self) -> &'static Operations {
        self.terminal.operations()
    }

    /// The airport's settings, but for its taxi table, and the scene of it.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn laid_out(&self) -> (AirportConfig, Scene) {
        let field = Drawing::of(self);
        field.with_data(|data| {
            let mut config = real_config(data, self.terminal.operations());
            set_mayday_stops(&mut config);
            let scene = Scene::direct(&config, self.terminal.gates()).into_real(data);
            assert_eq!(scene.runways.len(), data.runways.len(), "laid_out: runways");
            (config, scene)
        })
    }
}

/// Every place across the grid where a runway might be, from the south.
fn outs() -> impl Iterator<Item = i32> {
    (-MOST_OUT_M / OUT_STEP_M..=MOST_OUT_M / OUT_STEP_M).map(|step| step * OUT_STEP_M)
}

/// Whether a runway may be `out_m` from the middle of `terminal`, with
/// `others` where they are.
fn is_free(terminal: TerminalPlan, others: &[DesignRunway], out_m: i32) -> bool {
    let same_side = others.iter().filter(|r| r.out_m.signum() == out_m.signum());
    out_m.abs() >= terminal.nearest_runway_m()
        && out_m.abs() <= MOST_OUT_M
        && same_side.count() < MAX_ON_A_SIDE
        && others
            .iter()
            .all(|r| (r.out_m - out_m).abs() >= LEAST_APART_M)
}

/// The place nearest `out_m` where a runway may be.
fn nearest_free(terminal: TerminalPlan, others: &[DesignRunway], out_m: i32) -> Option<i32> {
    let free = outs().filter(|&out| is_free(terminal, others, out));
    free.min_by_key(|&out| ((out - out_m).abs(), -out))
}

/// The length of runway that planes of type `icao` need.
fn runway_needed(icao: &str) -> u32 {
    aircraft(aircraft_index(icao).expect("the tables name known types")).runway_m
}

/// What is worked out from a design, held while an airport is made from it.
struct Drawing {
    runways: Vec<Strip>,
    taxiways: Vec<Vec<At>>,
    piers: Vec<Pier>,
    /// How far west of the middle the first taxi lane is.
    half_m: i32,
    /// How far out the terminal's own taxiways are.
    taxiway_m: i32,
}

/// The names of the runways' ends, from north to south.
fn names(count: usize) -> &'static [(&'static str, &'static str)] {
    match count {
        1 => &[("09", "27")],
        2 => &[("09L", "27R"), ("09R", "27L")],
        3 => &[("09L", "27R"), ("09C", "27C"), ("09R", "27L")],
        _ => &[
            ("09L", "27R"),
            ("09R", "27L"),
            ("10L", "28R"),
            ("10R", "28L"),
        ],
    }
}

impl Drawing {
    fn of(design: &Design) -> Self {
        let terminal = design.terminal;
        let (piers, a_side) = terminal.piers();
        let count = design.runways().count();
        let mut drawing = Self {
            runways: design
                .runways()
                .zip(names(count))
                .map(|(r, &(low, high))| {
                    let length = r.length_m.unsigned_abs();
                    let centre = (r.along_m, r.out_m);
                    strip(low, high, 90, centre, length, (0, 0), RUNWAY_WIDTH_M)
                })
                .collect(),
            taxiways: Vec::new(),
            piers: Vec::new(),
            half_m: piers * PIERS_APART_M / 2,
            taxiway_m: terminal.taxiway_m(),
        };
        let length = terminal.pier_length_m();
        let stands = (a_side.into(), FIRST_STAND_M.into(), STAND_GAP_M.into());
        drawing.piers = (0..piers)
            .map(|k| {
                let along = PIERS_APART_M / 2 + k * PIERS_APART_M - drawing.half_m;
                let size = (length.into(), 30, 14);
                pier(
                    "Pier",
                    0,
                    (along, -length / 2),
                    0,
                    size,
                    Sides::Both,
                    stands,
                )
            })
            .collect();
        for along in drawing.lanes() {
            let out = drawing.taxiway_m;
            drawing.taxiways.push(vec![(along, -out), (along, out)]);
        }
        for north in [1, -1] {
            let mut outwards: Vec<DesignRunway> = design
                .runways()
                .filter(|r| r.out_m.signum() == north)
                .collect();
            outwards.sort_by_key(|r| r.out_m.abs());
            drawing.join(north, &outwards);
        }
        assert_eq!(drawing.runways.len(), count, "Drawing: a runway lost");
        drawing
    }

    /// How far east the last taxi lane is, beyond the parking.
    fn east_m(&self) -> i32 {
        self.parking_m() + STAND_GAP_M * (PARKED - 1) + PARKING_CLEAR_M.1
    }

    /// How far east the parking starts.
    fn parking_m(&self) -> i32 {
        self.half_m + PARKING_CLEAR_M.0
    }

    /// How far east each taxi lane between the terminal's taxiways is.
    fn lanes(&self) -> Vec<i32> {
        let piers = i32::try_from(self.piers.len()).expect("few piers");
        let beside = (0..=piers).map(|k| k * PIERS_APART_M - self.half_m);
        beside.chain([self.east_m()]).collect()
    }

    /// Joins the terminal to the runways on one side of it, `outwards` from
    /// the nearest: the first by the taxi lanes, and the second round both
    /// ends of the first, so that nothing crosses a runway.
    fn join(&mut self, north: i32, outwards: &[DesignRunway]) {
        let (mut west, mut east) = (-self.half_m, self.east_m());
        for (i, runway) in outwards.iter().enumerate() {
            let taxiway = runway.out_m - north * TO_TAXIWAY_M;
            let (low, high) = runway.ends_m();
            let inner = north * self.taxiway_m;
            if i == 0 {
                for along in self.lanes() {
                    self.taxiways.push(vec![(along, inner), (along, taxiway)]);
                }
            } else {
                for along in [west, east] {
                    self.taxiways.push(vec![(along, inner), (along, taxiway)]);
                }
            }
            let ends = (low.min(west), high.max(east));
            self.taxiways
                .push(vec![(ends.0, taxiway), (ends.1, taxiway)]);
            self.taxiways.extend(exits(*runway, taxiway));
            if i + 1 < outwards.len() {
                (west, east) = (ends.0 - ROUND_END_M, ends.1 + ROUND_END_M);
            }
        }
        let out = north * self.taxiway_m;
        self.taxiways.push(vec![(west, out), (east, out)]);
        assert!(west < east, "join: from {west} to {east}");
    }

    /// Calls `make` with the airport as the tables of [`crate::airports`]
    /// give one.
    fn with_data<R>(&self, make: impl FnOnce(&AirportData<'_>) -> R) -> R {
        let taxiways: Vec<&[At]> = self.taxiways.iter().map(Vec::as_slice).collect();
        let west = -self.half_m - 150;
        let back = self.taxiway_m - PARKING_BACK_M;
        let (count, gap) = (PARKED.into(), STAND_GAP_M.into());
        let data = AirportData {
            code: CODE,
            grid_deg: 90,
            runways: &self.runways,
            taxiways: &taxiways,
            piers: &self.piers,
            ring: None,
            halls: &[hall((west, 0), 110, 300, 90, 24)],
            tower: ((west, 220), 70),
            parking: &[
                row((self.parking_m(), back), 90, count, 180, gap),
                row((self.parking_m(), -back), 90, count, 0, gap),
            ],
            terminals: &["Terminal"],
        };
        assert!(!data.piers.is_empty(), "with_data: no gates");
        make(&data)
    }
}

/// The ways off `runway` to `taxiway`: one at each end, one in the middle,
/// and one for jets a quarter of the way from each end.
fn exits(runway: DesignRunway, taxiway: i32) -> [Vec<At>; 5] {
    let (low, high) = runway.ends_m();
    let quarter = runway.length_m / 4;
    let middle = runway.along_m;
    [
        (low, low),
        (high, high),
        (middle, middle),
        (middle + quarter, middle + quarter + EXIT_RUN_M),
        (middle - quarter, middle - quarter - EXIT_RUN_M),
    ]
    .map(|(on, off)| vec![(on, runway.out_m), (off, taxiway)])
}

/// What stands for a designed airport's three-letter code.
const CODE: &str = "Custom";

const NO_PLANS: &[Plan] = &[];

/// Each hour's share of the arrivals, from 06:00.
const DAY: [u32; 24] = [
    6, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 7, 6, 4, 2, 0, 0, 0, 0, 1, 4,
];

const AIRLINES: &[(&str, u32)] = &[
    ("BAW", 1),
    ("DLH", 1),
    ("AFR", 1),
    ("KLM", 1),
    ("RYR", 1),
    ("EZY", 1),
    ("UAL", 1),
    ("DAL", 1),
    ("UAE", 1),
    ("SWR", 1),
];

const fn operations(
    arrivals_a_day: u32,
    turnaround_min: u64,
    types: &'static [(&'static str, u32)],
) -> Operations {
    Operations {
        code: CODE,
        name: "Your airport",
        place: "",
        note: "",
        plans: NO_PLANS,
        winds: &[(70, 250, 9), (30, 80, 8)],
        arrivals_a_day,
        profile: &DAY,
        types,
        airlines: AIRLINES,
        turnaround_min,
        staggered: false,
        short_field: &[],
        surprises: [3, 3, 2, 1, 2, 2],
    }
}

/// An airport for a small city: about one runway's worth of short flights.
const SMALL: Operations = operations(
    200,
    45,
    &[
        ("A320", 30),
        ("B738", 26),
        ("E190", 18),
        ("A321", 8),
        ("AT76", 10),
        ("DH8D", 7),
        ("PC12", 1),
    ],
);

/// An airport for a big city, more than one runway can take on a bad day.
const MEDIUM: Operations = operations(
    450,
    55,
    &[
        ("A320", 32),
        ("B738", 26),
        ("A321", 12),
        ("E190", 9),
        ("AT76", 5),
        ("DH8D", 3),
        ("B788", 5),
        ("A359", 3),
        ("A333", 2),
        ("B77W", 3),
    ],
);

/// A hub that needs two runways every day and a third on a bad one.
const LARGE: Operations = operations(
    800,
    60,
    &[
        ("A320", 32),
        ("B738", 22),
        ("A321", 14),
        ("E190", 6),
        ("AT76", 2),
        ("B788", 6),
        ("A359", 6),
        ("B77W", 6),
        ("A333", 4),
        ("A388", 2),
    ],
);
````

## Appendix C. T2: `site.rs`

A new file.

**`crates/play/src/site.rs`**

````rust
//! Where a session is played: an airport from the tables, or one the user
//! designed.

use airport::AirportConfig;
use serde::Serialize;

use crate::airports::Operations;
use crate::design::Design;
use crate::preset::{Preset, measured};
use crate::scene::Scene;

/// An airport to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Site {
    /// One made for the simulator.
    Preset(Preset),
    /// One the user designed.
    Design(Design),
}

impl From<Preset> for Site {
    fn from(preset: Preset) -> Self {
        Self::Preset(preset)
    }
}

impl From<Design> for Site {
    fn from(design: Design) -> Self {
        Self::Design(design)
    }
}

impl Site {
    /// The airport's configuration and the scene of it, each worked out once.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn open(self) -> (AirportConfig, Scene) {
        match self {
            Self::Preset(preset) => preset.open(),
            Self::Design(design) => {
                let (config, scene) = design.laid_out();
                let opened = measured(config, scene);
                assert!(
                    opened.1.field().is_some(),
                    "open: {design:?} has no taxiways"
                );
                opened
            }
        }
    }

    /// The scene alone, without measuring how far planes taxi.
    #[must_use]
    pub fn scene(self) -> Scene {
        match self {
            Self::Preset(preset) => Scene::of(preset),
            Self::Design(design) => design.laid_out().1,
        }
    }

    /// How it is run, unless it is an invented preset.
    #[must_use]
    pub fn operations(self) -> Option<&'static Operations> {
        match self {
            Self::Preset(preset) => preset.operations(),
            Self::Design(design) => Some(design.operations()),
        }
    }

    /// Sim minutes from the start of a session until its page opens: the
    /// first planes to land at a real airport or a designed one take longer
    /// to fill its gates.
    #[must_use]
    pub fn opening_minutes(self) -> u16 {
        if self.operations().is_some() { 150 } else { 75 }
    }
}
````

## Appendix D. T2: the rest of `play`

A patch for `git apply`, after appendix A.

````diff
diff --git a/crates/play/src/catalogue.rs b/crates/play/src/catalogue.rs
index 2e5c7b6..81397cc 100644
--- a/crates/play/src/catalogue.rs
+++ b/crates/play/src/catalogue.rs
@@ -132,7 +132,7 @@ mod tests {
     fn a_layout_without_a_session_is_the_session_s() {
         for preset in Preset::ALL {
             let options = SessionOptions {
-                preset,
+                site: preset.into(),
                 ..SessionOptions::default()
             };
             assert_eq!(
diff --git a/crates/play/src/demand.rs b/crates/play/src/demand.rs
index a92af2c..dc0ea6e 100644
--- a/crates/play/src/demand.rs
+++ b/crates/play/src/demand.rs
@@ -10,7 +10,7 @@ use serde::{Deserialize, Serialize};
 
 use crate::airports::Operations;
 use crate::feed::{PROFILE, arrivals_in_hour};
-use crate::preset::Preset;
+use crate::site::Site;
 
 /// The least time to an onward flight at an invented airport.
 const ONWARD_AFTER_MS: Ms = 60 * MS_PER_MINUTE;
@@ -144,26 +144,37 @@ fn owned(weights: &[(&str, u32)]) -> Vec<(String, u32)> {
 }
 
 impl Demand {
-    /// What `preset`, whose airport is `config`, is sent at `level`.
+    /// What `site`, whose airport is `config`, is sent at `level`.
     ///
     /// # Panics
     /// If `config` is not a valid airport with gates.
     #[must_use]
-    pub fn at(preset: Preset, config: &AirportConfig, level: TrafficLevel) -> Self {
-        preset.operations().map_or_else(
-            || Self::of(config, level),
-            |operations| Self::in_life(operations, level),
-        )
+    pub fn at(site: Site, config: &AirportConfig, level: TrafficLevel) -> Self {
+        match (site, site.operations()) {
+            (Site::Design(design), _) => design.demand(level),
+            (Site::Preset(_), Some(operations)) => Self::in_life(operations, level),
+            (Site::Preset(_), None) => Self::of(config, level),
+        }
     }
 
     /// What the real airport run as `operations` is sent at `level`.
-    fn in_life(operations: &'static Operations, level: TrafficLevel) -> Self {
+    pub(crate) fn in_life(operations: &'static Operations, level: TrafficLevel) -> Self {
+        Self::of_types(operations, operations.types, level)
+    }
+
+    /// What an airport run as `operations` is sent at `level` if only
+    /// `types` come there.
+    pub(crate) fn of_types(
+        operations: &'static Operations,
+        types: &[(&str, u32)],
+        level: TrafficLevel,
+    ) -> Self {
         let demand = Self {
             arrivals: Arrivals::ADay {
                 hundredths: operations.arrivals_a_day * level.percent(),
                 profile: operations.profile,
             },
-            mix: owned(operations.types),
+            mix: owned(types),
             airlines: owned(operations.airlines),
             onward_after_ms: operations.turnaround_min * MS_PER_MINUTE,
             early_departures: false,
@@ -215,12 +226,13 @@ impl Demand {
     }
 }
 
-/// How busy `preset` is at `level`, in words.
+/// How busy `site` is at `level`, in words.
 #[must_use]
-pub fn traffic_words(preset: Preset, level: TrafficLevel) -> String {
-    let demand = match preset.operations() {
-        Some(operations) => Demand::in_life(operations, level),
-        None => Demand::of(&preset.config(), level),
+pub fn traffic_words(site: Site, level: TrafficLevel) -> String {
+    let demand = match (site, site.operations()) {
+        (Site::Design(design), _) => design.demand(level),
+        (Site::Preset(_), Some(operations)) => Demand::in_life(operations, level),
+        (Site::Preset(preset), None) => Demand::of(&preset.config(), level),
     };
     demand.words(level)
 }
@@ -378,7 +390,7 @@ mod tests {
 
     #[test]
     fn a_level_says_how_many_arrivals_it_brings() {
-        let words = LEVELS.map(|level| traffic_words(Preset::MidfieldTerminal, level));
+        let words = LEVELS.map(|level| traffic_words(Preset::MidfieldTerminal.into(), level));
         assert_eq!(
             words,
             [
@@ -388,7 +400,7 @@ mod tests {
             ]
         );
         // Half of 657 is 328.5, and 120% of it 788.4.
-        let words = LEVELS.map(|level| traffic_words(Preset::Heathrow, level));
+        let words = LEVELS.map(|level| traffic_words(Preset::Heathrow.into(), level));
         assert_eq!(
             words,
             [
diff --git a/crates/play/src/lib.rs b/crates/play/src/lib.rs
index 6c7ca46..5c4b0dc 100644
--- a/crates/play/src/lib.rs
+++ b/crates/play/src/lib.rs
@@ -12,6 +12,7 @@ pub mod card;
 pub mod catalogue;
 pub mod demand;
 pub mod describe;
+pub mod design;
 pub mod disruptions;
 pub mod events;
 pub mod feed;
@@ -24,6 +25,7 @@ pub mod plans;
 pub mod preset;
 pub mod scene;
 pub mod session;
+pub mod site;
 pub mod stats;
 pub mod stops;
 pub mod surprise;
@@ -32,6 +34,8 @@ pub mod taxi;
 pub mod track;
 pub mod view;
 
+pub use design::Design;
 pub use preset::Preset;
 pub use scene::Scene;
 pub use session::{Session, SessionOptions, Speed};
+pub use site::Site;
diff --git a/crates/play/src/preset.rs b/crates/play/src/preset.rs
index 9f44dfa..e8f1f7c 100644
--- a/crates/play/src/preset.rs
+++ b/crates/play/src/preset.rs
@@ -42,7 +42,7 @@ fn in_metres(point: Point) -> At {
 /// The settings of the real airport laid out as `layout` and run as
 /// `operations`, but for its taxi table, which needs the scene. Each terminal
 /// is at the middle of its stands.
-fn real_config(layout: &AirportData<'_>, operations: &Operations) -> AirportConfig {
+pub(crate) fn real_config(layout: &AirportData<'_>, operations: &Operations) -> AirportConfig {
     assert_eq!(layout.code, operations.code, "real_config: two airports");
     let runways = layout
         .runways
@@ -88,6 +88,26 @@ fn real_config(layout: &AirportData<'_>, operations: &Operations) -> AirportConf
     config
 }
 
+/// Lets a plane that lands after a mayday stop on the runway, which is then
+/// inspected.
+pub(crate) fn set_mayday_stops(config: &mut AirportConfig) {
+    config.max_mayday_stop_ms = LONGEST_STOP_MS;
+    config.mayday_inspection_ms = MAYDAY_INSPECTION_MS;
+}
+
+/// `config` with how far planes taxi in `scene`, if its taxiways say, and
+/// the scene.
+pub(crate) fn measured(mut config: AirportConfig, scene: Scene) -> (AirportConfig, Scene) {
+    let ground = config
+        .ground
+        .as_mut()
+        .expect("an airport to play has gates");
+    ground.taxi = scene.field().map(|field| field.distances(&scene.ends));
+    let checked = config.validate();
+    assert!(checked.is_ok(), "measured: no airport: {checked:?}");
+    (config, scene)
+}
+
 /// An airport laid out on the ground, with gates, ready to play.
 #[derive(
     Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
@@ -214,19 +234,13 @@ impl Preset {
     /// Never, unless a check on its own state fails, which would be a bug here.
     #[must_use]
     pub fn open(self) -> (AirportConfig, Scene) {
-        let mut config = self.settings();
+        let config = self.settings();
         let scene = Scene::laid_out(self, &config);
-        let ground = config.ground.as_mut().expect("a preset has gates");
-        ground.taxi = scene.field().map(|field| field.distances(&scene.ends));
+        let (config, scene) = measured(config, scene);
         assert!(
-            ground.taxi.is_some() == self.row().is_some(),
+            config.ground.as_ref().is_some_and(|g| g.taxi.is_some()) == self.row().is_some(),
             "open: {self:?} measured by the wrong rule"
         );
-        assert!(
-            config.validate().is_ok(),
-            "open: {self:?} is no airport: {:?}",
-            config.validate()
-        );
         (config, scene)
     }
 
@@ -274,8 +288,7 @@ impl Preset {
                 real_config(LAYOUTS[row], &OPERATIONS[row])
             }
         };
-        config.max_mayday_stop_ms = LONGEST_STOP_MS;
-        config.mayday_inspection_ms = MAYDAY_INSPECTION_MS;
+        set_mayday_stops(&mut config);
         assert!(
             config.ground.is_some() && config.runways.iter().all(|r| r.centre_m.is_some()),
             "preset {self:?} has no gates or an unplaced runway"
diff --git a/crates/play/src/session.rs b/crates/play/src/session.rs
index 8fb8e89..975c3ff 100644
--- a/crates/play/src/session.rs
+++ b/crates/play/src/session.rs
@@ -18,6 +18,7 @@ use crate::motion::{FrameColumns, Planner, RosterEntry};
 use crate::plans::{Planning, REVIEW_MS};
 use crate::preset::Preset;
 use crate::scene::Scene;
+use crate::site::Site;
 use crate::stats::{History, SAMPLE_MS, Stats, Tally};
 use crate::stops::with_stop;
 use crate::surprise::{
@@ -79,7 +80,7 @@ pub struct SessionOptions {
     /// Seeds the traffic, the surprises and the motion.
     pub seed: u64,
     /// The airport.
-    pub preset: Preset,
+    pub site: Site,
     /// How busy it is.
     pub traffic: TrafficLevel,
     /// Whether traffic follows the day's peaks.
@@ -94,7 +95,7 @@ impl Default for SessionOptions {
     fn default() -> Self {
         Self {
             seed: 1,
-            preset: Preset::ParallelsAndCrossing,
+            site: Site::Preset(Preset::ParallelsAndCrossing),
             traffic: TrafficLevel::Normal,
             rush_hours: true,
             surprises: SurpriseLevel::Occasional,
@@ -212,9 +213,9 @@ impl Session {
     /// Never, unless a check on its own state fails, which would be a bug here.
     #[must_use]
     pub fn new(options: SessionOptions) -> Self {
-        let (config, scene) = options.preset.open();
-        let operations = options.preset.operations();
-        let demand = Demand::at(options.preset, &config, options.traffic);
+        let (config, scene) = options.site.open();
+        let operations = options.site.operations();
+        let demand = Demand::at(options.site, &config, options.traffic);
         let airport = Airport::new(config).expect("presets are valid");
         let planner = Planner::new(scene, det::mix(options.seed, TAG_SCENE), &airport);
         let airfield = Airfield::of(&airport.snapshot(), WeatherEnds::default());
@@ -350,7 +351,7 @@ impl Session {
     /// # Panics
     /// Never, unless a check on its own state fails, which would be a bug here.
     pub fn skip_to_opening(&mut self) {
-        let opening = self.options.preset.opening_minutes();
+        let opening = self.options.site.opening_minutes();
         self.skip(opening.saturating_sub(self.minutes_played()));
         assert!(
             self.minutes_played() >= opening,
diff --git a/crates/play/tests/buttons.rs b/crates/play/tests/buttons.rs
index a2cb86b..1f4b262 100644
--- a/crates/play/tests/buttons.rs
+++ b/crates/play/tests/buttons.rs
@@ -5,13 +5,15 @@
 //! run more, best with `--release`; `PLAY_BUTTON_PRESET` keeps to one
 //! preset, by its serde name.
 
+mod designs;
+
 use airport::MS_PER_HOUR;
 use airport::command::{Emergency, StopScope};
 use det::Rng;
-use play::Preset;
 use play::demand::TrafficLevel;
 use play::session::{Session, SessionOptions};
 use play::surprise::{SurpriseKind, SurpriseLevel};
+use play::{Preset, Site};
 
 const KINDS: [SurpriseKind; 6] = [
     SurpriseKind::Mayday,
@@ -95,25 +97,39 @@ fn press(session: &mut Session, rng: &mut Rng) {
     );
 }
 
+/// Presses buttons at `site` for [`hours`], all of them drawn from `seed`.
+fn press_for_hours(seed: u64, site: Site) {
+    let mut rng = Rng::new(det::mix(seed, 77));
+    let traffic = pick(&mut rng, &[TrafficLevel::Normal, TrafficLevel::Busy]);
+    let mut session = Session::new(SessionOptions {
+        seed,
+        site,
+        traffic,
+        surprises: SurpriseLevel::Occasional,
+        ..SessionOptions::default()
+    });
+    session.skip(75);
+    while session.now_ms() < hours() * MS_PER_HOUR {
+        press(&mut session, &mut rng);
+        session.skip(u16::try_from(rng.below(25)).unwrap());
+    }
+}
+
 #[test]
 #[ignore = "simulation: run by `just sims`"]
 fn the_session_survives_any_buttons_in_any_order() {
     for seed in seeds() {
         for preset in presets() {
-            let mut rng = Rng::new(det::mix(seed, 77));
-            let traffic = pick(&mut rng, &[TrafficLevel::Normal, TrafficLevel::Busy]);
-            let mut session = Session::new(SessionOptions {
-                seed,
-                preset,
-                traffic,
-                surprises: SurpriseLevel::Occasional,
-                ..SessionOptions::default()
-            });
-            session.skip(75);
-            while session.now_ms() < hours() * MS_PER_HOUR {
-                press(&mut session, &mut rng);
-                session.skip(u16::try_from(rng.below(25)).unwrap());
-            }
+            press_for_hours(seed, preset.into());
         }
     }
 }
+
+#[test]
+#[ignore = "simulation: run by `just sims`"]
+fn the_session_survives_any_buttons_at_any_design() {
+    const DESIGNS_A_SEED: u64 = 10;
+    for seed in seeds().start * DESIGNS_A_SEED..seeds().end * DESIGNS_A_SEED {
+        press_for_hours(seed, designs::random(seed).into());
+    }
+}
diff --git a/crates/play/tests/motion_seeds.rs b/crates/play/tests/motion_seeds.rs
index 7dc2cc7..9ec02a1 100644
--- a/crates/play/tests/motion_seeds.rs
+++ b/crates/play/tests/motion_seeds.rs
@@ -14,17 +14,19 @@
 //! Four real ones, where planes queue across or beside busy runways, have
 //! limits of their own: see [`most_forced`].
 
+mod designs;
+
 use std::collections::BTreeSet;
 
 use airport::command::StopScope;
 use airport::{MS_PER_HOUR, MS_PER_MINUTE, Ms};
-use play::Preset;
 use play::demand::TrafficLevel;
 use play::geom::{distance3, turn_between};
 use play::motion::FrameColumns;
 use play::session::{Session, SessionOptions};
 use play::surprise::SurpriseLevel;
 use play::track::{Leg, MAX_SPEED_DM_S, Motion, Phase};
+use play::{Preset, Site};
 
 /// A test setting from the environment, if set.
 #[expect(
@@ -44,11 +46,12 @@ fn seeds() -> std::ops::Range<u64> {
         .unwrap_or(0..1)
 }
 
-/// How long to play `preset` for: a real airport is busier, so half as long.
-fn hours(preset: Preset) -> u64 {
+/// How long to play at `site` for: a real airport or a designed one is
+/// busier, so half as long.
+fn hours(site: Site) -> u64 {
     setting("PLAY_MOTION_HOURS")
         .and_then(|h| h.parse().ok())
-        .unwrap_or(if preset.layout().is_some() { 3 } else { 6 })
+        .unwrap_or(if site.operations().is_some() { 3 } else { 6 })
 }
 
 fn presets() -> Vec<Preset> {
@@ -177,7 +180,7 @@ fn check_frame(session: &Session, now: &FrameColumns, second_ago: Option<&FrameC
 fn play_through(session: &mut Session, mut meddle: impl FnMut(&mut Session, Ms)) {
     let mut ring: Vec<FrameColumns> = vec![FrameColumns::default(); 4];
     let mut sampled: u64 = 0;
-    let end = hours(session.options().preset) * MS_PER_HOUR;
+    let end = hours(session.options().site) * MS_PER_HOUR;
     let mut t = 0;
     while t < end {
         let next = t + MS_PER_MINUTE;
@@ -207,7 +210,7 @@ fn the_planner_invariants_hold_over_disrupted_days() {
         for seed in seeds() {
             let mut session = Session::new(SessionOptions {
                 seed,
-                preset,
+                site: preset.into(),
                 surprises: SurpriseLevel::Occasional,
                 ..SessionOptions::default()
             });
@@ -247,7 +250,7 @@ fn the_planner_invariants_hold_when_a_busy_airport_reopens_after_a_long_stop() {
         for preset in presets() {
             let mut session = Session::new(SessionOptions {
                 seed,
-                preset,
+                site: preset.into(),
                 traffic: TrafficLevel::Busy,
                 surprises: SurpriseLevel::Occasional,
                 ..SessionOptions::default()
@@ -268,3 +271,48 @@ fn the_planner_invariants_hold_when_a_busy_airport_reopens_after_a_long_stop() {
         }
     }
 }
+
+/// How many of a thousand movements may be forced over all the designs.
+const MOST_FORCED_AT_DESIGNS: u64 = 40;
+
+#[test]
+#[ignore = "simulation: run by `just sims`"]
+fn the_planner_invariants_hold_at_any_design() {
+    let count = setting("PLAY_DESIGNS").map_or(20, |n| n.parse().unwrap());
+    let (mut movements, mut forced) = (0, 0);
+    for seed in seeds().start..seeds().start + count {
+        let design = designs::random(seed);
+        let mut session = Session::new(SessionOptions {
+            seed,
+            site: design.into(),
+            surprises: SurpriseLevel::Occasional,
+            ..SessionOptions::default()
+        });
+        let runway = session.scene().runways[0].name.clone();
+        let code = design.code();
+        let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
+            play_through(&mut session, |session, at| {
+                if at == 90 * MS_PER_MINUTE {
+                    assert!(session.close_runway(&runway, 30).accepted);
+                }
+            });
+        }));
+        assert!(played.is_ok(), "seed {seed} at {code}");
+        assert_eq!(
+            session.airport().stats().rejected,
+            0,
+            "seed {seed} at {code}"
+        );
+        let here = (
+            session.planner().movements(),
+            session.planner().forced_blends(),
+        );
+        if setting("PLAY_MOTION_VERBOSE").is_some() {
+            eprintln!("seed {seed} {code}: {} forced in {}", here.1, here.0);
+        }
+        movements += here.0;
+        forced += here.1;
+    }
+    eprintln!("{count} designs: {forced} forced blends in {movements} movements");
+    assert!(forced * 1_000 < movements * MOST_FORCED_AT_DESIGNS);
+}
diff --git a/crates/play/tests/plans.rs b/crates/play/tests/plans.rs
index 4cdb8a0..936aa1e 100644
--- a/crates/play/tests/plans.rs
+++ b/crates/play/tests/plans.rs
@@ -58,7 +58,7 @@ const TABLE: [Row; 22] = [
 
 fn calm_day(preset: Preset) -> Session {
     Session::new(SessionOptions {
-        preset,
+        site: preset.into(),
         traffic: TrafficLevel::Quiet,
         surprises: SurpriseLevel::Off,
         ..SessionOptions::default()
@@ -98,7 +98,7 @@ fn assert_uses(session: &Session, lands: &[&str], takes_off: &[&str]) {
         in_use(session),
         [sorted(lands), sorted(takes_off)],
         "{:?} in {:?}",
-        session.options().preset,
+        session.options().site,
         session.snapshot().wind
     );
 }
@@ -161,7 +161,7 @@ fn closing_a_runway_at_gatwick_brings_the_other_into_use_until_it_reopens() {
 fn with_planes_on_approach(preset: Preset, coming: usize) -> Session {
     let mut session = Session::new(SessionOptions {
         seed: 1,
-        preset,
+        site: preset.into(),
         surprises: SurpriseLevel::Off,
         ..SessionOptions::default()
     });
diff --git a/crates/play/tests/session.rs b/crates/play/tests/session.rs
index 13f11c9..079b409 100644
--- a/crates/play/tests/session.rs
+++ b/crates/play/tests/session.rs
@@ -18,7 +18,7 @@ use play::track::Phase;
 fn options(seed: u64, preset: Preset, surprises: SurpriseLevel) -> SessionOptions {
     SessionOptions {
         seed,
-        preset,
+        site: preset.into(),
         surprises,
         ..SessionOptions::default()
     }
diff --git a/crates/play/tests/traffic.rs b/crates/play/tests/traffic.rs
index e8b98ae..ca3e60e 100644
--- a/crates/play/tests/traffic.rs
+++ b/crates/play/tests/traffic.rs
@@ -12,7 +12,7 @@ use play::{Preset, Session, SessionOptions};
 
 /// The requests that `preset` gets in its first day at `level`.
 fn first_day(preset: Preset, level: TrafficLevel, rush_hours: bool) -> Vec<Command> {
-    let demand = Demand::at(preset, &preset.config(), level);
+    let demand = Demand::at(preset.into(), &preset.config(), level);
     let mut feed = Feed::new(3, demand, rush_hours);
     feed.fill_to(22 * MS_PER_HOUR);
     assert_eq!(feed.hours(), 24);
@@ -86,7 +86,7 @@ fn calm_days(preset: Preset) {
     for seed in 1..=3 {
         let mut session = Session::new(SessionOptions {
             seed,
-            preset,
+            site: preset.into(),
             surprises: SurpriseLevel::Off,
             ..SessionOptions::default()
         });
@@ -132,7 +132,7 @@ copes_with_a_normal_day! {
 fn a_real_airport_opens_at_half_past_eight_with_planes_at_its_gates() {
     for preset in Preset::REAL {
         let mut session = Session::new(SessionOptions {
-            preset,
+            site: preset.into(),
             ..SessionOptions::default()
         });
         session.skip_to_opening();
diff --git a/crates/play/tests/unchanged.rs b/crates/play/tests/unchanged.rs
index 0c8da1d..afb9f2e 100644
--- a/crates/play/tests/unchanged.rs
+++ b/crates/play/tests/unchanged.rs
@@ -14,7 +14,7 @@ fn digest(preset: Preset, seed: u64) -> u64 {
     use play::surprise::SurpriseKind::{Incident, Thunderstorm, WindShift};
     let mut session = Session::new(SessionOptions {
         seed,
-        preset,
+        site: preset.into(),
         traffic: TrafficLevel::Normal,
         surprises: SurpriseLevel::Frequent,
         ..SessionOptions::default()
````

## Appendix E. T2: tests

Two new files.

**`crates/play/tests/design.rs`**

````rust
//! Airports the user designs: every one that can be drawn can be played,
//! and what it says of itself is true.

mod designs;
mod shapes;

use airport::layout::{self, Relation};
use play::demand::{TrafficLevel, traffic_words};
use play::design::{Design, DesignRunway, LEAST_APART_M, TerminalPlan};
use play::field::Field;
use play::geom::{DM_PER_M, Point, crossing, distance};
use play::surprise::SurpriseLevel;
use play::view::Layout;
use play::{Session, SessionOptions, Site};
use shapes::{apart, from_line, inside, sides};

const DESIGNS: u64 = 300;

fn runway(along_m: i32, out_m: i32, length_m: i32) -> DesignRunway {
    DesignRunway {
        along_m,
        out_m,
        length_m,
    }
}

fn dm(east_m: i64, north_m: i64) -> Point {
    (east_m * DM_PER_M, north_m * DM_PER_M)
}

fn outs(design: &Design) -> Vec<i32> {
    design.runways().map(|r| r.out_m).collect()
}

#[test]
fn the_page_opens_on_a_medium_terminal_with_one_runway() {
    // Piers of 8 stands a side are 2 x 45 + 7 x 75 = 615 m long. Half that,
    // 82 m to the taxiway, 90 m to the next and 187 m to the runway come to
    // 666 m, or 670 m on the grid.
    let design = Design::default();
    assert_eq!(design.terminal(), TerminalPlan::MediumWide);
    assert_eq!(design.code(), "medium-wide/0.670.3000");
    assert_eq!(design.words(), "48 gates and 1 runway");
}

#[test]
fn a_runway_is_drawn_where_the_pointer_went_or_as_near_as_it_may_be() {
    let design = Design::default();
    let drawn = |from, to| design.drawn(from, to).unwrap().code();
    assert_eq!(
        drawn(dm(-1_210, -900), dm(1_180, -870)),
        "medium-wide/0.670.3000/0.-900.2400"
    );
    // On the terminal it moves out to 670 m, and 1 000 m beyond the other
    // runway to 1 040 m.
    assert_eq!(
        drawn(dm(1_500, -100), dm(-1_500, -100)),
        "medium-wide/0.670.3000/0.-670.3000"
    );
    assert_eq!(
        drawn(dm(0, 1_670), dm(5_000, 1_670)),
        "medium-wide/1500.1710.4000/0.670.3000"
    );
    // A press without a drag draws the shortest there is.
    assert_eq!(
        drawn(dm(0, -900), dm(0, -900)),
        "medium-wide/0.670.3000/0.-900.1500"
    );
}

#[test]
fn an_airport_has_one_to_four_runways_and_two_a_side() {
    let mut design = Design::default();
    assert!(design.without(0).is_err());
    for (north, count) in [(1_800, 2), (2_400, 3), (-2_000, 4)] {
        design = design.drawn(dm(-1_000, north), dm(1_000, north)).unwrap();
        assert_eq!(design.runways().count(), count);
    }
    // The third had no room in the north, so it went south.
    assert_eq!(outs(&design), [1_800, 670, -670, -2_000]);
    assert!(design.drawn(dm(0, 0), dm(2_000, 0)).is_err());
    assert_eq!(outs(&design.without(1).unwrap()), [1_800, -670, -2_000]);
}

#[test]
fn stretching_a_runway_leaves_its_other_end_where_it_was() {
    let design = Design::default();
    let east = design.stretched(0, true, dm(1_020, 0)).unwrap();
    assert_eq!(east.code(), "medium-wide/-250.670.2500");
    let west = design.stretched(0, false, dm(-900, 9_999)).unwrap();
    assert_eq!(west.code(), "medium-wide/300.670.2400");
}

#[test]
fn a_bigger_terminal_moves_the_runways_out_of_its_way() {
    let small = Design::of(
        TerminalPlan::SmallWide,
        &[runway(0, 560, 2_000), runway(0, 1_600, 2_000)],
    );
    let large = small.unwrap().with_terminal(TerminalPlan::MediumLong);
    assert_eq!(outs(&large), [1_860, 820]);
}

#[test]
fn what_is_taken_is_where_a_runway_may_not_go() {
    let bands = |moving| {
        let in_metres = |(south, north)| (south / DM_PER_M, north / DM_PER_M);
        let taken = Design::default().taken(moving);
        taken.into_iter().map(in_metres).collect::<Vec<_>>()
    };
    // The terminal takes 660 m each way, and the runway 1 030 m each way
    // from 670 m.
    assert_eq!(bands(None), [(-660, 1_700)]);
    assert_eq!(bands(Some(0)), [(-660, 660)]);
}

#[test]
fn an_address_leads_back_to_its_airport_and_a_bad_one_nowhere() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        assert_eq!(Design::parse(&design.code()), Ok(design));
    }
    for bad in [
        "",
        "medium-wide",
        "huge/0.670.3000",
        "medium-wide/0.660.3000",
        "medium-wide/0.675.3000",
        "medium-wide/0.670.9000",
        "medium-wide/0.670.3000.1",
        "medium-wide/0.670",
        "medium-wide/0.670.3000/",
        "medium-wide/0.670.3000/0.1700.3000",
        "medium-wide/0.99999999999.3000",
        "medium-wide/0.-2147483648.3000",
        "large-long/0.750.3000/0.1790.3000/0.-750.3000/0.-1790.3000/0.0.3000",
    ] {
        assert!(Design::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn traffic_goes_by_the_terminal_and_planes_by_the_longest_runway() {
    let of = |code| Design::parse(code).unwrap();
    let one = of("large-wide/0.670.3000");
    let three = of("large-wide/0.1710.2500/0.670.3000/0.-670.3000");
    for design in [one, three] {
        let words = traffic_words(design.into(), TrafficLevel::Normal);
        assert_eq!(words, "Normal, 800 arrivals a day");
        assert_eq!(
            design.planes_words(),
            "Long enough for every plane that comes here"
        );
    }
    let short = of("medium-wide/0.670.2000");
    assert_eq!(
        short.planes_words(),
        "Long enough only for planes up to the Airbus A320"
    );
    let words = traffic_words(short.into(), TrafficLevel::Normal);
    assert_eq!(words, "Normal, 450 arrivals a day");
}

#[test]
fn something_can_land_on_the_shortest_runway_at_every_terminal() {
    for plan in TerminalPlan::ALL {
        let mut design = Design::default().with_terminal(plan);
        design = design.stretched(0, true, dm(-9_000, 0)).unwrap();
        assert!(design.code().ends_with(".1500"), "{}", design.code());
        assert!(!design.demand(TrafficLevel::Normal).mix.is_empty());
        assert!(design.planes_words().contains("only for planes up to"));
    }
}

#[test]
fn no_runway_affects_another() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        let (config, _) = Site::from(design).open();
        let masks = config.validate().unwrap();
        let count = config.runways.len();
        let relations = layout::relations(&config.runways, &masks);
        for a in 0..count {
            for b in (0..count).filter(|&b| b != a) {
                let tie = relations[a * count + b];
                assert_eq!(tie, Relation::Independent, "{}", design.code());
            }
        }
        for pair in outs(&design).windows(2) {
            assert!(pair[0] - pair[1] >= LEAST_APART_M, "{}", design.code());
        }
    }
}

#[test]
fn everything_on_the_ground_is_clear_of_everything_else() {
    for seed in 0..DESIGNS {
        let design = designs::random(seed);
        let code = design.code();
        let scene = Site::from(design).scene();
        let field = scene.field().unwrap();
        let lines = field.taxiways().lines();
        let stands: Vec<Point> = field.stands().iter().flatten().map(|s| s.point).collect();
        for &stand in &stands {
            let near = lines.iter().map(|&l| from_line(stand, l)).min();
            assert!(near.unwrap() >= 62 * DM_PER_M, "{code}: {stand:?}");
        }
        for spot in field.parking() {
            let near = stands.iter().map(|&s| distance(s, spot.point)).min();
            assert!(near.unwrap() >= 62 * DM_PER_M, "{code}: {spot:?}");
        }
        for &line in lines {
            for block in &scene.buildings {
                let gap = sides(&block.corners).map(|side| apart(side, line)).min();
                assert!(!inside(&block.corners, line.0), "{code}: {line:?}");
                assert!(gap.unwrap() >= 40 * DM_PER_M, "{code}: {line:?} {block:?}");
            }
            for r in &scene.runways {
                let on = crossing(line.0, line.1, r.low_threshold, r.high_threshold);
                let across = on.is_some_and(|p| {
                    distance(p, line.0) > 2 * DM_PER_M && distance(p, line.1) > 2 * DM_PER_M
                });
                assert!(!across, "{code}: {line:?} crosses {}", r.name);
            }
        }
        check_queues(&code, &scene, field);
    }
}

/// No place in a queue or in the overflow parking is on a runway, and no
/// two of them are the same.
fn check_queues(code: &str, scene: &play::Scene, field: &Field) {
    let clear = |places: &[Point], least: i64| {
        for (i, &place) in places.iter().enumerate() {
            assert_eq!(scene.runways_under(place).count(), 0, "{code}: {place:?}");
            for &other in &places[i + 1..] {
                assert!(distance(place, other) >= least, "{code}: {place:?}");
            }
        }
    };
    for e in 0..scene.ends.len() {
        let queue: Vec<Point> = (1..=40).map(|k| field.queue_place(e, k).0).collect();
        clear(&queue, 30 * DM_PER_M);
    }
    let spots: Vec<Point> = (0..40).map(|i| field.spot(i).point).collect();
    clear(&spots, 70 * DM_PER_M);
}

#[test]
fn what_is_drawn_before_a_session_is_what_the_session_draws() {
    for seed in 0..10 {
        let site = Site::from(designs::random(seed));
        let session = Session::new(SessionOptions {
            site,
            ..SessionOptions::default()
        });
        let layout = Layout::of(&site.scene());
        assert_eq!(layout, session.layout());
        assert!(layout.surroundings.is_none());
    }
}

/// How many planes divert over a calm day at `code`.
fn diverted(code: &str) -> u64 {
    let mut session = Session::new(SessionOptions {
        site: Design::parse(code).unwrap().into(),
        surprises: SurpriseLevel::Off,
        ..SessionOptions::default()
    });
    session.skip(24 * 60);
    session.stats().diverted
}

const ONE_TO_FOUR: [&str; 4] = [
    "/0.670.3000",
    "/0.670.3000/0.-670.3000",
    "/0.1710.3000/0.670.3000/0.-670.3000",
    "/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000",
];

#[test]
#[ignore = "simulation: run by `just sims`"]
fn a_terminal_needs_enough_runways() {
    assert_eq!(diverted("small-wide/0.560.3000"), 0);
    for (i, runways) in ONE_TO_FOUR.iter().enumerate() {
        assert_eq!(diverted(&format!("medium-wide{runways}")), 0);
        let large = diverted(&format!("large-wide{runways}"));
        assert_eq!(large > 0, i == 0, "large with {} runways", i + 1);
    }
}
````

**`crates/play/tests/designs/mod.rs`**

````rust
//! Airports someone might draw, for the tests.

use det::Rng;
use play::Design;
use play::design::{MAX_RUNWAYS, TerminalPlan};
use play::geom::{DM_PER_M, Point};

/// A place on the drawing page, on the airport or well off it.
fn somewhere(rng: &mut Rng) -> Point {
    let mut metres = |most: i64| {
        let up_to = u64::try_from(2 * most).unwrap();
        (i64::try_from(rng.below(up_to)).unwrap() - most) * DM_PER_M
    };
    (metres(4_000), metres(3_000))
}

/// An airport drawn at random: a terminal, up to three runways more than
/// the first, and each of them moved and stretched.
pub fn random(seed: u64) -> Design {
    let mut rng = Rng::new(seed);
    let plans = u64::try_from(TerminalPlan::ALL.len()).unwrap();
    let plan = TerminalPlan::ALL[usize::try_from(rng.below(plans)).unwrap()];
    let mut design = Design::default().with_terminal(plan);
    let most = u64::try_from(MAX_RUNWAYS).unwrap();
    for _ in 0..rng.below(most) {
        let (from, to) = (somewhere(&mut rng), somewhere(&mut rng));
        design = design.drawn(from, to).unwrap_or(design);
    }
    for i in 0..design.runways().count() {
        design = design.moved(i, somewhere(&mut rng)).unwrap_or(design);
        let eastern = rng.below(2) == 0;
        design = design.stretched(i, eastern, somewhere(&mut rng)).unwrap();
    }
    design
}
````

## Appendix F. T2: `play-wasm`

A new file, then a patch for `git apply`.

**`crates/play-wasm/src/design.rs`**

````rust
//! The airport the user designs, for the drawing page. See `play::Design`.

use wasm_bindgen::prelude::{JsError, wasm_bindgen};

use crate::{Layout, TerminalPlan, TrafficLevel};

/// A runway of a design, in metres from the middle of the terminal.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignRunway {
    /// How far east its middle is.
    #[wasm_bindgen(js_name = alongM)]
    pub along_m: i32,
    /// How far north it is.
    #[wasm_bindgen(js_name = outM)]
    pub out_m: i32,
    /// Its length.
    #[wasm_bindgen(js_name = lengthM)]
    pub length_m: i32,
}

/// An airport the user designed, always one that can be played. Nothing
/// changes a design: each change gives another. Points are decimetres east
/// and north of the middle of the terminal, as in [`Layout`].
#[wasm_bindgen]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Design {
    inner: play::Design,
}

/// A change that `play` made, or the reason it didn't.
fn changed(change: Result<play::Design, &'static str>) -> Result<Design, JsError> {
    change.map(|inner| Design { inner }).map_err(JsError::new)
}

impl Design {
    pub(crate) fn site(&self) -> play::Site {
        self.inner.into()
    }
}

#[wasm_bindgen]
impl Design {
    /// The design the drawing page opens on.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The design with this code.
    ///
    /// # Errors
    /// If there is none.
    pub fn parse(code: &str) -> Result<Design, JsError> {
        changed(play::Design::parse(code))
    }

    /// Its code: the same for the same airport, and fit for an address.
    #[must_use]
    pub fn code(&self) -> String {
        self.inner.code()
    }

    /// Its terminal.
    #[must_use]
    pub fn terminal(&self) -> TerminalPlan {
        self.inner.terminal().into()
    }

    /// Its runways, from north to south.
    #[must_use]
    pub fn runways(&self) -> Vec<DesignRunway> {
        self.inner
            .runways()
            .map(|r| DesignRunway {
                along_m: r.along_m,
                out_m: r.out_m,
                length_m: r.length_m,
            })
            .collect()
    }

    /// The same runways round another terminal.
    #[wasm_bindgen(js_name = withTerminal)]
    #[must_use]
    pub fn with_terminal(&self, terminal: TerminalPlan) -> Design {
        Design {
            inner: self.inner.with_terminal(terminal.into()),
        }
    }

    /// The same airport with a runway drawn from one point to another.
    ///
    /// # Errors
    /// If there is no room for it.
    pub fn drawn(&self, x: i32, y: i32, to_x: i32, to_y: i32) -> Result<Design, JsError> {
        let (from, to) = ((x.into(), y.into()), (to_x.into(), to_y.into()));
        changed(self.inner.drawn(from, to))
    }

    /// The same airport with the middle of runway `runway` near a point.
    ///
    /// # Errors
    /// If there is no room for it, or no such runway.
    pub fn moved(&self, runway: usize, x: i32, y: i32) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.moved(runway, (x.into(), y.into())))
    }

    /// The same airport with the eastern end of runway `runway`, or the
    /// western, near a point.
    ///
    /// # Errors
    /// If there is no such runway.
    pub fn stretched(
        &self,
        runway: usize,
        eastern: bool,
        x: i32,
        y: i32,
    ) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.stretched(runway, eastern, (x.into(), y.into())))
    }

    /// The same airport without runway `runway`.
    ///
    /// # Errors
    /// If it is the only one, or there is no such runway.
    pub fn without(&self, runway: usize) -> Result<Design, JsError> {
        self.check(runway)?;
        changed(self.inner.without(runway))
    }

    /// Where no runway may go, or where runway `moving` may not: the south
    /// and north edge of each band in turn.
    ///
    /// # Panics
    /// Never, unless a check on its own state fails, which would be a bug here.
    #[must_use]
    pub fn taken(&self, moving: Option<usize>) -> Vec<i32> {
        let moving = moving.filter(|&i| i < self.inner.runways().count());
        let bands = self.inner.taken(moving);
        let edges = bands.into_iter().flat_map(|(south, north)| [south, north]);
        edges
            .map(|dm| i32::try_from(dm).expect("a few kilometres"))
            .collect()
    }

    /// The layout of the airport, as its session would give it.
    #[must_use]
    pub fn layout(&self) -> Layout {
        play::view::Layout::of(&self.site().scene()).into()
    }

    /// What it comes to, such as "48 gates and 2 runways".
    #[must_use]
    pub fn words(&self) -> String {
        self.inner.words()
    }

    /// Which planes its longest runway is long enough for, in words.
    #[wasm_bindgen(js_name = planesWords)]
    #[must_use]
    pub fn planes_words(&self) -> String {
        self.inner.planes_words()
    }

    /// How busy it is at `level`, in words.
    #[wasm_bindgen(js_name = trafficWords)]
    #[must_use]
    pub fn traffic_words(&self, level: TrafficLevel) -> String {
        play::demand::traffic_words(self.site(), level.into())
    }

    fn check(&self, runway: usize) -> Result<(), JsError> {
        if runway < self.inner.runways().count() {
            Ok(())
        } else {
            Err(JsError::new("There is no such runway"))
        }
    }
}
````

````diff
diff --git a/crates/play-wasm/src/enums.rs b/crates/play-wasm/src/enums.rs
index b7758fb..4be060e 100644
--- a/crates/play-wasm/src/enums.rs
+++ b/crates/play-wasm/src/enums.rs
@@ -77,6 +77,24 @@ mirror! {
     }
 }
 
+mirror! {
+    /// A terminal to build an airport round.
+    TerminalPlan = play::design::TerminalPlan {
+        /// 20 gates on one long pier.
+        SmallLong = 0,
+        /// 20 gates on two short piers.
+        SmallWide = 1,
+        /// 48 gates on two long piers.
+        MediumLong = 2,
+        /// 48 gates on three shorter piers.
+        MediumWide = 3,
+        /// 80 gates on four long piers.
+        LargeLong = 4,
+        /// 80 gates on five shorter piers.
+        LargeWide = 5,
+    }
+}
+
 mirror! {
     /// What a building is, which says how it is drawn.
     BuildingKind = play::scene::BuildingKind {
diff --git a/crates/play-wasm/src/lib.rs b/crates/play-wasm/src/lib.rs
index b8b254f..f125a70 100644
--- a/crates/play-wasm/src/lib.rs
+++ b/crates/play-wasm/src/lib.rs
@@ -9,13 +9,16 @@
 
 use wasm_bindgen::prelude::{JsError, wasm_bindgen};
 
+mod design;
 mod enums;
 mod values;
 
+pub use design::{Design, DesignRunway};
+
 pub use enums::{
     AreaKind, BuildingKind, DisruptionKind, Emergency, EventKind, GroundKind, LineKind, Phase,
     Preset, Reason, RunwayMode, Severity, Shape, Speed, StopScope, Surface, SurpriseKind,
-    SurpriseLevel, TrafficLevel, Visibility, WakeClass,
+    SurpriseLevel, TerminalPlan, TrafficLevel, Visibility, WakeClass,
 };
 
 pub use values::{
@@ -44,7 +47,7 @@ pub fn time_at(at_s: u32) -> String {
 #[wasm_bindgen(js_name = trafficWords)]
 #[must_use]
 pub fn traffic_words(preset: Preset, level: TrafficLevel) -> String {
-    play::demand::traffic_words(preset.into(), level.into())
+    play::demand::traffic_words(play::Preset::from(preset).into(), level.into())
 }
 
 /// A card for each real airport, all of it in words.
@@ -90,25 +93,27 @@ impl SessionOptions {
     #[wasm_bindgen(constructor)]
     #[must_use]
     pub fn new() -> Self {
-        Self::from(play::SessionOptions::default())
+        Self::default()
     }
 }
 
 impl Default for SessionOptions {
     fn default() -> Self {
-        Self::new()
-    }
-}
-
-impl From<play::SessionOptions> for SessionOptions {
-    fn from(o: play::SessionOptions) -> Self {
+        let play::SessionOptions {
+            seed,
+            site: _,
+            traffic,
+            rush_hours,
+            surprises,
+            speed,
+        } = play::SessionOptions::default();
         Self {
-            seed: o.seed,
-            preset: o.preset.into(),
-            traffic: o.traffic.into(),
-            rush_hours: o.rush_hours,
-            surprises: o.surprises.into(),
-            speed: o.speed.into(),
+            seed,
+            preset: play::Preset::default().into(),
+            traffic: traffic.into(),
+            rush_hours,
+            surprises: surprises.into(),
+            speed: speed.into(),
         }
     }
 }
@@ -117,7 +122,7 @@ impl From<SessionOptions> for play::SessionOptions {
     fn from(o: SessionOptions) -> Self {
         Self {
             seed: o.seed,
-            preset: o.preset.into(),
+            site: play::Preset::from(o.preset).into(),
             traffic: o.traffic.into(),
             rush_hours: o.rush_hours,
             surprises: o.surprises.into(),
@@ -146,6 +151,19 @@ impl Session {
         })
     }
 
+    /// A new session at an airport the user designed: `options` but for its
+    /// preset.
+    #[wasm_bindgen(js_name = ofDesign)]
+    #[must_use]
+    pub fn of_design(design: &Design, options: &SessionOptions) -> Self {
+        Self {
+            inner: play::Session::new(play::SessionOptions {
+                site: design.site(),
+                ..(*options).into()
+            }),
+        }
+    }
+
     /// Moves sim time on by `real_elapsed_ms` (capped at 250) times the speed.
     pub fn tick(&mut self, real_elapsed_ms: u32) {
         self.inner.tick(real_elapsed_ms);
````


import { beforeAll, expect, test } from "bun:test";
import {
  type PlainAirportCard,
  type PlainLayout,
  type Spot,
  changeDesign,
  copyCatalogue,
  copyLayout,
  copyLayoutOf,
  readDesign,
  takenBands,
} from "./live";
import { seedsToPlay } from "./sims";
import init, {
  AreaKind,
  BuildingKind,
  Design,
  DisruptionKind,
  GroundKind,
  LineKind,
  Preset,
  RunwayMode,
  Session,
  SessionOptions,
  Speed,
  StopScope,
  SurpriseKind,
  TerminalPlan,
} from "./wasm/airport_play_wasm.js";

beforeAll(async () => {
  const bytes = await Bun.file(new URL("./wasm/airport_play_wasm_bg.wasm", import.meta.url)).arrayBuffer();
  await init({ module_or_path: bytes });
});

/** Runs the native command-line program from the repository root. */
function native(args: string[]): string {
  const run = Bun.spawnSync(["cargo", "run", "--quiet", "--package", "airport-sim", "--", ...args], {
    cwd: new URL("../..", import.meta.url).pathname,
    stdin: "ignore",
    stderr: "inherit",
  });
  if (run.exitCode !== 0) throw new Error(`airport-sim ${args.join(" ")} failed`);
  return run.stdout.toString().trim();
}

/** One frame as `airport-sim play` prints it. */
interface Frame {
  at_s: number;
  ids: number[];
  x: number[];
  y: number[];
  z: number[];
  heading: number[];
  phase: number[];
  flags: number[];
}

/** One disruption as `airport-sim play` prints it. */
interface Disruption {
  number: number;
  kind: string;
  at_s: number;
  ended_s: number | null;
  text: string;
  detail: string;
}

interface Stand {
  point: Spot;
  heading_dd: number;
}

/** The left, bottom, right and top edges of a box. */
type Edges = [number, number, number, number];

/** The layout as `airport-sim play` prints it. */
interface Layout {
  runways: {
    name: string;
    low: string;
    high: string;
    low_threshold: Spot;
    high_threshold: Spot;
    width_dm: number;
    low_displaced_dm: number;
    high_displaced_dm: number;
  }[];
  terminals: { name: string; point: Spot; stands: Stand[] }[];
  remote_stands: Stand[];
  taxi_points: number[];
  taxi_offsets: number[];
  ring: { centre: Spot; radius: number };
  buildings: { kind: string; corners: Spot[]; height_dm: number }[];
  aprons: Spot[][];
  taxiway_width_dm: number;
  view_deg: number;
  plane_percent: number;
  /** A design of the user's own has none. */
  surroundings: {
    ground: string;
    fence: Spot[];
    patches: { kind: string; corners: Spot[] }[];
    lines: { kind: string; points: Spot[] }[];
    names: { text: string; point: Spot; bearing_deg: number | null }[];
  } | null;
  bounds: Edges;
  airfield_bounds: Edges;
}

/** What `airport-sim play` prints. */
interface Summary {
  end_ms: number;
  fingerprint: string;
  frames: Frame[];
  disruptions: Disruption[];
  layout: Layout;
}

/** The enum member of `e` that the native program writes as `name`. */
function member<E extends object>(e: E, name: string): number {
  return (e as Record<string, number>)[name.replace(/(?:^|_)([a-z])/g, (_, letter) => letter.toUpperCase())]!;
}

/** A layout the native program printed, as the page keeps one. */
function plain(l: Layout): PlainLayout {
  const stand = ({ point: [x, y], heading_dd }: Stand) => ({ x, y, heading: heading_dd });
  const [minX, minY, maxX, maxY] = l.bounds;
  const [groundMinX, groundMinY, groundMaxX, groundMaxY] = l.airfield_bounds;
  return {
    runways: l.runways.map((r) => ({
      name: r.name,
      low: r.low,
      high: r.high,
      lowX: r.low_threshold[0],
      lowY: r.low_threshold[1],
      highX: r.high_threshold[0],
      highY: r.high_threshold[1],
      widthDm: r.width_dm,
      lowDisplacedDm: r.low_displaced_dm,
      highDisplacedDm: r.high_displaced_dm,
    })),
    terminals: l.terminals.map(({ name, point: [x, y], stands }) => ({ name, x, y, stands: stands.map(stand) })),
    remoteStands: l.remote_stands.map(stand),
    taxiPoints: Int32Array.from(l.taxi_points),
    taxiOffsets: Uint32Array.from(l.taxi_offsets),
    buildings: l.buildings.map((b) => ({
      kind: member(BuildingKind, b.kind),
      corners: b.corners,
      heightDm: b.height_dm,
    })),
    aprons: l.aprons,
    taxiwayWidthDm: l.taxiway_width_dm,
    viewDeg: l.view_deg,
    planePercent: l.plane_percent,
    surroundings: l.surroundings
      ? {
          ground: member(GroundKind, l.surroundings.ground),
          fence: l.surroundings.fence,
          patches: l.surroundings.patches.map((p) => ({ kind: member(AreaKind, p.kind), corners: p.corners })),
          lines: l.surroundings.lines.map((line) => ({ kind: member(LineKind, line.kind), points: line.points })),
          names: l.surroundings.names.map(({ text, point: [x, y], bearing_deg }) => ({
            text,
            x,
            y,
            bearingDeg: bearing_deg ?? undefined,
          })),
        }
      : undefined,
    ring: { x: l.ring.centre[0], y: l.ring.centre[1], radius: l.ring.radius },
    minX,
    minY,
    maxX,
    maxY,
    groundMinX,
    groundMinY,
    groundMaxX,
    groundMaxY,
  };
}

/** The session's frame now, in the shape the native summary prints. */
function frameOf(session: Session): Frame {
  return {
    at_s: session.nowS(),
    ids: Array.from(session.aircraftIds()),
    x: Array.from(session.aircraftX()),
    y: Array.from(session.aircraftY()),
    z: Array.from(session.aircraftZ()),
    heading: Array.from(session.aircraftHeading()),
    phase: Array.from(session.aircraftPhase()),
    flags: Array.from(session.aircraftFlags()),
  };
}

/** The session's disruptions now, in the shape the native summary prints. */
function disruptionsOf(session: Session): Disruption[] {
  return session.disruptions().map((d) => ({
    number: d.number,
    kind: DisruptionKind[d.kind].replace(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase(),
    at_s: d.atS,
    ended_s: d.endedS ?? null,
    text: d.text,
    detail: d.detail,
  }));
}

/** Ticks a session at 120x in 250 ms steps (30 sim seconds each) up to `endS`, taking a frame at each of `times`. */
function playTo(session: Session, endS: number, times: number[]): Frame[] {
  session.setSpeed(Speed.X120);
  const frames: Frame[] = [];
  const wanted = new Set(times);
  while (session.nowS() < endS) {
    session.tick(250);
    if (wanted.has(session.nowS())) frames.push(frameOf(session));
  }
  return frames;
}

const HOURS = 3;
const RUNS = [
  ["0", "parallels_and_crossing", Preset.ParallelsAndCrossing],
  ["1", "single_runway", Preset.SingleRunway],
  ["2", "close_parallels", Preset.CloseParallels],
  ["7", "midfield_terminal", Preset.MidfieldTerminal],
  ["18446744073709551615", "san_francisco", Preset.SanFrancisco],
] as const;

// Run-it-twice, across the two builds (P8): the same session played in the
// browser's WebAssembly and natively by `airport-sim play` reaches the same
// fingerprint, with the same aircraft in the same places at every frame the
// native summary takes. The last seed is the largest `u64`.
test.each(seedsToPlay(RUNS))(
  "the live session agrees in WebAssembly and natively for seed %s at %s",
  (seed, presetName, preset) => {
    const summary = JSON.parse(
      native(["play", "--seed", seed, "--hours", String(HOURS), "--preset", presetName]),
    ) as Summary;
    expect(summary.frames.length).toBe(HOURS * 2);

    const options = new SessionOptions();
    options.seed = BigInt(seed);
    options.preset = preset;
    const session = new Session(options);
    options.free();
    const frames = playTo(
      session,
      summary.end_ms / 1000,
      summary.frames.map((f) => f.at_s),
    );
    expect(frames).toEqual(summary.frames);
    expect(session.fingerprint()).toBe(summary.fingerprint);
    expect(summary.disruptions.length).toBeGreaterThan(0);
    expect(disruptionsOf(session)).toEqual(summary.disruptions);
    session.free();
  },
  300_000,
);

// The user's commands and disruptions reach the session through the bindings,
// and a refusal says why.
test("commands are carried out, or refused with a reason", () => {
  const options = new SessionOptions();
  options.preset = Preset.MidfieldTerminal;
  const session = new Session(options);
  options.free();
  session.skip(75);
  const first = session.layout().runways[0]!.name;
  for (const result of [
    session.closeRunway(first, 30),
    session.setWind(250, 18, 28),
    session.groundStop(StopScope.Departures),
    session.liftGroundStop(),
    session.setRunwayMode(first, RunwayMode.Landings),
    session.trigger(SurpriseKind.Thunderstorm),
    session.trigger(SurpriseKind.Fog),
  ]) {
    expect(result.accepted).toBe(true);
    expect(result.message).toBe("");
  }
  const unknown = session.closeRunway("no such runway", 30);
  expect(unknown.accepted).toBe(false);
  expect(unknown.message).not.toBe("");
  const refused = session.trigger(SurpriseKind.Thunderstorm);
  expect(refused.accepted).toBe(false);
  expect(refused.message).toBe("There is already a thunderstorm");
  session.free();
});

// Skipping ahead reaches the same airport as playing there.
test("a skip in WebAssembly agrees with a native run", () => {
  const summary = JSON.parse(
    native(["play", "--seed", "9", "--hours", "2", "--preset", "midfield_terminal"]),
  ) as Summary;

  const options = new SessionOptions();
  options.seed = 9n;
  options.preset = Preset.MidfieldTerminal;
  const session = new Session(options);
  options.free();
  session.skipToOpening();
  expect(session.nowS()).toBe(75 * 60);
  const end = summary.end_ms / 1000;
  const frames = playTo(session, end, [end]);
  expect(frames).toEqual(summary.frames.slice(-1));
  expect(session.fingerprint()).toBe(summary.fingerprint);
  session.free();
}, 300_000);

// Paris has slanted runways, displaced thresholds and a round terminal.
test("a real airport's layout is the same in WebAssembly and natively", () => {
  const summary = JSON.parse(native(["play", "--hours", "1", "--preset", "charles_de_gaulle"])) as Summary;
  const options = new SessionOptions();
  options.preset = Preset.CharlesDeGaulle;
  const session = new Session(options);
  options.free();
  const layout = copyLayout(session);
  session.free();
  expect(layout.buildings.some((b) => b.corners.length === 24)).toBe(true);
  expect(layout).toEqual(plain(summary.layout));
  expect(copyLayoutOf(Preset.CharlesDeGaulle)).toEqual(layout);
});

/** A card as `airport-sim airports` prints it. */
type Card = Omit<PlainAirportCard, "preset" | "sharePercent"> & { preset: string; share_percent: number };

test("the airports to choose from are the same in WebAssembly and natively", () => {
  const cards = JSON.parse(native(["airports"])) as Card[];
  expect(cards).toHaveLength(10);
  expect(copyCatalogue()).toEqual(
    cards.map(({ preset, share_percent, ...words }) => ({
      ...words,
      preset: member(Preset, preset),
      sharePercent: share_percent,
    })),
  );
});

/** A design on each of the six terminals, with one to four runways between them. */
const DESIGNS = [
  [TerminalPlan.SmallLong, "small-long/0.750.3000"],
  [TerminalPlan.SmallWide, "small-wide/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000"],
  [TerminalPlan.MediumLong, "medium-long/0.820.3000/0.-820.2400"],
  [TerminalPlan.MediumWide, "medium-wide/0.670.3000/-300.-680.2800"],
  [TerminalPlan.LargeLong, "large-long/0.750.3000/0.-750.2800/0.-1800.3000"],
  [TerminalPlan.LargeWide, "large-wide/0.1710.3000/0.670.3000"],
] as const;

/** Requires the design with this code to have the layout `airport-sim play` prints for it. */
function sameLayout(code: string) {
  const summary = JSON.parse(native(["play", "--design", code, "--hours", "1"])) as Summary;
  expect(summary.layout.surroundings).toBeNull();
  expect(readDesign(code).layout).toEqual(plain(summary.layout));
}

test("the design the drawing page opens on has the same layout in WebAssembly and natively", () => {
  sameLayout(readDesign().code);
}, 300_000);

test.each(DESIGNS)(
  "a design on terminal %s has the same layout in WebAssembly and natively: %s",
  (terminal, code) => {
    const design = readDesign(code);
    expect(design.code).toBe(code);
    expect(design.terminal).toBe(terminal);
    sameLayout(code);
  },
  300_000,
);

// A code from an address that means nothing, and changes the page can't make.
test("a design that can't be is refused with a reason", () => {
  expect(() => readDesign("huge/0.670.3000")).toThrow(
    new Error("That address isn't of an airport anyone could draw here"),
  );
  const four = "medium-wide/0.1710.3000/0.670.3000/0.-670.3000/0.-1710.3000";
  expect(changeDesign(four, (d) => d.drawn(-15000, 0, 15000, 0))).toBe("An airport here can have four runways at most");
  expect(changeDesign(readDesign().code, (d) => d.without(0))).toBe("An airport needs a runway");
  const drawn = changeDesign("medium-wide/0.670.3000", (d) => d.drawn(-12100, -9000, 11800, -8700));
  expect(drawn).toMatchObject({ code: "medium-wide/0.670.3000/0.-900.2400" });
});

test("the bands where no runway may go leave out the one being moved", () => {
  expect(takenBands("medium-wide/0.670.3000")).toEqual([[-6600, 17000]]);
  expect(takenBands("medium-wide/0.670.3000", 0)).toEqual([[-6600, 6600]]);
});

// Run-it-twice, across the two builds, at an airport of the user's own.
test("a session at a design agrees in WebAssembly and natively", () => {
  const code = "large-long/0.750.3000/0.-750.2800/0.-1800.3000";
  const summary = JSON.parse(native(["play", "--seed", "5", "--hours", String(HOURS), "--design", code])) as Summary;
  expect(summary.frames.length).toBe(HOURS * 2);

  const design = Design.parse(code);
  const options = new SessionOptions();
  options.seed = 5n;
  const session = Session.ofDesign(design, options);
  options.free();
  design.free();
  const frames = playTo(
    session,
    summary.end_ms / 1000,
    summary.frames.map((f) => f.at_s),
  );
  expect(frames).toEqual(summary.frames);
  expect(session.fingerprint()).toBe(summary.fingerprint);
  expect(disruptionsOf(session)).toEqual(summary.disruptions);
  session.free();
}, 300_000);

// An address says `draw` or `custom` where it would name an airport.
test("no airport's code is a word an address has taken", () => {
  const codes = copyCatalogue().map((c) => c.code.toLowerCase());
  expect(codes.length).toBeGreaterThan(0);
  expect(codes).not.toContain("draw");
  expect(codes).not.toContain("custom");
});

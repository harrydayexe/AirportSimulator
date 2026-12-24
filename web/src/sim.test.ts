import { beforeAll, expect, test } from "bun:test";
import * as wasmModule from "./wasm/airport_sim_wasm.js";
import init, { demoScenario, mistakes, runScenario, runTrial } from "./wasm/airport_sim_wasm.js";
import type { AirportConfig, Replay, RunResult } from "./sim";
import { describe as describeRecord, frameAt, prepare } from "./replay";
import { seedsToPlay } from "./sims";
import { buildTimeline } from "./timeline";

beforeAll(async () => {
  const bytes = await Bun.file(new URL("./wasm/airport_sim_wasm_bg.wasm", import.meta.url)).arrayBuffer();
  await init({ module_or_path: bytes });
});

/** Runs the native command-line program from the repository root. */
function native(args: string[], stdin?: string): string {
  const run = Bun.spawnSync(["cargo", "run", "--quiet", "--package", "airport-sim", "--", ...args], {
    cwd: new URL("../..", import.meta.url).pathname,
    stdin: stdin === undefined ? "ignore" : new TextEncoder().encode(stdin),
    stderr: "inherit",
  });
  if (run.exitCode !== 0) throw new Error(`airport-sim ${args.join(" ")} failed`);
  return run.stdout.toString().trim();
}

// Run-it-twice, across the two builds: the browser's WebAssembly and the
// native program must agree on every output and on the final fingerprint.
// The last seed is above 2^32 and the largest `u64`: seeds printed by a bulk
// native run must replay in the browser.
test.each(seedsToPlay(["1", "7", "123456", "18446744073709551615"]))(
  "WebAssembly and native agree for seed %s",
  (seed) => {
    const scenario = demoScenario(BigInt(seed), 4, 45, 40);
    expect(native(["gen", "--seed", String(seed), "--hours", "4", "--arrivals", "45", "--departures", "40"])).toBe(
      scenario,
    );

    const wasm = runScenario(scenario);
    expect(runScenario(scenario)).toBe(wasm);
    const fromNative = native(["run", "-", "--json"], scenario);
    expect(JSON.parse(fromNative).end.fingerprint).toBe(JSON.parse(wasm).end.fingerprint);
    expect(fromNative).toBe(wasm);
  },
  300_000,
);

/** Fails at the first trace entry where `actual` differs from `expected`, naming it. */
function expectSameReplay(actual: Replay, expected: Replay): void {
  expect(actual.start).toEqual(expected.start);
  const shorter = Math.min(actual.trace.length, expected.trace.length);
  for (let entry = 0; entry < shorter; entry++) {
    if (JSON.stringify(actual.trace[entry]) !== JSON.stringify(expected.trace[entry])) {
      expect({ entry, record: actual.trace[entry] }).toEqual({ entry, record: expected.trace[entry] });
    }
  }
  expect(actual.trace.length).toBe(expected.trace.length);
  expect(actual.end).toEqual(expected.end);
}

// Run it twice (spec ticket F2): a replicated trial played twice natively and
// once as WebAssembly gives the same replay, compared trace entry by entry, at
// every fault level. The last seed is the largest `u64`.
const LEVELS = ["calm", "rough", "hostile"] as const;
const TRIAL_SEEDS = seedsToPlay(["0", "1", "42", "18446744073709551615"]);
test.each(LEVELS.flatMap((level) => TRIAL_SEEDS.map((seed) => [level, seed] as const)))(
  "a %s trial from seed %s replays the same natively, twice, and as WebAssembly",
  (level, seed) => {
    const args = ["replay", "--seed", seed, "--level", level, "--json"];
    const first = native(args);
    const second = native(args);
    const wasm = runTrial(BigInt(seed), level);
    const [one, two, browser] = [first, second, wasm].map((json) => JSON.parse(json) as Replay);
    expect(one!.trace.length).toBeGreaterThan(1_000);
    expect([one!.seed, one!.level]).toEqual([seed, level]);
    expectSameReplay(two!, one!);
    expectSameReplay(browser!, one!);
    expect(second).toBe(first);
    expect(wasm).toBe(first);
  },
  300_000,
);

test("runScenario reports a bad scenario", () => {
  expect(() => runScenario("{")).toThrow("invalid scenario");
});

test("runScenario reports an invalid airport", () => {
  const noRunways = JSON.stringify({ airport: { name: "X", runways: [] }, commands: [] });
  expect(() => runScenario(noRunways)).toThrow("invalid airport");
});

test("runTrial replays a replicated run with everything the replica view needs", () => {
  const replay = JSON.parse(runTrial(3n, "rough")) as Replay;
  expect([replay.seed, replay.level, replay.replicas]).toEqual(["3", "rough", 3]);
  expect(replay.start.map((s) => [s.node, s.view.kind])).toEqual([
    [0, "driver"],
    [1, "replica"],
    [2, "replica"],
    [3, "replica"],
  ]);
  expect(replay.end).toMatchObject({ outcome: "passed", answered: 120, commands: 120 });
  const events = new Set(replay.trace.map((r) => r.event));
  for (const event of ["sent", "requested", "delivered", "received", "dropped", "changed", "applied", "healed"]) {
    expect(events.has(event as never)).toBe(true);
  }
  // The trace is in time order, and the replicas end having applied the same
  // entries, with the same fingerprint.
  expect(replay.trace.every((r, i) => i === 0 || replay.trace[i - 1]!.at <= r.at)).toBe(true);
  const ends = [1, 2, 3].map((node) => {
    const views = replay.trace.flatMap((r) => (r.event === "changed" && r.node === node ? [r.view] : []));
    const last = views.at(-1);
    return last?.kind === "replica" ? [last.applied, last.fingerprint] : undefined;
  });
  expect(ends[0]![0]).toBeGreaterThanOrEqual(120);
  expect(ends[1]).toEqual(ends[0]!);
  expect(ends[2]).toEqual(ends[0]!);
});

// The replica view walks a real replay: it pairs every message with the
// record that closed it, ends with each replica's last view, and writes each
// record as the native program's trace does.
test("the replica view walks a real replay as the native trace tells it", () => {
  const replay = JSON.parse(runTrial(3n, "hostile")) as Replay;
  const walk = prepare(replay);
  const closings = replay.trace.filter((r) => ["delivered", "received", "dropped"].includes(r.event)).length;
  expect(walk.flights.filter((f) => f.fate !== "open").length).toBe(closings);
  // Only messages sent near the end can still be in the air when it stops.
  for (const f of walk.flights.filter((f) => f.fate === "open")) expect(f.sentAt).toBeGreaterThan(walk.endAt - 1000);
  for (const f of walk.flights) expect(f.endAt).toBeGreaterThanOrEqual(f.sentAt);

  const end = frameAt(walk, replay.trace.length, walk.endAt);
  expect(end.finished).toBe(true);
  expect(end.blocked).toEqual([]);
  expect(end.nodes.some((n) => n.crashed)).toBe(false);
  for (const n of end.nodes) {
    const last = replay.trace.findLast((r) => r.event === "changed" && r.node === n.node);
    expect(last?.event === "changed" && last.view).toEqual(n.view);
  }

  const lines = native(["replay", "--seed", "3", "--level", "hostile", "--trace"])
    .split("\n")
    .map((line) => line.trimStart())
    .filter((line) => /^\d+ ms {2}/.test(line));
  expect(lines).toEqual(replay.trace.map((r) => `${r.at} ms  ${describeRecord(r)}`));
}, 300_000);

test("runTrial reports an unknown level", () => {
  expect(() => runTrial(1n, "stormy")).toThrow("stormy is not a level");
});

// A new export must be a deliberate change.
test("the WebAssembly module exports exactly the documented functions", () => {
  const functions = Object.entries(wasmModule)
    .filter(([, value]) => typeof value === "function")
    .map(([name]) => name)
    .sort();
  expect(functions).toEqual(["default", "demoScenario", "initSync", "mistakes", "runScenario", "runTrial"]);
});

// Spec ticket E4: the deliberate mistakes exist only in a build made to show
// them (`just wasm-mistakes`), never in the normal one tested here.
test("the normal WebAssembly build has no switches, and refuses one", () => {
  expect(JSON.parse(mistakes())).toEqual([]);
  expect(() => runTrial(0n, "hostile", [1])).toThrow("there is no switch 1: this build has no mistakes in it");
  // Asking for none is the trial as it is.
  expect(runTrial(0n, "calm", [])).toBe(runTrial(0n, "calm"));
});

test("the timeline accounts for every movement and closure", () => {
  const scenario = demoScenario(2n, 6, 40, 40);
  const airport = (JSON.parse(scenario) as { airport: AirportConfig }).airport;
  const result = JSON.parse(runScenario(scenario)) as RunResult;
  const timeline = buildTimeline(airport, result);

  expect(timeline.lanes.map((l) => l.name)).toEqual(["09L/27R", "09R/27L", "18/36"]);
  const marks = timeline.lanes.flatMap((l) => l.marks);
  expect(marks.length).toBe(result.end.stats.landed + result.end.stats.departed);
  expect(timeline.diversions.length).toBe(result.end.stats.diverted);

  const [north, south, cross] = timeline.lanes;
  // Maintenance on the southern runway from 20% to 35% of six hours.
  expect(south!.bands.filter((b) => b.kind === "closed")).toEqual([
    { kind: "closed", fromMs: 4_320_000, toMs: 7_560_000, label: "closed: maintenance" },
  ]);
  // Every usable runway is in use: the crossing runway throughout, the
  // parallels all but during the gale, 50% to 66%.
  expect(cross!.bands).toEqual([]);
  for (const lane of [north!, south!]) {
    expect(lane.bands.filter((b) => b.kind === "unused").map((b) => [b.fromMs, b.toMs])).toEqual([
      [10_800_000, 14_256_000],
    ]);
  }
  expect(north!.bands.some((b) => b.kind === "inspection")).toBe(true);
  // No mark falls inside a band on its own runway.
  for (const lane of timeline.lanes) {
    for (const m of lane.marks) {
      expect(lane.bands.some((b) => m.atMs > b.fromMs && m.atMs < b.toMs)).toBe(false);
    }
  }
  // Everyone has stopped waiting by the end.
  expect(timeline.waiting.at(-1)?.waiting).toBe(0);
  expect(timeline.maxWaiting).toBeGreaterThan(5);
});

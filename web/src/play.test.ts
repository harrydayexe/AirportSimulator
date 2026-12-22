import { beforeAll, expect, test } from "bun:test";
import init, {
  Preset,
  RunwayMode,
  Session,
  SessionOptions,
  Speed,
  StopScope,
  SurpriseKind,
} from "./wasm/airport_play_wasm.js";

beforeAll(async () => {
  const bytes = await Bun.file(new URL("./wasm/airport_play_wasm_bg.wasm", import.meta.url)).arrayBuffer();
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

/** What `airport-sim play` prints. */
interface Summary {
  end_ms: number;
  fingerprint: string;
  frames: Frame[];
  matched?: boolean;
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
const PRESETS = [
  ["parallels_and_crossing", Preset.ParallelsAndCrossing],
  ["single_runway", Preset.SingleRunway],
  ["close_parallels", Preset.CloseParallels],
  ["midfield_terminal", Preset.MidfieldTerminal],
] as const;

// Run-it-twice, across the two builds (P8): the same session played in the
// browser's WebAssembly and natively by `airport-sim play` reaches the same
// fingerprint, with the same aircraft in the same places at every frame the
// native summary takes. The last seed is the largest `u64`.
test.each(["0", "1", "2", "7", "18446744073709551615"])(
  "the live session agrees in WebAssembly and natively for seed %s",
  (seed) => {
    const [presetName, preset] = PRESETS[Number(BigInt(seed) % BigInt(PRESETS.length))]!;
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
    session.free();
  },
  300_000,
);

// A record made in the browser, with user commands in it, replays natively
// to the same fingerprint and frames, and replays the same in the browser.
test("a record from the browser replays natively and in the browser", () => {
  const options = new SessionOptions();
  options.seed = 42n;
  const session = new Session(options);
  options.free();
  playTo(session, 1_800, []);
  const first = session.layout().runways[0]!.name;
  for (const result of [
    session.closeRunway(first, 30),
    session.setWind(250, 18, 28),
    session.groundStop(StopScope.Departures),
  ]) {
    expect(result.accepted).toBe(true);
    expect(result.logged).not.toBe("");
  }
  playTo(session, 3_600, []);
  expect(session.liftGroundStop().accepted).toBe(true);
  expect(session.setRunwayMode(first, RunwayMode.Landings).accepted).toBe(true);
  const refused = session.closeRunway("no such runway", 30);
  expect(refused.accepted).toBe(false);
  expect(refused.message).not.toBe("");
  const times = [5_400, 7_200];
  const frames = playTo(session, 7_200, times);
  const record = session.record();
  const fingerprint = session.fingerprint();
  session.free();

  const replayed = JSON.parse(native(["play", "--record", "-"], record)) as Summary;
  expect(replayed.matched).toBe(true);
  expect(replayed.fingerprint).toBe(fingerprint);
  expect(replayed.frames.filter((f) => times.includes(f.at_s))).toEqual(frames);

  const again = Session.fromRecord(record);
  expect(playTo(again, 7_200, times)).toEqual(frames);
  expect(again.fingerprint()).toBe(fingerprint);
  again.free();
  expect(() => Session.fromRecord("not a record")).toThrow();
});

// Disruptions the user triggers after skipping ahead are in the record, and
// replay natively and in the browser.
test("a record with a skip and triggered disruptions replays natively", () => {
  const options = new SessionOptions();
  options.preset = Preset.MidfieldTerminal;
  const session = new Session(options);
  options.free();
  session.skip(75);
  for (const kind of [SurpriseKind.Thunderstorm, SurpriseKind.Fog]) {
    const result = session.trigger(kind);
    expect(result.accepted).toBe(true);
    expect(result.logged).not.toBe("");
  }
  const refused = session.trigger(SurpriseKind.Thunderstorm);
  expect(refused.accepted).toBe(false);
  expect(refused.message).toBe("There is already a thunderstorm");
  expect(refused.logged).toBe("");
  const times = [7_200, 9_000];
  const frames = playTo(session, 9_000, times);
  expect(frames.length).toBe(times.length);
  const record = session.record();
  const fingerprint = session.fingerprint();
  session.free();

  const replayed = JSON.parse(native(["play", "--record", "-"], record)) as Summary;
  expect(replayed.matched).toBe(true);
  expect(replayed.fingerprint).toBe(fingerprint);
  expect(replayed.frames.filter((f) => times.includes(f.at_s))).toEqual(frames);
}, 300_000);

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
  session.skip(75);
  const end = summary.end_ms / 1000;
  const frames = playTo(session, end, [end]);
  expect(frames).toEqual(summary.frames.slice(-1));
  expect(session.fingerprint()).toBe(summary.fingerprint);
  session.free();
}, 300_000);

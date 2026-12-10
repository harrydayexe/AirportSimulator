// Walking a replay only rearranges what the trace recorded, so it is tested
// with small hand-made replays and no WebAssembly. `sim.test.ts` walks real
// ones.
import { expect, test } from "bun:test";
import {
  CUT,
  DIAGRAM,
  DROP_SHOWN_MS,
  START,
  type Playhead,
  type PlayAction,
  type Walk,
  along,
  describe,
  frameAt,
  lane,
  move,
  placeNodes,
  prepare,
  recordsBy,
  shortLabel,
  verdict,
} from "./replay";
import type { DriverView, NodeView, Replay, ReplicaView, TraceRecord, TrialEnd } from "./sim";

const NEW = "d1c39f4a1cb267e7";

function replica(change: Partial<ReplicaView> = {}): ReplicaView {
  return { kind: "replica", role: "follower", term: 0, last_log: 0, commit: 0, applied: 0, fingerprint: NEW, ...change };
}

function driver(change: Partial<DriverView> = {}): DriverView {
  return { kind: "driver", answered: 0, commands: 2, outstanding: null, leader: 1, ...change };
}

const PASSED: TrialEnd = { outcome: "passed", at: 1000, answered: 2, commands: 2, fingerprint: "25d68c8451e8e0e9" };

function replay(trace: TraceRecord[], end: TrialEnd = PASSED, replicas = 3): Replay {
  const start: { node: number; view: NodeView }[] = [{ node: 0, view: driver() }];
  for (let node = 1; node <= replicas; node++) start.push({ node, view: replica() });
  return { seed: "7", level: "hostile", replicas, start, trace, end };
}

const VOTE = "RequestVote term 1, last entry 0 (term 0)";
const YES = "VoteReply term 1, granted";
const REQUEST = 'Request from client 0, Seq(1): RequestLanding { flight: "TAP102", aircraft: "AT76", earliest_ms: 756603 }';

/** An election in term 1 that replica 1 wins while replica 3 is cut off, then crashes, then the driver's request. */
const ELECTION: TraceRecord[] = [
  { at: 0, event: "blocked", from: 1, to: 3 },
  { at: 0, event: "blocked", from: 3, to: 1 },
  { at: 100, event: "woken", node: 1 },
  { at: 100, event: "changed", node: 1, view: replica({ role: "candidate", term: 1 }) },
  { at: 100, event: "sent", from: 1, to: 2, message: VOTE },
  { at: 100, event: "duplicated", from: 1, to: 2, message: VOTE },
  { at: 100, event: "sent", from: 1, to: 3, message: VOTE },
  { at: 140, event: "delivered", from: 1, to: 2, message: VOTE },
  { at: 140, event: "changed", node: 2, view: replica({ term: 1 }) },
  { at: 140, event: "sent", from: 2, to: 1, message: YES },
  { at: 150, event: "dropped", from: 1, to: 3, message: VOTE, why: "blocked" },
  { at: 160, event: "delivered", from: 1, to: 2, message: VOTE },
  { at: 160, event: "sent", from: 2, to: 1, message: YES },
  { at: 160, event: "dropped", from: 2, to: 1, message: YES, why: "lost" },
  { at: 180, event: "delivered", from: 2, to: 1, message: YES },
  { at: 180, event: "changed", node: 1, view: replica({ role: "leader", term: 1 }) },
  { at: 200, event: "crashed", node: 3 },
  { at: 200, event: "unblocked", from: 1, to: 3 },
  { at: 300, event: "requested", from: 0, to: 1, message: REQUEST },
  { at: 300, event: "changed", node: 0, view: driver({ outstanding: 1 }) },
];

test("every copy of a message is paired with the record that closed it", () => {
  const walk = prepare(replay(ELECTION));
  const flights = walk.flights.map((f) => [f.from, f.to, f.sentIndex, f.endIndex, f.fate, f.traffic]);
  expect(flights).toEqual([
    [1, 2, 4, 7, "delivered", "raft"],
    // The duplicate is the second copy on the link, closed second.
    [1, 2, 5, 11, "delivered", "raft"],
    [1, 3, 6, 10, "blocked", "raft"],
    [2, 1, 9, 14, "delivered", "raft"],
    // A copy lost on the way is lost as it is sent, so it is the newest open one.
    [2, 1, 12, 13, "lost", "raft"],
    // Still in the air when the trace ends.
    [0, 1, 18, 20, "open", "client"],
  ]);
  expect(walk.flights.at(-1)!.endAt).toBe(1000);
  expect(walk.endAt).toBe(1000);
});

test("a frame shows each node's latest view, crashes and cut links", () => {
  const walk = prepare(replay(ELECTION));
  const before = frameAt(walk, 0, 0);
  expect(before.nodes.map((n) => n.view)).toEqual(walk.replay.start.map((s) => s.view));
  expect([before.blocked, before.last, before.finished]).toEqual([[], undefined, false]);

  const cut = frameAt(walk, 2, 0);
  expect(cut.blocked).toEqual(["1>3", "3>1"]);

  const won = frameAt(walk, 16, 180);
  expect(won.nodes.map((n) => (n.view.kind === "replica" ? [n.view.role, n.view.term] : "driver"))).toEqual([
    "driver",
    ["leader", 1],
    ["follower", 1],
    ["follower", 0],
  ]);

  const end = frameAt(walk, ELECTION.length, 300);
  expect(end.nodes.find((n) => n.node === 3)?.crashed).toBe(true);
  expect(end.blocked).toEqual(["3>1"]);
  expect(end.finished).toBe(true);
  expect(end.last?.event).toBe("changed");
  expect(end.nodes[0]!.view).toEqual(driver({ outstanding: 1 }));
});

test("a restarted replica is no longer crashed and knows its life", () => {
  const trace: TraceRecord[] = [
    { at: 10, event: "crashed", node: 2 },
    { at: 20, event: "healed" },
    { at: 20, event: "restarted", node: 2, life: 1 },
  ];
  const walk = prepare(replay(trace));
  expect(frameAt(walk, 1, 10).nodes[2]).toMatchObject({ crashed: true, life: 0 });
  expect(frameAt(walk, 3, 20).nodes[2]).toMatchObject({ crashed: false, life: 1 });
});

test("messages move along their link in time, and a drop stays marked a moment", () => {
  const walk = prepare(replay(ELECTION));
  // At 120 ms, after the three votes are sent: halfway from 100 to 140.
  const frame = frameAt(walk, 7, 120);
  expect(frame.inFlight.map((m) => [m.flight.sentIndex, m.progress])).toEqual([
    [4, 0.5],
    [5, 1 / 3],
    [6, 0.4],
  ]);
  // The vote to the cut-off replica dies at the cut.
  const dropped = frameAt(walk, 11, 160);
  expect(dropped.dropped.map((d) => [d.flight.sentIndex, d.progress])).toEqual([[6, CUT[0]]]);
  expect(frameAt(walk, 11, 150 + DROP_SHOWN_MS).dropped).toEqual([]);
  // Sent and closed at the same moment: shown at the start of its link, not past it.
  const lost = frameAt(walk, 13, 160);
  expect(lost.inFlight.find((m) => m.flight.sentIndex === 12)?.progress).toBe(0);
});

test("a frame is the same whether reached from a checkpoint or from the start", () => {
  // Long enough to need several checkpoints: a replica changing term again and again, a link flapping.
  const trace: TraceRecord[] = [];
  for (let i = 0; i < 1500; i++) {
    const at = i * 10;
    if (i % 3 === 0) trace.push({ at, event: "changed", node: 1 + (i % 3), view: replica({ term: i }) });
    else if (i % 3 === 1) trace.push({ at, event: i % 2 ? "blocked" : "unblocked", from: 2, to: 3 });
    else trace.push({ at, event: i % 4 === 2 ? "crashed" : "restarted", node: 2, life: i } as TraceRecord);
  }
  const walk = prepare(replay(trace));
  expect(walk.checkpoints.length).toBe(3);
  const fromStart = (position: number) => frameAt({ ...walk, checkpoints: [walk.checkpoints[0]!] }, position, 0);
  for (const position of [0, 1, 511, 512, 513, 1023, 1024, 1200, 1499, 1500]) {
    const frame = frameAt(walk, position, 0);
    expect([frame.nodes, frame.blocked]).toEqual([fromStart(position).nodes, fromStart(position).blocked]);
  }
});

// The playhead.

function walkOf(trace: TraceRecord[], end: TrialEnd = PASSED): Walk {
  return prepare(replay(trace, end));
}

function run(walk: Walk, actions: PlayAction[], from: Playhead = START): Playhead {
  return actions.reduce((head, action) => move(walk, head, action), from);
}

test("stepping walks one record at a time, even records at the same moment", () => {
  const walk = walkOf(ELECTION);
  const steps = [1, 2, 3, 4, 5].map((n) => run(walk, Array(n).fill({ type: "step", by: 1 })));
  expect(steps.map((h) => [h.position, h.time])).toEqual([
    [1, 0],
    [2, 0],
    [3, 100],
    [4, 100],
    [5, 100],
  ]);
  expect(run(walk, [{ type: "step", by: -1 }], steps[4]!)).toEqual({ position: 4, time: 100, playing: false });
  expect(run(walk, [{ type: "step", by: -1 }])).toEqual(START);
  // Past the last record, a step goes on to the run's end.
  const last = run(walk, [{ type: "seek", position: ELECTION.length }]);
  expect(last).toEqual({ position: ELECTION.length, time: 300, playing: false });
  expect(run(walk, [{ type: "step", by: 1 }], last)).toEqual({ position: ELECTION.length, time: 1000, playing: false });
});

test("playing moves time on and takes in every record due by then", () => {
  const walk = walkOf(ELECTION);
  expect(run(walk, [{ type: "tick", ms: 500 }])).toEqual(START); // paused: nothing moves
  const head = run(walk, [{ type: "play" }, { type: "tick", ms: 120 }]);
  expect(head).toEqual({ position: recordsBy(walk, 120), time: 120, playing: true });
  expect(head.position).toBe(7);
  expect(run(walk, [{ type: "tick", ms: 20 }], head)).toMatchObject({ position: 10, time: 140 });
  expect(run(walk, [{ type: "pause" }], head)).toEqual({ ...head, playing: false });
  // A step while playing pauses.
  expect(run(walk, [{ type: "step", by: 1 }], head).playing).toBe(false);
});

test("playing stops at the end of the run, and playing again starts over", () => {
  const walk = walkOf(ELECTION);
  const end = run(walk, [{ type: "play" }, { type: "tick", ms: 5000 }]);
  expect(end).toEqual({ position: ELECTION.length, time: 1000, playing: false });
  expect(run(walk, [{ type: "play" }], end)).toEqual({ ...START, playing: true });
});

test("seeking lands just after a record, and stays inside the trace", () => {
  const walk = walkOf(ELECTION);
  expect(run(walk, [{ type: "seek", position: 9 }])).toEqual({ position: 9, time: 140, playing: false });
  expect(run(walk, [{ type: "seek", position: -4 }])).toEqual(START);
  expect(run(walk, [{ type: "seek", position: 999 }]).position).toBe(ELECTION.length);
});

// The end of the run. No seed is known to fail with the real code, so a
// failing replay is made by hand here: the page shows it the same way as one
// produced on purpose with a switch of spec ticket E4.

const FAILED: TrialEnd = {
  outcome: "failed",
  at: 300,
  answered: 0,
  commands: 2,
  rule: "one leader per term",
  detail: "replicas 1 and 2 both lead term 1",
  fingerprint: "25d68c8451e8e0e9",
};

test("a failed run is walked to the failure and says which rule broke", () => {
  const trace: TraceRecord[] = [
    ...ELECTION.slice(0, 16),
    { at: 300, event: "changed", node: 2, view: replica({ role: "leader", term: 1 }) },
  ];
  const walk = walkOf(trace, FAILED);
  const end = run(walk, [{ type: "play" }, { type: "tick", ms: 10_000 }]);
  expect(end).toEqual({ position: trace.length, time: 300, playing: false });
  const frame = frameAt(walk, end.position, end.time);
  expect(frame.finished).toBe(true);
  const leaders = frame.nodes.filter((n) => n.view.kind === "replica" && n.view.role === "leader");
  expect(leaders.map((n) => n.node)).toEqual([1, 2]);
  expect(verdict(walk.replay.end)).toEqual({
    outcome: "failed",
    title: "Failed: one leader per term",
    detail: "At 0.300 s, with 0 of 2 commands answered: replicas 1 and 2 both lead term 1",
  });
});

test("every ending is put into words", () => {
  expect(verdict(PASSED)).toEqual({
    outcome: "passed",
    title: "Passed",
    detail: "Every rule held. 2 of 2 commands answered by 1.000 s; every replica's airport ended as one airport alone would, fingerprint 25d68c8451e8e0e9.",
  });
  expect(verdict({ outcome: "stopped", at: 42, message: "N20: commit went backwards" })).toEqual({
    outcome: "stopped",
    title: "Stopped by an assertion",
    detail: "At 0.042 s: N20: commit went backwards",
  });
  // A run stopped by an assertion has no trace past it, and still ends.
  const walk = walkOf(ELECTION.slice(0, 3), { outcome: "stopped", at: 100, message: "x" });
  expect(walk.endAt).toBe(100);
});

test("records are written as the command line writes them", () => {
  const lines = ELECTION.map(describe);
  expect(lines[0]).toBe("link node 1 -> node 3 blocked");
  expect(lines[3]).toBe(
    `node 1 is now candidate in term 1, log 0, commit 0, applied 0 (fingerprint ${NEW})`,
  );
  expect(lines[10]).toBe(`node 1 -> node 3  dropped (link blocked) ${VOTE}`);
  expect(lines[19]).toBe("node 0 is now answered 0 of 2 commands, waiting on Seq(1), believes 1 leads");
  expect(describe({ at: 0, event: "healed" })).toBe("healed: every node up, every link open, network calm");
});

test("messages get a short label on the diagram", () => {
  expect(
    [
      VOTE,
      YES,
      "VoteReply term 3, refused",
      "AppendEntries term 2, 0 entries after 4 (term 2), commit 4",
      "AppendEntries term 2, 3 entries after 4 (term 2), commit 4",
      "AppendReply term 2, matches up to 7",
      "AppendReply term 2, refused",
      REQUEST,
      "Reply done, Seq(12), 3 outputs",
      "Reply not leader, try 3",
    ].map(shortLabel),
  ).toEqual([
    "vote?",
    "vote yes",
    "vote no",
    "heartbeat",
    "append 3",
    "ok 7",
    "append no",
    "request 1",
    "done 12",
    "not leader",
  ]);
});

test("boxes sit inside the diagram, without overlapping, for any number of replicas", () => {
  for (const count of [2, 4, 6]) {
    const places = placeNodes(count);
    // The driver on the left.
    expect(places[0]!.x).toBe(Math.min(...places.map((p) => p.x)));
    for (const [i, p] of places.entries()) {
      expect(p.x - DIAGRAM.boxWidth / 2).toBeGreaterThanOrEqual(0);
      expect(p.x + DIAGRAM.boxWidth / 2).toBeLessThanOrEqual(DIAGRAM.width);
      expect(p.y - DIAGRAM.boxHeight / 2).toBeGreaterThanOrEqual(0);
      expect(p.y + DIAGRAM.boxHeight / 2).toBeLessThanOrEqual(DIAGRAM.height);
      for (const q of places.slice(i + 1)) {
        const apart = Math.abs(p.x - q.x) >= DIAGRAM.boxWidth || Math.abs(p.y - q.y) >= DIAGRAM.boxHeight;
        expect(apart).toBe(true);
      }
    }
  }
});

test("the two directions of a link run side by side, from box edge to box edge", () => {
  const [a, b] = placeNodes(4);
  const there = lane(a!, b!);
  const back = lane(b!, a!);
  // Each lane starts at the edge of the sender's box, not its centre.
  expect(Math.abs(there[0].x - a!.x) > DIAGRAM.boxWidth / 2 || Math.abs(there[0].y - a!.y) > DIAGRAM.boxHeight / 2).toBe(true);
  const mid = along(there, 0.5);
  const midBack = along(back, 0.5);
  expect(Math.round(Math.hypot(mid.x - midBack.x, mid.y - midBack.y))).toBe(7);
  expect(along(there, 0)).toEqual(there[0]);
  expect(along(there, 1)).toEqual(there[1]);
});

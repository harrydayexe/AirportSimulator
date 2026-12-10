// Walking a replicated trial's trace: what every node looks like, which links
// are cut and which messages are in the air at any point of the replay, and
// the playhead that moves through it. Pure, so it is tested without a
// browser; the replica view only draws what this returns.
import type { NodeView, Replay, TraceRecord, TrialEnd } from "./sim";

/** Whether a message belongs to a client's conversation or to Raft's. */
export type Traffic = "client" | "raft";

/** How a copy of a message left the network. `open` if the run ended first. */
export type Fate = "delivered" | "lost" | "blocked" | "crashed" | "open";

/** One copy of a message the network carried, from the record that sent it to the one that closed it. */
export interface Flight {
  from: number;
  to: number;
  message: string;
  traffic: Traffic;
  /** The record that put it on the network (`sent`, `requested` or `duplicated`). */
  sentIndex: number;
  sentAt: number;
  /** The record that closed it, or the trace's length if none did. */
  endIndex: number;
  endAt: number;
  fate: Fate;
}

/** A node as it stands at one point of the replay. */
export interface NodeState {
  node: number;
  view: NodeView;
  crashed: boolean;
  /** 0 until its first restart. */
  life: number;
}

/** What the nodes, and the links between them, look like after some records. */
interface Standing {
  nodes: NodeState[];
  /** Blocked links as `from>to`, sorted. */
  blocked: string[];
}

/** A replay made ready to walk: its messages paired up, and the standing every so often. */
export interface Walk {
  replay: Replay;
  /** The node ids, in order: the driver (0), then the replicas. */
  nodes: number[];
  /** Every copy of every message, in the order they were sent. */
  flights: Flight[];
  /** When the run ended: its last record, or the end it reports if later. */
  endAt: number;
  /** `checkpoints[k]` is the standing after the first `k * CHECKPOINT` records. */
  checkpoints: Standing[];
}

const CHECKPOINT = 512;

/** How long, in simulated ms, a dropped message stays marked where it died. */
export const DROP_SHOWN_MS = 80;

const link = (from: number, to: number) => `${from}>${to}`;

/** The two ends of a link written as `from>to`. */
export function linkEnds(key: string): [number, number] {
  const [from, to] = key.split(">").map(Number);
  return [from ?? 0, to ?? 0];
}

function copyStanding(s: Standing): Standing {
  return { nodes: s.nodes.map((n) => ({ ...n })), blocked: [...s.blocked] };
}

/** Applies one record to a standing, in place. */
function apply(s: Standing, r: TraceRecord): void {
  const node = (id: number) => s.nodes.find((n) => n.node === id);
  switch (r.event) {
    case "changed": {
      const n = node(r.node);
      if (n) n.view = r.view;
      break;
    }
    case "crashed": {
      const n = node(r.node);
      if (n) n.crashed = true;
      break;
    }
    case "restarted": {
      const n = node(r.node);
      if (n) {
        n.crashed = false;
        n.life = r.life;
      }
      break;
    }
    case "blocked": {
      const key = link(r.from, r.to);
      if (!s.blocked.includes(key)) s.blocked = [...s.blocked, key].sort();
      break;
    }
    case "unblocked":
      s.blocked = s.blocked.filter((k) => k !== link(r.from, r.to));
      break;
    default:
      break;
  }
}

/**
 * Pairs every copy of a message sent with the record that closed it. Copies
 * of the same message on the same link are told apart only by order: the
 * oldest is closed first, except that a copy lost on the way is lost as it
 * is sent, so it is the newest.
 */
function pairFlights(trace: TraceRecord[], endAt: number): Flight[] {
  const flights: Flight[] = [];
  const open = new Map<string, number[]>(); // key -> indices into flights, oldest first
  trace.forEach((r, i) => {
    switch (r.event) {
      case "sent":
      case "requested":
      case "duplicated": {
        const key = `${link(r.from, r.to)} ${r.message}`;
        const flight: Flight = {
          from: r.from,
          to: r.to,
          message: r.message,
          traffic: r.event === "requested" || isClientMessage(r.message) ? "client" : "raft",
          sentIndex: i,
          sentAt: r.at,
          endIndex: trace.length,
          endAt,
          fate: "open",
        };
        flights.push(flight);
        open.set(key, [...(open.get(key) ?? []), flights.length - 1]);
        break;
      }
      case "delivered":
      case "received":
      case "dropped": {
        const key = `${link(r.from, r.to)} ${r.message}`;
        const waiting = open.get(key);
        if (!waiting?.length) break;
        const lost = r.event === "dropped" && r.why === "lost";
        const at = lost ? waiting.pop() : waiting.shift();
        const flight = at === undefined ? undefined : flights[at];
        if (!flight) break;
        flight.endIndex = i;
        flight.endAt = r.at;
        flight.fate = r.event === "dropped" ? r.why : "delivered";
        break;
      }
      default:
        break;
    }
  });
  return flights;
}

/** Whether a message is a client's request or a reply to one, rather than Raft's. */
function isClientMessage(message: string): boolean {
  return message.startsWith("Request from") || message.startsWith("Reply ");
}

/** Gets a replay ready to walk. */
export function prepare(replay: Replay): Walk {
  const { trace } = replay;
  const last = trace.at(-1)?.at ?? 0;
  const endAt = Math.max(last, replay.end.at);
  const standing: Standing = {
    nodes: replay.start.map(({ node, view }) => ({ node, view, crashed: false, life: 0 })),
    blocked: [],
  };
  const checkpoints = [copyStanding(standing)];
  trace.forEach((r, i) => {
    apply(standing, r);
    if ((i + 1) % CHECKPOINT === 0) checkpoints.push(copyStanding(standing));
  });
  return {
    replay,
    nodes: replay.start.map((s) => s.node),
    flights: pairFlights(trace, endAt),
    endAt,
    checkpoints,
  };
}

/** A message in the air: how far along its link it is, from 0 to 1. */
export interface InFlight {
  flight: Flight;
  progress: number;
}

/** A message dropped a moment ago, and how far along its link it died. */
export interface Dropped {
  flight: Flight;
  progress: number;
}

/** Everything the replica view draws at one point of the replay. */
export interface Frame {
  /** How many records have happened. */
  position: number;
  /** The simulated time, in ms. */
  time: number;
  nodes: NodeState[];
  /** Blocked links as `from>to`. */
  blocked: string[];
  inFlight: InFlight[];
  dropped: Dropped[];
  /** The last record that happened, if any. */
  last: TraceRecord | undefined;
  /** Whether every record has happened, so the run's end has been reached. */
  finished: boolean;
}

const clamp01 = (x: number) => Math.min(1, Math.max(0, x));

/**
 * Where a blocked link is drawn cut, as fractions of the way along it: near
 * the receiving end, since that is where its messages are dropped, so that
 * the two directions of a link are cut in different places.
 */
export const CUT: [number, number] = [0.68, 0.8];

/** Where along its link a dropped message is marked: lost on the way, at the cut, or at the crashed receiver. */
const DIED_AT: Record<Exclude<Fate, "delivered" | "open">, number> = { lost: 0.3, blocked: CUT[0], crashed: 0.9 };

/** The replay after its first `position` records, at simulated `time`. */
export function frameAt(walk: Walk, position: number, time: number): Frame {
  const { trace } = walk.replay;
  const p = Math.min(trace.length, Math.max(0, Math.trunc(position)));
  const k = Math.min(Math.floor(p / CHECKPOINT), walk.checkpoints.length - 1);
  const standing = copyStanding(walk.checkpoints[k]!);
  for (let i = k * CHECKPOINT; i < p; i++) apply(standing, trace[i]!);

  const inFlight: InFlight[] = [];
  const dropped: Dropped[] = [];
  for (const flight of walk.flights) {
    if (flight.sentIndex >= p) break; // in the order they were sent
    if (flight.endIndex >= p) {
      const span = flight.endAt - flight.sentAt;
      inFlight.push({ flight, progress: span > 0 ? clamp01((time - flight.sentAt) / span) : 0 });
    } else if (flight.fate !== "delivered" && flight.fate !== "open" && time - flight.endAt < DROP_SHOWN_MS) {
      dropped.push({ flight, progress: DIED_AT[flight.fate] });
    }
  }
  return {
    position: p,
    time,
    nodes: standing.nodes,
    blocked: standing.blocked,
    inFlight,
    dropped,
    last: p > 0 ? trace[p - 1] : undefined,
    finished: p === trace.length,
  };
}

// The playhead.

/** Where the replay is, and whether it is playing. */
export interface Playhead {
  position: number;
  time: number;
  playing: boolean;
}

export type PlayAction =
  | { type: "play" }
  | { type: "pause" }
  /** One record forward, or back. */
  | { type: "step"; by: 1 | -1 }
  /** Simulated time passing while playing. */
  | { type: "tick"; ms: number }
  /** Straight to just after the first `position` records. */
  | { type: "seek"; position: number };

export const START: Playhead = { position: 0, time: 0, playing: false };

/** How many records happen at or before `time`. */
export function recordsBy(walk: Walk, time: number): number {
  const { trace } = walk.replay;
  let lo = 0;
  let hi = trace.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (trace[mid]!.at <= time) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The time just after the first `position` records. */
function timeAfter(walk: Walk, position: number): number {
  return position > 0 ? (walk.replay.trace[position - 1]?.at ?? 0) : 0;
}

/** Moves the playhead. Playing stops at the end of the run, and stepping or seeking pauses it. */
export function move(walk: Walk, head: Playhead, action: PlayAction): Playhead {
  const length = walk.replay.trace.length;
  const atEnd = (h: Playhead) => h.position >= length && h.time >= walk.endAt;
  switch (action.type) {
    case "play":
      // Playing from the end starts again.
      return atEnd(head) ? { ...START, playing: true } : { ...head, playing: true };
    case "pause":
      return { ...head, playing: false };
    case "step": {
      const position = Math.min(length, Math.max(0, head.position + action.by));
      const time = position === length && action.by > 0 && head.position === length ? walk.endAt : timeAfter(walk, position);
      return { position, time, playing: false };
    }
    case "seek": {
      const position = Math.min(length, Math.max(0, Math.trunc(action.position)));
      return { position, time: timeAfter(walk, position), playing: false };
    }
    case "tick": {
      if (!head.playing) return head;
      const time = Math.min(walk.endAt, head.time + Math.max(0, action.ms));
      const next = { position: Math.max(head.position, recordsBy(walk, time)), time, playing: true };
      return atEnd(next) ? { ...next, playing: false } : next;
    }
  }
}

// Words.

/** Simulated time as seconds with milliseconds, e.g. `12.345 s`. */
export function seconds(ms: number): string {
  return `${(ms / 1000).toFixed(3)} s`;
}

/** A node's name: the driver is node 0, the replicas 1 and up. */
export function nodeName(node: number): string {
  return node === 0 ? "driver" : `replica ${node}`;
}

/** A record in one line, as the command line's trace writes it. */
export function describe(r: TraceRecord): string {
  const arrow = (from: number, to: number) => `node ${from} -> node ${to}`;
  switch (r.event) {
    case "sent":
    case "delivered":
    case "requested":
    case "received":
    case "duplicated":
      return `${arrow(r.from, r.to)}  ${r.event} ${r.message}`;
    case "dropped": {
      const why = { lost: "lost", blocked: "link blocked", crashed: "receiver crashed" }[r.why];
      return `${arrow(r.from, r.to)}  dropped (${why}) ${r.message}`;
    }
    case "woken":
      return `node ${r.node} woken`;
    case "applied":
      return `node ${r.node} applied entry ${r.index}, fingerprint ${r.fingerprint}`;
    case "crashed":
      return `node ${r.node} crashed`;
    case "restarted":
      return `node ${r.node} restarted, life ${r.life}`;
    case "blocked":
    case "unblocked":
      return `link node ${r.from} -> node ${r.to} ${r.event}`;
    case "healed":
      return "healed: every node up, every link open, network calm";
    case "changed": {
      const v = r.view;
      return v.kind === "replica"
        ? `node ${r.node} is now ${v.role} in term ${v.term}, log ${v.last_log}, commit ${v.commit}, applied ${v.applied} (fingerprint ${v.fingerprint})`
        : `node ${r.node} is now answered ${v.answered} of ${v.commands} commands, waiting on ${v.outstanding === null ? "nothing" : `Seq(${v.outstanding})`}, believes ${v.leader} leads`;
    }
  }
}

/** A message's label on the diagram: a word or two. */
export function shortLabel(message: string): string {
  const match = (re: RegExp) => message.match(re);
  let m: RegExpMatchArray | null;
  if (message.startsWith("RequestVote")) return "vote?";
  if ((m = match(/^VoteReply term \d+, (granted|refused)/))) return m[1] === "granted" ? "vote yes" : "vote no";
  if ((m = match(/^AppendEntries term \d+, (\d+) entries/))) return m[1] === "0" ? "heartbeat" : `append ${m[1]}`;
  if ((m = match(/^AppendReply term \d+, matches up to (\d+)/))) return `ok ${m[1]}`;
  if (message.startsWith("AppendReply")) return "append no";
  if ((m = match(/^Request from client \d+, Seq\((\d+)\)/))) return `request ${m[1]}`;
  if ((m = match(/^Reply done, Seq\((\d+)\)/))) return `done ${m[1]}`;
  if (message.startsWith("Reply not leader")) return "not leader";
  return message.split(" ")[0] ?? message;
}

/** How a run ended, in words. */
export interface Verdict {
  outcome: TrialEnd["outcome"];
  title: string;
  detail: string;
}

/** The end of a run in words. */
export function verdict(end: TrialEnd): Verdict {
  switch (end.outcome) {
    case "passed":
      return {
        outcome: "passed",
        title: "Passed",
        detail: `Every rule held. ${end.answered} of ${end.commands} commands answered by ${seconds(end.at)}; every replica's airport ended as one airport alone would, fingerprint ${end.fingerprint}.`,
      };
    case "failed":
      return {
        outcome: "failed",
        title: `Failed: ${end.rule}`,
        detail: `At ${seconds(end.at)}, with ${end.answered} of ${end.commands} commands answered: ${end.detail}`,
      };
    case "stopped":
      return {
        outcome: "stopped",
        title: "Stopped by an assertion",
        detail: `At ${seconds(end.at)}: ${end.message}`,
      };
  }
}

// Where things go on the diagram.

export interface Point {
  x: number;
  y: number;
}

/** The diagram's size, in SVG units. */
export const DIAGRAM = { width: 960, height: 540, boxWidth: 248, boxHeight: 104 };

/** The centre of each node's box: round an ellipse, the driver on the left, the replicas clockwise from there. */
export function placeNodes(count: number): Point[] {
  const { width, height, boxWidth, boxHeight } = DIAGRAM;
  const rx = (width - boxWidth) / 2 - 8;
  const ry = (height - boxHeight) / 2 - 8;
  return Array.from({ length: count }, (_, i) => {
    const angle = Math.PI + (2 * Math.PI * i) / Math.max(1, count);
    return {
      x: Math.round(width / 2 + rx * Math.cos(angle)),
      y: Math.round(height / 2 + ry * Math.sin(angle)),
    };
  });
}

/** Where the line from the centre of a box toward `toward` leaves the box. */
function leaveBox(center: Point, toward: Point): Point {
  const dx = toward.x - center.x;
  const dy = toward.y - center.y;
  const halfW = DIAGRAM.boxWidth / 2 + 4;
  const halfH = DIAGRAM.boxHeight / 2 + 4;
  const scale = Math.min(dx === 0 ? Infinity : halfW / Math.abs(dx), dy === 0 ? Infinity : halfH / Math.abs(dy));
  return scale >= 1 ? center : { x: center.x + dx * scale, y: center.y + dy * scale };
}

/** How far apart the two directions of a link are drawn. */
const LANE_GAP = 7;

/**
 * The lane a link's messages travel along, from the edge of one box to the
 * edge of the other. The two directions of a link run side by side.
 */
export function lane(from: Point, to: Point): [Point, Point] {
  const a = leaveBox(from, to);
  const b = leaveBox(to, from);
  const length = Math.hypot(b.x - a.x, b.y - a.y) || 1;
  // To the right of the direction of travel.
  const ox = (-(b.y - a.y) / length) * (LANE_GAP / 2);
  const oy = ((b.x - a.x) / length) * (LANE_GAP / 2);
  return [
    { x: a.x + ox, y: a.y + oy },
    { x: b.x + ox, y: b.y + oy },
  ];
}

/** The point a fraction `t` of the way along a lane. */
export function along([a, b]: [Point, Point], t: number): Point {
  return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
}

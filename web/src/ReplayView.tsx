// The replica view: a replicated trial played back record by record. The
// driver and each replica in a box, the messages between them moving along
// their links, crashed replicas greyed out and blocked links cut. Everything
// it shows comes from `replay.ts`; this file only draws it and keeps time.
import { useEffect, useMemo, useState } from "react";
import {
  CUT,
  DIAGRAM,
  type Frame,
  type NodeState,
  type PlayAction,
  type Playhead,
  START,
  type Walk,
  along,
  describe,
  frameAt,
  lane,
  linkEnds,
  move,
  nodeName,
  placeNodes,
  prepare,
  seconds,
  shortLabel,
  verdict,
} from "./replay";
import { type Level, availableSwitches, replayTrial } from "./sim";
import { parseSeed } from "./seed";

const LEVELS: { level: Level; label: string }[] = [
  { level: "calm", label: "Calm" },
  { level: "rough", label: "Rough" },
  { level: "hostile", label: "Hostile" },
];

/** Simulated ms per real second. A message takes tens of simulated ms to cross. */
const SPEEDS: { ms: number; label: string }[] = [
  { ms: 20, label: "0.02×" },
  { ms: 50, label: "0.05×" },
  { ms: 100, label: "0.1×" },
  { ms: 250, label: "0.25×" },
  { ms: 1000, label: "1×" },
  { ms: 5000, label: "5×" },
];

/** What the switch selector shows for no switch: the code as it is. */
const NO_SWITCH = 0;

/** The switches a replay was played with, in words: "" for none, else ", switch 2" or ", switches 2, 9". */
function withSwitches(mistakes: number[] | undefined): string {
  if (!mistakes?.length) return "";
  return `, switch${mistakes.length === 1 ? "" : "es"} ${mistakes.join(", ")}`;
}

const DEFAULT_SEED = 1n;
const DEFAULT_LEVEL: Level = "hostile";
const LOG_LINES = 10;
/** A message is labelled only this far along its link, so labels do not cover the boxes. */
const LABELLED = [0.12, 0.88] as const;

function ReplicaBox({ state, at }: { state: NodeState; at: { x: number; y: number } }) {
  const { boxWidth: w, boxHeight: h } = DIAGRAM;
  const v = state.view;
  const x = at.x - w / 2;
  const y = at.y - h / 2;
  const line = (i: number) => y + 46 + i * 19;
  if (v.kind === "driver") {
    return (
      <g className="node driver" data-testid={`node-${state.node}`}>
        <rect x={x} y={y} width={w} height={h} rx={8} />
        <text x={x + 12} y={y + 22} className="node-title">
          Driver
        </text>
        <text x={x + w - 12} y={y + 22} className="node-role" textAnchor="end">
          client
        </text>
        <text x={x + 12} y={line(0)}>
          answered {v.answered} of {v.commands}
        </text>
        <text x={x + 12} y={line(1)}>
          {v.outstanding === null ? "nothing outstanding" : `waiting on request ${v.outstanding}`}
        </text>
        <text x={x + 12} y={line(2)}>
          believes leader: replica {v.leader}
        </text>
      </g>
    );
  }
  const role = state.crashed ? "crashed" : v.role;
  return (
    <g className={`node replica ${role}`} data-testid={`node-${state.node}`}>
      <title>
        {`${nodeName(state.node)}${state.crashed ? " (crashed: last view before the crash)" : ""}${state.life ? `, life ${state.life}` : ""}`}
      </title>
      <rect x={x} y={y} width={w} height={h} rx={8} />
      <text x={x + 12} y={y + 22} className="node-title">
        Replica {state.node}
      </text>
      <text x={x + w - 12} y={y + 22} className="node-role" textAnchor="end">
        {role}
      </text>
      <text x={x + 12} y={line(0)}>
        term {v.term}
      </text>
      <text x={x + 12} y={line(1)}>
        log {v.last_log} · commit {v.commit} · applied {v.applied}
      </text>
      <text x={x + 12} y={line(2)} className="mono">
        <title>Fingerprint of its airport and table of clients, straight after applying entry {v.applied}</title>
        {v.fingerprint}
      </text>
    </g>
  );
}

function Diagram({ walk, frame }: { walk: Walk; frame: Frame }) {
  const places = useMemo(() => placeNodes(walk.nodes.length), [walk]);
  const where = (node: number) => places[walk.nodes.indexOf(node)] ?? places[0]!;
  const laneOf = (from: number, to: number) => lane(where(from), where(to));
  const pairs = walk.nodes.flatMap((a) => walk.nodes.filter((b) => b !== a).map((b) => [a, b] as const));

  return (
    <svg
      className="replay-diagram"
      viewBox={`0 0 ${DIAGRAM.width} ${DIAGRAM.height}`}
      role="img"
      aria-label="The driver and the replicas, with the messages between them. The record log below lists the same events."
    >
      {pairs.map(([from, to]) => {
        const l = laneOf(from, to);
        if (!frame.blocked.includes(`${from}>${to}`)) {
          return <line key={`${from}>${to}`} className="link" x1={l[0].x} y1={l[0].y} x2={l[1].x} y2={l[1].y} />;
        }
        // Cut near the receiving end, with a tick across each cut end.
        const a = along(l, CUT[0]);
        const b = along(l, CUT[1]);
        const dx = l[1].x - l[0].x;
        const dy = l[1].y - l[0].y;
        const len = Math.hypot(dx, dy) || 1;
        const [nx, ny] = [(-dy / len) * 7, (dx / len) * 7];
        return (
          <g key={`${from}>${to}`} className="link cut" data-testid={`cut-${from}-${to}`}>
            <title>{`link ${nodeName(from)} → ${nodeName(to)} blocked`}</title>
            <line x1={l[0].x} y1={l[0].y} x2={a.x} y2={a.y} />
            <line x1={b.x} y1={b.y} x2={l[1].x} y2={l[1].y} />
            <line x1={a.x - nx} y1={a.y - ny} x2={a.x + nx} y2={a.y + ny} />
            <line x1={b.x - nx} y1={b.y - ny} x2={b.x + nx} y2={b.y + ny} />
          </g>
        );
      })}
      {frame.dropped.map(({ flight, progress }) => {
        const p = along(laneOf(flight.from, flight.to), progress);
        return (
          <g key={`drop-${flight.sentIndex}`} className="drop">
            <title>{`dropped (${flight.fate}): ${flight.message}`}</title>
            <path d={`M${p.x - 5} ${p.y - 5}L${p.x + 5} ${p.y + 5}M${p.x + 5} ${p.y - 5}L${p.x - 5} ${p.y + 5}`} />
          </g>
        );
      })}
      {frame.nodes.map((state) => (
        <ReplicaBox key={state.node} state={state} at={where(state.node)} />
      ))}
      {frame.inFlight.map(({ flight, progress }) => {
        const p = along(laneOf(flight.from, flight.to), progress);
        return (
          <g key={flight.sentIndex} className={`message ${flight.traffic}`}>
            <title>{`${nodeName(flight.from)} → ${nodeName(flight.to)}: ${flight.message}`}</title>
            <circle cx={p.x} cy={p.y} r={5} />
            {progress >= LABELLED[0] && progress <= LABELLED[1] && (
              <text x={p.x + 8} y={p.y + 4}>
                {shortLabel(flight.message)}
              </text>
            )}
          </g>
        );
      })}
    </svg>
  );
}

export function ReplayPage({ ready, active }: { ready: boolean; active: boolean }) {
  const [seedText, setSeedText] = useState(String(DEFAULT_SEED));
  const seed = parseSeed(seedText);
  const [level, setLevel] = useState<Level>(DEFAULT_LEVEL);
  // The switches of spec ticket E4 in the loaded build: none unless built with `just dev-mistakes`.
  const switches = useMemo(() => (ready ? availableSwitches() : []), [ready]);
  const [switchNo, setSwitchNo] = useState(NO_SWITCH);
  const [walk, setWalk] = useState<Walk | undefined>();
  const [head, setHead] = useState<Playhead>(START);
  const [speed, setSpeed] = useState(50);
  const [error, setError] = useState<string | undefined>();

  const start = (s: bigint, l: Level, sw: number) => {
    try {
      setWalk(prepare(replayTrial(s, l, sw === NO_SWITCH ? [] : [sw])));
      setHead(START);
      setError(undefined);
    } catch (e: unknown) {
      // Clear the previous run, so that it is not taken for this one's.
      setWalk(undefined);
      setHead(START);
      setError(String(e));
    }
  };
  const act = (action: PlayAction) => walk && setHead((h) => move(walk, h, action));

  useEffect(() => {
    if (ready && active && !walk && !error) start(DEFAULT_SEED, DEFAULT_LEVEL, NO_SWITCH);
  }, [ready, active]);

  // Play: move simulated time on every animation frame. Pause when hidden.
  useEffect(() => {
    if (!walk || !head.playing) return;
    if (!active) {
      setHead((h) => move(walk, h, { type: "pause" }));
      return;
    }
    let last: number | undefined;
    let id = requestAnimationFrame(function tick(now) {
      const dt = last === undefined ? 0 : Math.min(100, now - last);
      last = now;
      setHead((h) => move(walk, h, { type: "tick", ms: (dt * speed) / 1000 }));
      id = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(id);
  }, [walk, head.playing, speed, active]);

  const frame = useMemo(() => walk && frameAt(walk, head.position, head.time), [walk, head]);
  const total = walk?.replay.trace.length ?? 0;
  const ending = walk && verdict(walk.replay.end);
  const log = walk ? walk.replay.trace.slice(Math.max(0, head.position - LOG_LINES), head.position) : [];
  const switched = withSwitches(walk?.replay.mistakes);

  return (
    <>
      <p className="lede">
        The same airport held by three replicas that agree through Raft, while seeded faults lose, delay and duplicate
        messages, cut links and crash replicas. The driver sends the scenario's commands and waits for each answer. Type
        a seed printed by a failing run of <code>airport-sim seeds</code> to watch that failure happen.
      </p>

      {switches.length > 0 && (
        <p className="mistakes-note" data-testid="mistakes-note">
          This build has the deliberate mistakes of spec ticket E4 compiled in (<code>just dev-mistakes</code>); a
          normal build has none. Pick a switch to break the code on purpose, then type a seed printed by{" "}
          <code>just seeds-mistake N</code> with the same switch and fault level to watch a checker catch it. With three
          replicas, as here, the first few seeds catch switches 1, 2, 3, 5 and 9. Switch 10 is stopped by an assertion
          in the code instead, which cannot be shown here; switch 7 needs five replicas; and random faults catch 4, 6
          and 8 rarely or never: <code>cargo test -p host --test mistakes switch_N -- --ignored</code> catches them in steered runs.
        </p>
      )}

      <form
        className="controls"
        onSubmit={(e) => {
          e.preventDefault();
          if (seed !== undefined) start(seed, level, switchNo);
        }}
      >
        <label>
          Seed
          <input
            type="text"
            inputMode="numeric"
            pattern="\d{1,20}"
            required
            aria-invalid={seed === undefined}
            title="A whole number from 0 to 18446744073709551615"
            value={seedText}
            onChange={(e) => setSeedText(e.target.value.trim())}
          />
        </label>
        <label>
          Faults
          <select value={level} onChange={(e) => setLevel(e.target.value as Level)}>
            {LEVELS.map(({ level: l, label }) => (
              <option key={l} value={l}>
                {label}
              </option>
            ))}
          </select>
        </label>
        {switches.length > 0 && (
          <label>
            Mistake
            <select value={switchNo} onChange={(e) => setSwitchNo(Number(e.target.value))}>
              <option value={NO_SWITCH}>None: the code as it is</option>
              {switches.map(({ number, mistake }) => (
                <option key={number} value={number}>
                  {`Switch ${number}: ${mistake}`}
                </option>
              ))}
            </select>
          </label>
        )}
        <button type="submit" disabled={!ready || seed === undefined}>
          Replay
        </button>
      </form>

      {error && <p role="alert">{error}</p>}

      {walk && frame && ending && (
        <>
          <dl className="stats">
            <div>
              <dt>Simulated time</dt>
              <dd data-testid="time">{seconds(frame.time)}</dd>
              <dd className="sub">run ends at {seconds(walk.endAt)}</dd>
            </div>
            <div>
              <dt>Record</dt>
              <dd>{frame.position.toLocaleString("en")}</dd>
              <dd className="sub">of {total.toLocaleString("en")} in the trace</dd>
            </div>
            <div>
              <dt>Messages in the air</dt>
              <dd>{frame.inFlight.length}</dd>
              <dd className="sub">
                {frame.blocked.length
                  ? `${frame.blocked.length} link${frame.blocked.length === 1 ? "" : "s"} cut`
                  : "no link cut"}
              </dd>
            </div>
            <div className={`verdict ${ending.outcome}`} data-testid="verdict">
              <dt>{frame.finished ? "The run ended" : "The run will end"}</dt>
              <dd>{ending.title}</dd>
              <dd className="sub">
                seed {walk.replay.seed}, {walk.replay.level}
                {switched}
              </dd>
            </div>
          </dl>

          <h2>
            Seed {walk.replay.seed} at the {walk.replay.level} level
            {switched && `, with ${switched.slice(2)} on`}: {walk.replay.replicas} replicas and the driver
          </h2>
          <section className="timeline replay" aria-label="Replica view">
            <div className="timeline-bar">
              <div className="player">
                <button type="button" onClick={() => act({ type: "step", by: -1 })} disabled={head.position === 0}>
                  ◀ Back
                </button>
                {head.playing ? (
                  <button type="button" onClick={() => act({ type: "pause" })}>
                    Pause
                  </button>
                ) : (
                  <button type="button" onClick={() => act({ type: "play" })}>
                    Play
                  </button>
                )}
                <button type="button" onClick={() => act({ type: "step", by: 1 })} disabled={frame.finished && head.time >= walk.endAt}>
                  Step ▶
                </button>
                <label>
                  Speed{" "}
                  <select value={speed} onChange={(e) => setSpeed(Number(e.target.value))}>
                    {SPEEDS.map(({ ms, label }) => (
                      <option key={ms} value={ms}>
                        {label}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
              <ul className="legend">
                <li>
                  <i className="dot client" /> Request or reply
                </li>
                <li>
                  <i className="dot raft" /> Raft message
                </li>
                <li>
                  <i className="cross" /> Dropped
                </li>
                <li>
                  <i className="swatch cut" /> Link cut
                </li>
                <li>
                  <i className="swatch crashed" /> Crashed
                </li>
              </ul>
            </div>
            <input
              className="scrubber"
              type="range"
              min={0}
              max={total}
              value={frame.position}
              aria-label="Position in the trace"
              onChange={(e) => act({ type: "seek", position: Number(e.target.value) })}
            />
            <Diagram walk={walk} frame={frame} />
            <p className="cut-links">
              {frame.blocked.length
                ? `Blocked: ${frame.blocked
                    .map((k) => linkEnds(k))
                    .map(([from, to]) => `${nodeName(from)} → ${nodeName(to)}`)
                    .join(", ")}`
                : "Every link open."}
            </p>
          </section>

          {frame.finished && (
            <p className={`verdict-banner ${ending.outcome}`} role="status">
              <strong>{ending.title}.</strong> {ending.detail}
            </p>
          )}

          <h2>The last {LOG_LINES} records</h2>
          <ol className="trace-log" start={Math.max(1, head.position - LOG_LINES + 1)}>
            {log.map((r, i) => (
              <li key={head.position - log.length + i} aria-current={i === log.length - 1 ? "step" : undefined}>
                <span className="at">{seconds(r.at)}</span> {describe(r)}
              </li>
            ))}
            {log.length === 0 && <li className="empty">Nothing has happened yet. Press Play or Step.</li>}
          </ol>
        </>
      )}
    </>
  );
}

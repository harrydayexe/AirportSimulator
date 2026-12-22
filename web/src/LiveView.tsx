// "Live (debug)": a top-down canvas of the live session (P9), with every
// command, the event log, the stats and the recovery chart. It only draws:
// the session in Rust works out every position, time and rule, and this page
// calls its methods and stores what they return. Turning decimetres and
// tenths of a degree into pixels and radians is drawing.
import { useEffect, useRef, useState } from "react";
import {
  Emergency,
  Phase,
  Preset,
  Reason,
  RunwayMode,
  Session,
  SessionOptions,
  Severity,
  Speed,
  StopScope,
  Surface,
  SurpriseLevel,
  TrafficLevel,
  Visibility,
  clockAt,
} from "./wasm/airport_play_wasm.js";
import {
  type Aircraft,
  type Event,
  type PlainAirfield,
  type PlainHistory,
  type PlainLayout,
  type PlainStats,
  applyRoster,
  copyAirfield,
  copyHistory,
  copyLayout,
  copyStats,
  takeEvents,
} from "./live";
import { parseSeed } from "./sim";

/** A colour for each phase, by number. */
const PHASE_COLOURS = [
  "#7a8ce0", // Inbound
  "#a970d6", // Holding
  "#2a78d6", // Approach
  "#d03b3b", // GoAround
  "#1f9bb5", // Rollout
  "#2f8a4c", // TaxiIn
  "#c9a227", // WaitingForGate
  "#898781", // AtGate
  "#6c6b66", // AtStand
  "#b8741a", // Pushback
  "#eb6834", // TaxiOut
  "#e0a030", // HoldingShort
  "#c4448f", // TakeOffRoll
  "#8f4fc4", // Climb
  "#5a5a5a", // Diverting
];

const SPEEDS: [Speed, string][] = [
  [Speed.Paused, "Pause"],
  [Speed.X1, "1×"],
  [Speed.X5, "5×"],
  [Speed.X20, "20×"],
  [Speed.X60, "60×"],
  [Speed.X120, "120×"],
];

const EVENTS_SHOWN = 200;
const FLAG_PAN_PAN = 1;
const FLAG_MAYDAY = 2;
const FLAG_DELAYED = 4;

/** Options of an enum's names, for a `<select>`. */
function names(e: object): [number, string][] {
  return Object.entries(e)
    .filter(([, v]) => typeof v === "number")
    .map(([k, v]) => [v as number, k]);
}

function EnumSelect({
  label,
  e,
  value,
  onChange,
}: {
  label: string;
  e: object;
  value: number;
  onChange: (v: number) => void;
}) {
  return (
    <label>
      {label}
      <select value={value} onChange={(ev) => onChange(Number(ev.target.value))}>
        {names(e).map(([v, k]) => (
          <option key={v} value={v}>
            {k}
          </option>
        ))}
      </select>
    </label>
  );
}

/** What the canvas draws from, kept outside React so a frame re-renders nothing. */
interface Live {
  session: Session;
  seed: string;
  layout: PlainLayout;
  roster: Map<number, Aircraft>;
  airfieldVersion: number;
  logged: string[];
}

/** Draws the layout and the aircraft of the frame now. */
function draw(canvas: HTMLCanvasElement, live: Live, airfield: PlainAirfield | undefined, ground: boolean) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const style = getComputedStyle(canvas);
  const paper = style.getPropertyValue("--surface-1") || "#fff";
  const ink = style.getPropertyValue("--text-primary") || "#000";
  const muted = style.getPropertyValue("--text-muted") || "#888";
  ctx.fillStyle = paper;
  ctx.fillRect(0, 0, w, h);

  const l = live.layout;
  // The box to fit: the whole scene, or the ground alone.
  const [minX, minY, maxX, maxY] = ground
    ? [l.groundMinX, l.groundMinY, l.groundMaxX, l.groundMaxY]
    : [l.minX, l.minY, l.maxX, l.maxY];
  const scale = Math.min(w / (maxX - minX), h / (maxY - minY));
  const offX = (w - (maxX - minX) * scale) / 2;
  const offY = (h - (maxY - minY) * scale) / 2;
  const px = (x: number) => offX + (x - minX) * scale;
  const py = (y: number) => offY + (maxY - y) * scale;

  // Taxi lines.
  ctx.strokeStyle = muted;
  ctx.lineWidth = 1;
  for (let line = 0; line + 1 < l.taxiOffsets.length; line++) {
    ctx.beginPath();
    for (let p = l.taxiOffsets[line]!; p < l.taxiOffsets[line + 1]!; p++) {
      const x = px(l.taxiPoints[2 * p]!);
      const y = py(l.taxiPoints[2 * p + 1]!);
      if (p === l.taxiOffsets[line]) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();
  }

  // Runways: grey when open, red when closed, with the active end marked.
  l.runways.forEach((r, i) => {
    const state = airfield?.runways[i];
    const closed = state?.closedUntilS !== undefined || state?.inspectionUntilS !== undefined;
    ctx.strokeStyle = closed ? "#d03b3b" : "#55544f";
    ctx.lineWidth = Math.max(3, r.widthDm * scale);
    ctx.beginPath();
    ctx.moveTo(px(r.lowX), py(r.lowY));
    ctx.lineTo(px(r.highX), py(r.highY));
    ctx.stroke();
    ctx.fillStyle = ink;
    ctx.font = "11px system-ui, sans-serif";
    ctx.fillText(r.low, px(r.lowX) + 4, py(r.lowY) - 4);
    ctx.fillText(r.high, px(r.highX) + 4, py(r.highY) - 4);
    if (state?.activeEnd) {
      const [x, y] = state.activeEnd === r.low ? [r.lowX, r.lowY] : [r.highX, r.highY];
      ctx.fillStyle = "#2f8a4c";
      ctx.beginPath();
      ctx.arc(px(x), py(y), 4, 0, 2 * Math.PI);
      ctx.fill();
    }
  });

  // Buildings.
  ctx.strokeStyle = muted;
  for (const { footprint: b } of l.buildings) {
    ctx.strokeRect(px(b.minX), py(b.maxY), px(b.maxX) - px(b.minX), py(b.minY) - py(b.maxY));
  }

  // Stands and terminals.
  ctx.fillStyle = muted;
  for (const t of l.terminals) {
    for (const s of t.stands) ctx.fillRect(px(s.x) - 2, py(s.y) - 2, 4, 4);
    ctx.fillStyle = ink;
    ctx.fillText(t.name, px(t.x) + 6, py(t.y) + 4);
    ctx.fillStyle = muted;
  }
  for (const s of l.remoteStands) ctx.strokeRect(px(s.x) - 2, py(s.y) - 2, 4, 4);

  // Holding fixes.
  ctx.strokeStyle = muted;
  for (const f of l.fixes) {
    ctx.beginPath();
    ctx.arc(px(f.x), py(f.y), 3, 0, 2 * Math.PI);
    ctx.stroke();
  }

  // Aircraft: a dot coloured by phase, a tick along the heading, the flight.
  const s = live.session;
  const ids = s.aircraftIds();
  const xs = s.aircraftX();
  const ys = s.aircraftY();
  const headings = s.aircraftHeading();
  const phases = s.aircraftPhase();
  const flags = s.aircraftFlags();
  ctx.font = "10px system-ui, sans-serif";
  for (let i = 0; i < ids.length; i++) {
    const x = px(xs[i]!);
    const y = py(ys[i]!);
    const radians = (headings[i]! / 10) * (Math.PI / 180);
    ctx.strokeStyle = PHASE_COLOURS[phases[i]!] ?? ink;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + 10 * Math.sin(radians), y - 10 * Math.cos(radians));
    ctx.stroke();
    ctx.fillStyle = PHASE_COLOURS[phases[i]!] ?? ink;
    ctx.beginPath();
    ctx.arc(x, y, 4, 0, 2 * Math.PI);
    ctx.fill();
    const flag = flags[i]!;
    if (flag & (FLAG_PAN_PAN | FLAG_MAYDAY)) {
      ctx.strokeStyle = flag & FLAG_MAYDAY ? "#d03b3b" : "#e0a030";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.arc(x, y, 7, 0, 2 * Math.PI);
      ctx.stroke();
    }
    // Parked aircraft go unlabelled, or the stands would be unreadable.
    if (phases[i] === Phase.AtGate || phases[i] === Phase.AtStand) continue;
    ctx.fillStyle = flag & FLAG_DELAYED ? "#d03b3b" : ink;
    ctx.fillText(live.roster.get(ids[i]!)?.flight ?? String(ids[i]), x + 6, y - 6);
  }
}

/** A small line chart of the history's delay and waiting columns. */
function HistoryChart({ history }: { history: PlainHistory | undefined }) {
  const w = 360;
  const h = 120;
  if (!history || history.timeS.length < 2) return <p className="sub">The chart starts after the first samples.</p>;
  const n = history.timeS.length;
  const series: [Uint32Array, string, string][] = [
    [history.averageDelayS, "var(--series-1)", "average delay"],
    [history.waiting, "var(--series-2)", "waiting"],
    [history.diversions, "var(--status-critical)", "diversions (hour)"],
  ];
  const line = (values: Uint32Array) => {
    const top = Math.max(1, ...values);
    return Array.from(values, (v, i) => `${(i / (n - 1)) * w},${h - (v / top) * h}`).join(" ");
  };
  return (
    <figure className="history">
      <svg viewBox={`0 0 ${w} ${h}`} width={w} height={h} role="img" aria-label="Recovery chart">
        {series.map(([values, colour, label]) => (
          <polyline key={label} points={line(values)} fill="none" stroke={colour} strokeWidth={1.5} />
        ))}
      </svg>
      <figcaption>
        {clockAt(history.timeS[0]!)} to {clockAt(history.timeS[n - 1]!)}:{" "}
        {series.map(([values, colour, label]) => (
          <span key={label} style={{ color: colour }}>
            {label} {values[n - 1]}{" "}
          </span>
        ))}
        (each line scaled to its own peak)
      </figcaption>
    </figure>
  );
}

export function LivePage({ ready, active }: { ready: boolean; active: boolean }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const liveRef = useRef<Live | undefined>(undefined);
  const airfieldRef = useRef<PlainAirfield | undefined>(undefined);
  const [seedText, setSeedText] = useState("1");
  const [preset, setPreset] = useState<number>(Preset.ParallelsAndCrossing);
  const [traffic, setTraffic] = useState<number>(TrafficLevel.Normal);
  const [rush, setRush] = useState(true);
  const [surprises, setSurprises] = useState<number>(SurpriseLevel.Occasional);
  const [speed, setSpeed] = useState<number>(Speed.X20);
  const [clock, setClock] = useState("");
  const [stats, setStats] = useState<PlainStats | undefined>();
  const [history, setHistory] = useState<PlainHistory | undefined>();
  const [events, setEvents] = useState<Event[]>([]);
  const [airfield, setAirfield] = useState<PlainAirfield | undefined>();
  const [layout, setLayout] = useState<PlainLayout | undefined>();
  const [aircraft, setAircraft] = useState<[number, string][]>([]);
  const [message, setMessage] = useState("");
  const [stopped, setStopped] = useState<string | undefined>();
  const [error, setError] = useState<string | undefined>();
  // Command inputs.
  const [runway, setRunway] = useState("");
  const [minutes, setMinutes] = useState(30);
  const [mode, setMode] = useState<number>(RunwayMode.Mixed);
  const [scope, setScope] = useState<number>(StopScope.All);
  const [wind, setWind] = useState({ direction: 270, speed: 10, gust: 0 });
  const [visibility, setVisibility] = useState<number>(Visibility.Good);
  const [surface, setSurface] = useState<number>(Surface.Dry);
  const [terminal, setTerminal] = useState("");
  const [gates, setGates] = useState(10);
  const [target, setTarget] = useState(0);
  const [emergency, setEmergency] = useState<number>(Emergency.Mayday);
  const eventsRef = useRef<Event[]>([]);
  const stoppedRef = useRef(false);
  const [ground, setGround] = useState(true);
  const groundRef = useRef(true);
  const seed = parseSeed(seedText);

  const adopt = (session: Session, seedLabel: string) => {
    try {
      liveRef.current?.session.free();
    } catch {
      // A trapped instance cannot free; the page reload starts afresh.
    }
    const l = copyLayout(session);
    liveRef.current = { session, seed: seedLabel, layout: l, roster: new Map(), airfieldVersion: -1, logged: [] };
    eventsRef.current = [];
    setLayout(l);
    setRunway(l.runways[0]?.name ?? "");
    setTerminal(l.terminals[0]?.name ?? "");
    setSpeed(session.speed());
    setStopped(undefined);
    setMessage("");
    setError(undefined);
  };

  const start = () => {
    if (seed === undefined) return;
    const options = new SessionOptions();
    options.seed = seed;
    options.preset = preset;
    options.traffic = traffic;
    options.rushHours = rush;
    options.surprises = surprises;
    options.speed = speed === Speed.Paused ? Speed.X20 : speed;
    try {
      adopt(new Session(options), String(seed));
    } catch (e: unknown) {
      setError(String(e));
    } finally {
      options.free();
    }
  };

  useEffect(() => {
    if (ready && !liveRef.current) start();
    // Start once, when the wasm is loaded.
  }, [ready]);

  // The frame loop: tick, take what changed, draw. React state is touched
  // only a few times a second.
  useEffect(() => {
    if (!active) return;
    let frame = 0;
    let last = performance.now();
    let lastPanel = 0;
    let lastChart = 0;
    const loop = (now: number) => {
      frame = requestAnimationFrame(loop);
      const live = liveRef.current;
      const canvas = canvasRef.current;
      if (!live || !canvas || stoppedRef.current) return;
      try {
        live.session.tick(Math.round(now - last));
        applyRoster(live.session, live.roster);
        const fresh = takeEvents(live.session);
        if (fresh.length) eventsRef.current = [...fresh.reverse(), ...eventsRef.current].slice(0, EVENTS_SHOWN);
        const version = live.session.airfieldVersion();
        if (version !== live.airfieldVersion) {
          live.airfieldVersion = version;
          airfieldRef.current = copyAirfield(live.session);
          setAirfield(airfieldRef.current);
        }
        draw(canvas, live, airfieldRef.current, groundRef.current);
        if (now - lastPanel > 250) {
          lastPanel = now;
          setClock(live.session.clockText());
          setStats(copyStats(live.session));
          setEvents(eventsRef.current);
          setAircraft(Array.from(live.roster, ([id, a]) => [id, a.flight]));
        }
        if (now - lastChart > 1000) {
          lastChart = now;
          setHistory(copyHistory(live.session));
        }
      } catch (e: unknown) {
        // A panic in WebAssembly traps; the instance cannot be used again.
        stoppedRef.current = true;
        setStopped(`Simulation stopped (seed ${live.seed}): ${String(e)}`);
      }
      last = now;
    };
    frame = requestAnimationFrame((now) => {
      last = now;
      loop(now);
    });
    return () => cancelAnimationFrame(frame);
  }, [active]);
  useEffect(() => {
    stoppedRef.current = stopped !== undefined;
  }, [stopped]);

  /** Runs a command and shows what became of it. */
  const command = (run: (s: Session) => { accepted: boolean; message: string; logged: string; free(): void }) => {
    const live = liveRef.current;
    if (!live || stopped) return;
    try {
      const result = run(live.session);
      setMessage(result.accepted ? "Done." : `Refused: ${result.message}`);
      if (result.logged) live.logged.push(result.logged);
      result.free();
    } catch (e: unknown) {
      setStopped(`Simulation stopped (seed ${live.seed}): ${String(e)}`);
    }
  };

  const changeSpeed = (s: Speed) => {
    setSpeed(s);
    liveRef.current?.session.setSpeed(s);
  };

  const exportRecord = () => {
    const live = liveRef.current;
    if (!live) return;
    const blob = new Blob([live.session.record()], { type: "application/json" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `airport-session-${live.seed}.json`;
    a.click();
    URL.revokeObjectURL(a.href);
  };

  const importRecord = async (file: File) => {
    const text = await file.text();
    try {
      const session = Session.fromRecord(text);
      adopt(session, /"seed"\s*:\s*(\d+)/.exec(text)?.[1] ?? "?");
    } catch (e: unknown) {
      setError(`Not a record: ${String(e)}`);
    }
  };

  const copyLog = () => {
    const live = liveRef.current;
    if (live) void navigator.clipboard?.writeText(`[${live.logged.join(",\n")}]`);
  };

  return (
    <>
      <p className="lede">
        A live airport for debugging: endless seeded traffic, surprises and your commands, all worked out in Rust. This
        page only draws what the session returns.
      </p>

      <form
        className="controls"
        onSubmit={(e) => {
          e.preventDefault();
          start();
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
            value={seedText}
            onChange={(e) => setSeedText(e.target.value.trim())}
          />
        </label>
        <EnumSelect label="Preset" e={Preset} value={preset} onChange={setPreset} />
        <EnumSelect label="Traffic" e={TrafficLevel} value={traffic} onChange={setTraffic} />
        <label>
          Rush hours
          <input type="checkbox" checked={rush} onChange={(e) => setRush(e.target.checked)} />
        </label>
        <EnumSelect label="Surprises" e={SurpriseLevel} value={surprises} onChange={setSurprises} />
        <button type="submit" disabled={!ready || seed === undefined || stopped !== undefined}>
          New session
        </button>
        <button type="button" onClick={exportRecord} disabled={!layout}>
          Export record
        </button>
        <label>
          Import record
          <input
            type="file"
            accept="application/json,.json"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void importRecord(file);
              e.target.value = "";
            }}
          />
        </label>
      </form>

      {error && <p role="alert">{error}</p>}
      {stopped && (
        <p role="alert" className="stopped">
          {stopped} The WebAssembly instance cannot run again: reload the page to start afresh.{" "}
          <button onClick={copyLog}>Copy command log</button>
        </p>
      )}

      <div className="live">
        <div className="live-map">
          <div className="speed" role="group" aria-label="Speed">
            <strong className="mono">{clock}</strong>
            {SPEEDS.map(([s, label]) => (
              <button key={s} type="button" aria-pressed={speed === s} onClick={() => changeSpeed(s)}>
                {label}
              </button>
            ))}
            <button
              type="button"
              aria-pressed={ground}
              title="Show the ground alone, or the whole airspace"
              onClick={() => {
                groundRef.current = !ground;
                setGround(!ground);
              }}
            >
              {ground ? "Ground" : "Airspace"}
            </button>
          </div>
          <canvas ref={canvasRef} className="map" />
          <ul className="legend">
            {PHASE_COLOURS.map((c, i) => (
              <li key={i}>
                <span style={{ background: c }} /> {Phase[i]}
              </li>
            ))}
          </ul>
        </div>

        <div className="live-side">
          {stats && (
            <dl className="stats compact">
              <div>
                <dt>Waiting to land</dt>
                <dd>{stats.waitingToLand}</dd>
              </div>
              <div>
                <dt>On approach</dt>
                <dd>{stats.onApproach}</dd>
              </div>
              <div>
                <dt>Holding short</dt>
                <dd>{stats.holdingShort}</dd>
              </div>
              <div>
                <dt>At gates</dt>
                <dd>{stats.atGates}</dd>
              </div>
              <div>
                <dt>Waiting for gate</dt>
                <dd>{stats.waitingForGate}</dd>
              </div>
              <div>
                <dt>Landed</dt>
                <dd>{stats.landed}</dd>
              </div>
              <div>
                <dt>Departed</dt>
                <dd>{stats.departed}</dd>
              </div>
              <div>
                <dt>Diverted</dt>
                <dd>{stats.diverted}</dd>
              </div>
              <div>
                <dt>Cancelled</dt>
                <dd>{stats.cancelled}</dd>
              </div>
              <div>
                <dt>Avg delay (1 h)</dt>
                <dd>{stats.averageDelayS} s</dd>
              </div>
              <div>
                <dt>Movements (1 h)</dt>
                <dd>{stats.movementsLastHour}</dd>
              </div>
            </dl>
          )}
          <HistoryChart history={history} />

          {airfield && (
            <p className="sub">
              Wind {airfield.windDirectionDeg}° {airfield.windSpeedKt} kt
              {airfield.gustKt !== undefined && ` gusting ${airfield.gustKt}`} · {Visibility[airfield.visibility]}{" "}
              visibility · {Surface[airfield.surface]} ·{" "}
              {airfield.runways
                .map(
                  (r) =>
                    `${r.name}: ${r.activeEnd ?? "not in use"}${r.closedUntilS !== undefined ? ` closed to ${clockAt(r.closedUntilS)}` : ""}${r.inspectionUntilS !== undefined ? ` inspection to ${clockAt(r.inspectionUntilS)}` : ""} (${RunwayMode[r.mode]})`,
                )
                .join(" · ")}
              {airfield.groundStops.length > 0 &&
                ` · ground stop: ${airfield.groundStops.map((g) => `${StopScope[g.scope]} (${Reason[g.reason]})`).join(", ")}`}
            </p>
          )}

          <fieldset className="commands">
            <legend>Commands</legend>
            <div>
              <label>
                Runway
                <select value={runway} onChange={(e) => setRunway(e.target.value)}>
                  {layout?.runways.map((r) => (
                    <option key={r.name}>{r.name}</option>
                  ))}
                </select>
              </label>
              <label>
                Minutes
                <input
                  type="number"
                  min={1}
                  max={1440}
                  value={minutes}
                  onChange={(e) => setMinutes(Math.trunc(Number(e.target.value)))}
                />
              </label>
              <button type="button" onClick={() => command((s) => s.closeRunway(runway, minutes))}>
                Close
              </button>
              <button type="button" onClick={() => command((s) => s.openRunway(runway))}>
                Open
              </button>
              <EnumSelect label="Mode" e={RunwayMode} value={mode} onChange={setMode} />
              <button type="button" onClick={() => command((s) => s.setRunwayMode(runway, mode))}>
                Set mode
              </button>
            </div>
            <div>
              <EnumSelect label="Stop" e={StopScope} value={scope} onChange={setScope} />
              <button type="button" onClick={() => command((s) => s.groundStop(scope))}>
                Ground stop
              </button>
              <button type="button" onClick={() => command((s) => s.liftGroundStop())}>
                Lift
              </button>
            </div>
            <div>
              <label>
                Wind from
                <input
                  type="number"
                  min={0}
                  max={360}
                  value={wind.direction}
                  onChange={(e) => setWind({ ...wind, direction: Math.trunc(Number(e.target.value)) })}
                />
              </label>
              <label>
                kt
                <input
                  type="number"
                  min={0}
                  max={200}
                  value={wind.speed}
                  onChange={(e) => setWind({ ...wind, speed: Math.trunc(Number(e.target.value)) })}
                />
              </label>
              <label>
                Gust (0 none)
                <input
                  type="number"
                  min={0}
                  max={200}
                  value={wind.gust}
                  onChange={(e) => setWind({ ...wind, gust: Math.trunc(Number(e.target.value)) })}
                />
              </label>
              <button
                type="button"
                onClick={() => command((s) => s.setWind(wind.direction, wind.speed, wind.gust || undefined))}
              >
                Set wind
              </button>
            </div>
            <div>
              <EnumSelect label="Visibility" e={Visibility} value={visibility} onChange={setVisibility} />
              <EnumSelect label="Surface" e={Surface} value={surface} onChange={setSurface} />
              <button type="button" onClick={() => command((s) => s.setConditions(visibility, surface))}>
                Set conditions
              </button>
            </div>
            <div>
              <label>
                Terminal
                <select value={terminal} onChange={(e) => setTerminal(e.target.value)}>
                  {layout?.terminals.map((t) => (
                    <option key={t.name}>{t.name}</option>
                  ))}
                </select>
              </label>
              <label>
                Gates
                <input
                  type="number"
                  min={0}
                  max={200}
                  value={gates}
                  onChange={(e) => setGates(Math.trunc(Number(e.target.value)))}
                />
              </label>
              <button type="button" onClick={() => command((s) => s.setGates(terminal, gates))}>
                Set gates
              </button>
            </div>
            <div>
              <label>
                Aircraft
                <select value={target} onChange={(e) => setTarget(Number(e.target.value))}>
                  <option value={0}>choose</option>
                  {aircraft.map(([id, flight]) => (
                    <option key={id} value={id}>
                      {flight}
                    </option>
                  ))}
                </select>
              </label>
              <EnumSelect label="Emergency" e={Emergency} value={emergency} onChange={setEmergency} />
              <button type="button" onClick={() => command((s) => s.declareEmergency(target, emergency))}>
                Declare
              </button>
            </div>
            <div>
              <EnumSelect
                label="Surprises"
                e={SurpriseLevel}
                value={surprises}
                onChange={(v) => {
                  setSurprises(v);
                  command((s) => s.setSurprises(v));
                }}
              />
            </div>
            {message && <p className="sub">{message}</p>}
          </fieldset>

          <ol className="events" aria-label="Event log">
            {events.map((e, i) => (
              <li key={`${e.atS}-${i}-${e.text}`} className={Severity[e.severity]?.toLowerCase()}>
                <span className="mono">{clockAt(e.atS)}</span> {e.text}
              </li>
            ))}
          </ol>
        </div>
      </div>
    </>
  );
}

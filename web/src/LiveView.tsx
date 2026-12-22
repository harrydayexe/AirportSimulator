// "Live (debug)": a top-down canvas of the live session (P9), with every
// command, the event log, the stats and the recovery chart. It only draws:
// the session in Rust works out every position, time and rule, and this page
// calls its methods and stores what they return. Turning decimetres and
// tenths of a degree into pixels and radians is drawing.
import { useRef, useState } from "react";
import {
  type CommandResult,
  type Session,
  Emergency,
  Phase,
  Preset,
  Reason,
  RunwayMode,
  Speed,
  StopScope,
  Surface,
  SurpriseLevel,
  TrafficLevel,
  Visibility,
  clockAt,
} from "./wasm/airport_play_wasm.js";
import { PHASE_COLOURS, drawMap } from "./map";
import { EnumSelect, EventLog, StatsList } from "./parts";
import { RecoveryChart } from "./RecoveryChart";
import { parseSeed } from "./sim";
import { DEFAULT_START, useSession } from "./useSession";

const SPEEDS: [Speed, string][] = [
  [Speed.Paused, "Pause"],
  [Speed.X1, "1×"],
  [Speed.X5, "5×"],
  [Speed.X10, "10×"],
  [Speed.X20, "20×"],
  [Speed.X60, "60×"],
  [Speed.X120, "120×"],
];

export function LivePage({ ready, active }: { ready: boolean; active: boolean }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [seedText, setSeedText] = useState(String(DEFAULT_START.seed));
  const [preset, setPreset] = useState<number>(DEFAULT_START.preset);
  const [traffic, setTraffic] = useState<number>(DEFAULT_START.traffic);
  const [rush, setRush] = useState(DEFAULT_START.rushHours);
  const [surprises, setSurprises] = useState<number>(DEFAULT_START.surprises);
  const [message, setMessage] = useState("");
  // Command inputs.
  const [chosenRunway, setRunway] = useState("");
  const [minutes, setMinutes] = useState(30);
  const [mode, setMode] = useState<number>(RunwayMode.Mixed);
  const [scope, setScope] = useState<number>(StopScope.All);
  const [wind, setWind] = useState({ direction: 270, speed: 10, gust: 0 });
  const [visibility, setVisibility] = useState<number>(Visibility.Good);
  const [surface, setSurface] = useState<number>(Surface.Dry);
  const [chosenTerminal, setTerminal] = useState("");
  const [gates, setGates] = useState(10);
  const [target, setTarget] = useState(0);
  const [emergency, setEmergency] = useState<number>(Emergency.Mayday);
  const [ground, setGround] = useState(true);
  const seed = parseSeed(seedText);

  const session = useSession({
    ready,
    active,
    defaults: DEFAULT_START,
    onFrame: (live) => canvasRef.current && drawMap(canvasRef.current, live, ground),
  });
  const { layout, airfield, panel, history, speed, stopped, error } = session;
  const runway = layout?.runways.find((r) => r.name === chosenRunway)?.name ?? layout?.runways[0]?.name ?? "";
  const terminal = layout?.terminals.find((t) => t.name === chosenTerminal)?.name ?? layout?.terminals[0]?.name ?? "";

  const start = () => {
    if (seed === undefined) return;
    setMessage("");
    session.start({
      ...DEFAULT_START,
      seed,
      preset,
      traffic,
      rushHours: rush,
      surprises,
      speed: speed === Speed.Paused ? Speed.X20 : speed,
    });
  };

  /** Runs a command and shows what became of it. */
  const command = (run: (s: Session) => CommandResult) => {
    const outcome = session.command(run);
    if (outcome) setMessage(outcome.accepted ? "Done." : `Refused: ${outcome.message}`);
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
        <button type="button" onClick={session.exportRecord} disabled={!layout || session.stopped !== undefined}>
          Export record
        </button>
        <label>
          Import record
          <input
            type="file"
            accept="application/json,.json"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void session.importRecord(file);
              e.target.value = "";
            }}
          />
        </label>
      </form>

      {error && <p role="alert">{error}</p>}
      {stopped && (
        <p role="alert" className="stopped">
          {stopped} The WebAssembly instance cannot run again: reload the page to start afresh.{" "}
          <button onClick={session.copyLog}>Copy command log</button>
        </p>
      )}

      <div className="live">
        <div className="live-map">
          <div className="speed" role="group" aria-label="Speed">
            <strong className="mono">{panel?.clock}</strong>
            {SPEEDS.map(([s, label]) => (
              <button key={s} type="button" aria-pressed={speed === s} onClick={() => session.setSpeed(s)}>
                {label}
              </button>
            ))}
            <button
              type="button"
              aria-pressed={ground}
              title="Show the ground alone, or the whole airspace"
              onClick={() => setGround(!ground)}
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
          {panel && (
            <StatsList stats={panel.stats} />
          )}
          <RecoveryChart history={history} />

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
                  {panel?.aircraft.map(([id, flight]) => (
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

          <EventLog events={panel?.events ?? []} />
        </div>
      </div>
    </>
  );
}

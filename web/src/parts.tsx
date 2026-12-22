// Pieces of the panel that the airport page and the debug page share.
import { Severity, clockAt } from "./wasm/airport_play_wasm.js";
import type { Event, PlainHistory, PlainStats } from "./live";

/** Options of an enum's names, for a `<select>`. */
function names(e: object): [number, string][] {
  return Object.entries(e)
    .filter(([, v]) => typeof v === "number")
    .map(([k, v]) => [v as number, k]);
}

export function EnumSelect({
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

/** The airport at a glance. */
export function StatsList({ stats }: { stats: PlainStats }) {
  return (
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
  );
}

/** What happened, latest first. */
export function EventLog({ events }: { events: Event[] }) {
  return (
    <ol className="events" aria-label="Event log">
      {events.map((e, i) => (
        <li key={`${e.atS}-${i}-${e.text}`} className={Severity[e.severity]?.toLowerCase()}>
          <span className="mono">{clockAt(e.atS)}</span> {e.text}
        </li>
      ))}
    </ol>
  );
}

/** A small line chart of the history's delay and waiting columns. */
export function HistoryChart({ history }: { history: PlainHistory | undefined }) {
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

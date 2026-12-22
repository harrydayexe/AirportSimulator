// The recovery chart: delay, waiting flights and diversions over the same
// hours, one above the other, with a line where each disruption began.
import { type PointerEvent, useState } from "react";
import { clockAt, timeAt } from "./wasm/airport_play_wasm.js";
import type { PlainHistory } from "./live";

const WIDTH = 300;
const HEIGHT = 46;
/** Room above and below a line for its stroke. */
const EDGE = 3;
/** How many disruptions are listed by name. */
const LISTED = 4;
const TABLE_EVERY = 3;

const minutes = (seconds: number) => `${Math.round(seconds / 60)} min`;
const plain = (value: number) => String(value);

interface Series {
  label: string;
  values: Uint32Array;
  text: (value: number) => string;
  /** The least the top of its scale stands for, so that small changes look small. */
  leastTop: number;
}

/** The newest `samples` rows, or all of them. */
export function RecoveryChart({ history, samples = Infinity }: { history: PlainHistory | undefined; samples?: number }) {
  const [hovered, setHovered] = useState<number | undefined>();
  const all = history?.timeS.length ?? 0;
  if (!history || all < 2) return <p className="sub">The chart starts after the first samples.</p>;

  const from = Math.max(0, all - samples);
  const times = history.timeS.subarray(from);
  const first = times[0]!;
  const last = Math.max(times[times.length - 1]!, ...history.markS);
  const xOf = (atS: number) => ((atS - first) / (last - first)) * WIDTH;
  const series: Series[] = [
    { label: "Average delay, past hour", values: history.averageDelayS, text: minutes, leastTop: 600 },
    { label: "Flights waiting", values: history.waiting, text: plain, leastTop: 10 },
    { label: "Diversions, past hour", values: history.diversions, text: plain, leastTop: 5 },
  ].map((s) => ({ ...s, values: s.values.subarray(from) }));
  const marks = history.markText
    .map((text, i) => ({ text, atS: history.markS[i]!, number: i + 1 }))
    .filter((m) => m.atS >= first);
  const listed = marks.slice(-LISTED);
  const shown = Math.min(hovered ?? times.length - 1, times.length - 1);

  const hover = (e: PointerEvent<SVGSVGElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const atS = first + ((e.clientX - box.left) / box.width) * (last - first);
    let nearest = 0;
    times.forEach((t, i) => {
      if (Math.abs(t - atS) < Math.abs(times[nearest]! - atS)) nearest = i;
    });
    setHovered(nearest);
  };

  return (
    <figure className="recovery">
      <figcaption>
        <strong>Recovery</strong>
        <span className="sub">{hovered === undefined ? "now" : `at ${clockAt(times[shown]!)}`}</span>
      </figcaption>
      {series.map(({ label, values, text, leastTop }, row) => {
        const top = Math.max(leastTop, ...values);
        const yOf = (v: number) => HEIGHT - EDGE - (v / top) * (HEIGHT - 2 * EDGE);
        const points = Array.from(values, (v, i) => `${xOf(times[i]!)},${yOf(v)}`).join(" ");
        return (
          <div key={label}>
            <div className="series">
              <span>{label}</span>
              <strong>{text(values[shown]!)}</strong>
            </div>
            <svg
              viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
              role="img"
              aria-label={`${label}: ${text(values[values.length - 1]!)} now, at most ${text(Math.max(...values))}`}
              onPointerMove={hover}
              onPointerLeave={() => setHovered(undefined)}
            >
              <line className="base" x1={0} x2={WIDTH} y1={HEIGHT - 1} y2={HEIGHT - 1} />
              {marks.map((m) => (
                <line key={m.number} className="mark" x1={xOf(m.atS)} x2={xOf(m.atS)} y1={0} y2={HEIGHT} />
              ))}
              <polyline points={points} />
              {hovered !== undefined && (
                <line className="hair" x1={xOf(times[shown]!)} x2={xOf(times[shown]!)} y1={0} y2={HEIGHT} />
              )}
              <circle cx={xOf(times[shown]!)} cy={yOf(values[shown]!)} r={3.5} />
            </svg>
            {row === series.length - 1 && (
              <div className="axis">
                <span>{timeAt(first)}</span>
                <span>{timeAt(last)}</span>
              </div>
            )}
          </div>
        );
      })}
      {listed.length > 0 && (
        <ul className="marks" aria-label="Latest disruptions">
          {listed.reverse().map((m) => (
            <li key={m.number}>
              <span className="mono">{timeAt(m.atS)}</span> {m.text}
            </li>
          ))}
        </ul>
      )}
      <details>
        <summary>As a table</summary>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>Time</th>
                <th className="num">Delay</th>
                <th className="num">Waiting</th>
                <th className="num">Diverted</th>
              </tr>
            </thead>
            <tbody>
              {Array.from(times, (t, i) => ({ t, i }))
                .reverse()
                .filter((_, i) => i % TABLE_EVERY === 0)
                .map(({ t, i }) => (
                  <tr key={t}>
                    <td>{timeAt(t)}</td>
                    {series.map((s) => (
                      <td key={s.label} className="num">
                        {s.text(s.values[i]!)}
                      </td>
                    ))}
                  </tr>
                ))}
            </tbody>
          </table>
        </div>
      </details>
    </figure>
  );
}

import type { ReactNode } from "react";
import { Speed } from "../wasm/airport_play_wasm.js";
import type { PlainAirfield } from "../live";
import { PageMenu } from "./PageMenu";

const SPEEDS: [Speed, string][] = [
  [Speed.X1, "1×"],
  [Speed.X5, "5×"],
  [Speed.X10, "10×"],
  [Speed.X20, "20×"],
  [Speed.X60, "60×"],
];

/** The airport, the time, what is happening, the wind, the runways in use and the speed. */
export function TopStrip({
  name,
  edit,
  clock,
  airfield,
  speed,
  onSpeed,
  onPause,
  children,
}: {
  /** The airport's name, which leads back to the others. */
  name: string | undefined;
  /** The address where the airport is drawn, if it is one of the user's own. */
  edit: string | undefined;
  clock: string | undefined;
  airfield: PlainAirfield | undefined;
  speed: Speed;
  onSpeed: (speed: Speed) => void;
  onPause: () => void;
  children: ReactNode;
}) {
  const paused = speed === Speed.Paused;
  return (
    <div className="card top-strip">
      <PageMenu />
      {name && (
        <a className="airport-name" href="#airport" title="Choose another airport">
          {name}
        </a>
      )}
      {edit && (
        <a className="edit" href={edit}>
          Edit
        </a>
      )}
      <strong className="clock">{clock ?? "--:--"}</strong>
      <strong className="headline" role="status" title={airfield?.headline}>
        {airfield?.headline}
      </strong>
      {airfield && (
        <>
          <Wind airfield={airfield} />
          <span className="fact use">{airfield.runwayUse}</span>
        </>
      )}
      <div className="buttons" role="group" aria-label="Speed">
        <button type="button" aria-pressed={paused} aria-label={paused ? "Play" : "Pause"} title="Space" onClick={onPause}>
          <svg viewBox="0 0 16 16" width="12" height="16" aria-hidden="true" fill="currentColor">
            <path d={paused ? "M3 1l11 7-11 7z" : "M2 1h4v14H2zM10 1h4v14h-4z"} />
          </svg>
        </button>
        {SPEEDS.map(([s, label]) => (
          <button key={s} type="button" aria-pressed={speed === s} onClick={() => onSpeed(s)}>
            {label}
          </button>
        ))}
      </div>
      {children}
    </div>
  );
}

/** The wind, with an arrow the way it blows on a map with north at the top. */
function Wind({ airfield: { windDirectionDeg, windSpeedKt, gustKt } }: { airfield: PlainAirfield }) {
  return (
    <span className="fact" title="The arrow points the way the wind blows, with north at the top">
      <span className="sub">Wind</span>
      <svg
        viewBox="0 0 16 16"
        width="16"
        height="16"
        aria-hidden="true"
        style={{ transform: `rotate(${windDirectionDeg + 180}deg)` }}
      >
        <path d="M8 1l5 6H9.2v8H6.8V7H3z" fill="currentColor" />
      </svg>
      {String(windDirectionDeg).padStart(3, "0")}° {windSpeedKt}
      {gustKt !== undefined && ` gusting ${gustKt}`} kt
    </span>
  );
}

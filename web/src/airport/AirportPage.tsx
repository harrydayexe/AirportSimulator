// The airport page: the scene, and the controls laid over it. It only draws:
// every position, time, rule and word of status comes from the session.
import { useEffect, useRef } from "react";
import { Preset, Speed } from "../wasm/airport_play_wasm.js";
import { PAGES } from "../pages";
import { DEFAULT_START, type Start, useSession } from "../useSession";
import type { View } from "./camera";
import { AirportScene } from "./scene";

/** A busy airport from the first frame. */
const START: Start = {
  ...DEFAULT_START,
  preset: Preset.MidfieldTerminal,
  speed: Speed.X10,
  skipMinutes: 75,
};

const VIEWS: [View, string][] = [
  ["airport", "Airport"],
  ["gates", "Gates"],
  ["runway", "Runway"],
];

export function AirportPage({
  ready,
  active,
  loadError,
}: {
  ready: boolean;
  active: boolean;
  loadError: string | undefined;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sceneRef = useRef<AirportScene | undefined>(undefined);
  const { live, layout, airfield, panel, stopped, error } = useSession({
    ready,
    active,
    defaults: START,
    onFrame: ({ frame, roster }) => sceneRef.current?.update(frame, roster),
  });
  const problem = loadError ?? stopped ?? error;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !layout) return;
    const scene = new AirportScene(canvas, layout);
    if (live.current) scene.setAirfield(live.current.airfield);
    sceneRef.current = scene;
    const watcher = new ResizeObserver(() => scene.resize());
    watcher.observe(canvas);
    return () => {
      watcher.disconnect();
      sceneRef.current = undefined;
      scene.dispose();
    };
  }, [layout, live]);

  useEffect(() => {
    if (airfield) sceneRef.current?.setAirfield(airfield);
  }, [airfield]);

  return (
    <div className="airport">
      <canvas ref={canvasRef} className="scene" />
      <div className="top-strip">
        <PageMenu />
        <strong className="clock">{panel?.clock ?? "--:--"}</strong>
        <div className="buttons" role="group" aria-label="View">
          {VIEWS.map(([view, label]) => (
            <button key={view} type="button" onClick={() => sceneRef.current?.setView(view)}>
              {label}
            </button>
          ))}
        </div>
      </div>
      {problem && (
        <p className="notice" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}

/** Links to the other pages. */
function PageMenu() {
  return (
    <details className="page-menu">
      <summary aria-label="Other pages">
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <path d="M2 4h12M2 8h12M2 12h12" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </svg>
      </summary>
      <nav aria-label="Pages">
        {PAGES.filter((p) => p.hash !== "#airport").map((p) => (
          <a key={p.hash} href={p.hash}>
            {p.label}
          </a>
        ))}
      </nav>
    </details>
  );
}

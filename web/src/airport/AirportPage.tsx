// The airport page: the scene, and the controls laid over it. It only draws:
// every position, time, rule and word of status comes from the session.
import { Preset, Speed } from "../wasm/airport_play_wasm.js";
import { PAGES } from "../pages";
import { DEFAULT_START, type Start, useSession } from "../useSession";

/** A busy airport from the first frame. */
const START: Start = {
  ...DEFAULT_START,
  preset: Preset.MidfieldTerminal,
  speed: Speed.X10,
  skipMinutes: 75,
};

const nothing = () => {};

export function AirportPage({
  ready,
  active,
  loadError,
}: {
  ready: boolean;
  active: boolean;
  loadError: string | undefined;
}) {
  const { panel, stopped, error } = useSession({ ready, active, defaults: START, onFrame: nothing });
  const problem = loadError ?? stopped ?? error;

  return (
    <div className="airport">
      <div className="top-strip">
        <PageMenu />
        <strong className="clock">{panel?.clock ?? "--:--"}</strong>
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

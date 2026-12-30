import { useCallback, useState } from "react";
import type { ExtraPagesProps } from "./extraPages";
import { LivePage } from "./LiveView";
import { PAGES } from "./pages";
import { ReplayPage } from "./ReplayView";
import { RunwayPage } from "./RunwayPage";
import { loadSim } from "./sim";
import { useLoaded } from "./useLoaded";

/** Every page but the airport page, with the tabs that lead to them. */
export default function ExtraViews({ page, playReady, loadError }: ExtraPagesProps) {
  const [simError, setSimError] = useState<string | undefined>();
  const failed = useCallback((e: unknown) => setSimError(`Failed to load the simulator: ${String(e)}`), []);
  const ready = useLoaded(loadSim, page === "#runways" || page === "#replicas", failed);
  const error = simError ?? loadError;

  return (
    <main hidden={page === "#airport"}>
      <header>
        <h1>Airport Simulator</h1>
        <nav className="tabs" aria-label="Pages">
          {PAGES.map((p) => (
            <a key={p.hash} href={p.hash} aria-current={page === p.hash ? "page" : undefined}>
              {p.label}
            </a>
          ))}
        </nav>
      </header>
      {error && <p role="alert">{error}</p>}
      <div hidden={page !== "#runways"}>
        <RunwayPage ready={ready} />
      </div>
      <div hidden={page !== "#replicas"}>
        <ReplayPage ready={ready} active={page === "#replicas"} />
      </div>
      <div hidden={page !== "#live"}>
        <LivePage ready={playReady} active={page === "#live"} />
      </div>
    </main>
  );
}

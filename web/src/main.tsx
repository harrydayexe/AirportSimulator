import { ExtraPages } from "#extra-pages";
import { StrictMode, Suspense, useCallback, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { AirportPage } from "./airport/AirportPage";
import { loadPlay } from "./live";
import { type Page, pageOf } from "./pages";
import { useLoaded } from "./useLoaded";

function App() {
  const [error, setError] = useState<string | undefined>();
  const [hash, setHash] = useState(() => window.location.hash);
  const page: Page = pageOf(hash);
  const failed = useCallback((e: unknown) => setError(`Failed to load the simulator: ${String(e)}`), []);
  const playReady = useLoaded(loadPlay, page === "#airport" || page === "#live", failed);

  useEffect(() => {
    const onHash = () => setHash(window.location.hash);
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  // Every page stays mounted, so each keeps its run when another is shown.
  return (
    <>
      <div hidden={page !== "#airport"}>
        <AirportPage ready={playReady} active={page === "#airport"} hash={hash} loadError={error} />
      </div>
      <Suspense>
        <ExtraPages page={page} playReady={playReady} loadError={error} />
      </Suspense>
    </>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

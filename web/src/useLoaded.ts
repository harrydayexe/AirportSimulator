import { useEffect, useRef, useState } from "react";

/** Loads a wasm bundle once `wanted`, and says when it can be used. */
export function useLoaded(load: () => Promise<void>, wanted: boolean, onError: (e: unknown) => void): boolean {
  const [ready, setReady] = useState(false);
  const started = useRef(false);
  useEffect(() => {
    if (!wanted || started.current) return;
    started.current = true;
    load().then(() => setReady(true), onError);
  }, [load, wanted, onError]);
  return ready;
}

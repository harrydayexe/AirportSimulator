import { type PointerEvent, type Ref, useImperativeHandle, useRef } from "react";
import { type MapSpot, drawAirspace } from "../map";
import type { Live } from "../useSession";
import { nearest } from "./pick";

const REDRAW_MS = 100;

export interface AirspaceHandle {
  /** Draws the map again, if it is time to. */
  update(live: Live, selected: number | undefined): void;
}

/** The whole sky from above, where planes wait far beyond the scene's edge. */
export function AirspaceMap({ ref, onPick }: { ref: Ref<AirspaceHandle>; onPick: (id: number | undefined) => void }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const spots = useRef<MapSpot[]>([]);
  const drawnMs = useRef(0);

  useImperativeHandle(ref, () => ({
    update(live, selected) {
      const now = performance.now();
      if (!canvasRef.current || now - drawnMs.current < REDRAW_MS) return;
      drawnMs.current = now;
      spots.current = drawAirspace(canvasRef.current, live, selected);
    },
  }), []);

  const pick = (e: PointerEvent<HTMLCanvasElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const row = nearest(spots.current.length, (i) => spots.current[i]!, e.clientX - box.left, e.clientY - box.top);
    onPick(row === undefined ? undefined : spots.current[row]!.id);
  };

  return (
    <figure className="card airspace">
      <canvas
        ref={canvasRef}
        role="img"
        aria-label="Map of the planes in the air, with north at the top. Find a plane, in the strip at the top, picks one by name."
        onPointerUp={pick}
      />
      <figcaption>Airspace</figcaption>
    </figure>
  );
}

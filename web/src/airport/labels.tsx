// The labels over the scene: closed runways, emergencies and the names of
// places. React writes their words, and the frame loop moves them.
import type { Ref } from "react";
import type { Aircraft, PlainAirfield, PlainName } from "../live";
import { Emergency } from "../wasm/airport_play_wasm.js";

export interface Label {
  key: string;
  text: string;
  tone: "closed" | "inspected" | "mayday" | "pan-pan";
  /** What it belongs to: a runway's place in the layout, or an aircraft. */
  runway?: number;
  aircraft?: number;
}

/** The labels the scene needs now, in the session's own words. */
export function labelsFor(airfield: PlainAirfield, roster: ReadonlyMap<number, Aircraft>): Label[] {
  const labels: Label[] = [];
  airfield.runways.forEach((r, runway) => {
    if (r.notice === "") return;
    labels.push({ key: r.name, text: r.notice, tone: r.closedUntilS === undefined ? "inspected" : "closed", runway });
  });
  for (const [aircraft, a] of roster) {
    if (a.notice === "") continue;
    const tone = a.emergency === Emergency.Mayday ? "mayday" : "pan-pan";
    labels.push({ key: String(aircraft), text: a.notice, tone, aircraft });
  }
  return labels;
}

/** The labels as elements, in order. */
export function Labels({ labels, ref }: { labels: Label[]; ref: Ref<HTMLDivElement> }) {
  return (
    <div className="labels" ref={ref}>
      {labels.map((l) => (
        <span key={l.key} className={`label ${l.tone}`}>
          {l.text}
        </span>
      ))}
    </div>
  );
}

/** The names of places round the airport, in order; those too far away to see have an arrow towards them. */
export function Places({ names, ref }: { names: PlainName[]; ref: Ref<HTMLDivElement> }) {
  return (
    <div className="labels" aria-hidden="true" ref={ref}>
      {names.map((n, i) => (
        <span key={i} className="place">
          {n.text}
          {n.bearingDeg !== undefined && (
            <svg viewBox="0 0 12 12" width="12" height="12">
              <path d="M6 11V2M2.5 5.5L6 1.5l3.5 4" fill="none" stroke="currentColor" strokeWidth="1.4" />
            </svg>
          )}
        </span>
      ))}
    </div>
  );
}

/** Whether boxes `a` and `b` touch. */
export function overlaps(a: DOMRectReadOnly, b: DOMRectReadOnly): boolean {
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

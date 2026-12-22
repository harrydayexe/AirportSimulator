// The labels over the scene: closed runways and emergencies. React writes
// their words a few times a second, and the frame loop moves them.
import type { Ref } from "react";
import type { Aircraft, PlainAirfield } from "../live";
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

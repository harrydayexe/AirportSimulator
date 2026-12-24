import { DisruptionKind, timeAt } from "../wasm/airport_play_wasm.js";
import type { PlainDisruption } from "../live";

/** How many rows show, unless more disruptions than this last. */
const ROWS = 6;

/** Each kind's icon, drawn in a box of 16 by 16. */
const ICONS: Record<DisruptionKind, string> = {
  [DisruptionKind.RunwayClosed]: "M6 1L3 15M10 1l3 14M4.5 5l7 6M11.5 5l-7 6",
  [DisruptionKind.GroundStop]: "M5.5 1.5h5l4 4v5l-4 4h-5l-4-4v-5zM5 8h6",
  [DisruptionKind.Thunderstorm]: "M4 9a3 3 0 0 1 .3-6 4 4 0 0 1 7.5 1A2.6 2.6 0 0 1 12 9M8.5 7L6 11h4l-2.5 4",
  [DisruptionKind.Fog]: "M2 4h9M5 7h9M2 10h10M4 13h8",
  [DisruptionKind.WindShift]: "M2 6h7.5a2 2 0 1 0-2-2M2 9h10.5a2 2 0 1 1-2 2M2 12h5",
  [DisruptionKind.Mayday]: "M8 1.5L15 14H1zM8 6v4M8 12v.5",
  [DisruptionKind.PanPan]: "M8 1.5a6.5 6.5 0 1 1 0 13 6.5 6.5 0 1 1 0-13M8 4.5v4.5M8 11v.5",
};

/** What disrupts the airport now, then the latest that has ended. */
export function DisruptionList({
  disruptions,
  highlighted,
  onHighlight,
}: {
  disruptions: PlainDisruption[];
  highlighted: number | undefined;
  onHighlight: (number: number | undefined) => void;
}) {
  const lasting = disruptions.filter((d) => d.endedS === undefined).length;
  const shown = disruptions.slice(0, Math.max(ROWS, lasting));
  return (
    <section className="disruption-list" aria-label="Disruptions">
      <strong>Disruptions</strong>
      {shown.length === 0 && <p className="sub">None yet.</p>}
      <ul>
        {shown.map((d) => (
          <li
            key={d.number}
            className={[d.endedS === undefined && "lasting", d.number === highlighted && "highlighted"]
              .filter(Boolean)
              .join(" ")}
            tabIndex={0}
            onPointerEnter={() => onHighlight(d.number)}
            onPointerLeave={() => onHighlight(undefined)}
            onFocus={() => onHighlight(d.number)}
            onBlur={() => onHighlight(undefined)}
          >
            <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true">
              <path d={ICONS[d.kind]} />
            </svg>
            <span className="what">
              <strong>{d.text}</strong>
              <span className="sub">{d.detail}</span>
            </span>
            <span className="mono">{timeAt(d.atS)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

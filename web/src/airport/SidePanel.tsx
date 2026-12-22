import type { PlainHistory } from "../live";
import { EventLog, StatsList } from "../parts";
import { RecoveryChart } from "../RecoveryChart";
import type { Panel } from "../useSession";

/** Six hours of the history's samples. */
const SAMPLES = 72;

/** How the airport is doing: the chart, the stats, the planes and the log. */
export function SidePanel({
  panel,
  history,
  selected,
  onSelect,
}: {
  panel: Panel;
  history: PlainHistory | undefined;
  selected: number | undefined;
  onSelect: (id: number | undefined) => void;
}) {
  const aircraft = panel.aircraft.toSorted((a, b) => a[1].localeCompare(b[1]));
  return (
    <aside className="card side-panel" aria-label="How the airport is doing">
      <RecoveryChart history={history} samples={SAMPLES} />
      <StatsList stats={panel.stats} />
      <label className="find">
        Find a plane
        <select
          value={selected ?? ""}
          onChange={(e) => onSelect(e.target.value === "" ? undefined : Number(e.target.value))}
        >
          <option value="">none</option>
          {aircraft.map(([id, flight]) => (
            <option key={id} value={id}>
              {flight}
            </option>
          ))}
        </select>
      </label>
      <EventLog events={panel.events} />
    </aside>
  );
}

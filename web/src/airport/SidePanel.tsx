import { useState } from "react";
import type { PlainHistory } from "../live";
import { StatsList } from "../parts";
import { RecoveryChart } from "../RecoveryChart";
import type { Panel } from "../useSession";
import { DisruptionList } from "./DisruptionList";

/** Six hours of the history's samples. */
const SAMPLES = 72;

/** How the airport is doing: the stats, the charts and what disrupts it. */
export function SidePanel({ panel, history }: { panel: Panel; history: PlainHistory | undefined }) {
  const [highlighted, setHighlighted] = useState<number | undefined>();
  return (
    <aside className="card side-panel" aria-label="How the airport is doing">
      <StatsList stats={panel.stats} />
      <RecoveryChart
        history={history}
        disruptions={panel.disruptions}
        highlighted={highlighted}
        samples={SAMPLES}
      />
      <DisruptionList disruptions={panel.disruptions} highlighted={highlighted} onHighlight={setHighlighted} />
    </aside>
  );
}

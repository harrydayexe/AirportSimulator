import { useState } from "react";
import type { PlainHistory } from "../live";
import { StatsList } from "../parts";
import { RecoveryChart } from "../RecoveryChart";
import type { Panel } from "../useSession";
import { DisruptionList } from "./DisruptionList";

/** Six hours of the history's samples. */
const SAMPLES = 72;

/** How many disruptions are listed, unless more than this last. */
const ROWS = 6;

/** How the airport is doing: the stats, the charts and what disrupts it. */
export function SidePanel({ panel, history }: { panel: Panel; history: PlainHistory | undefined }) {
  const [pointed, setPointed] = useState<number | undefined>();
  const [focused, setFocused] = useState<number | undefined>();
  const lasting = panel.disruptions.filter((d) => d.endedS === undefined).length;
  const shown = panel.disruptions.slice(0, Math.max(ROWS, lasting));
  const listed = (number: number | undefined) => shown.find((d) => d.number === number)?.number;
  const highlighted = listed(pointed) ?? listed(focused);
  return (
    <aside className="card side-panel" aria-label="How the airport is doing">
      <StatsList stats={panel.stats} />
      <RecoveryChart
        history={history}
        disruptions={panel.disruptions}
        highlighted={highlighted}
        samples={SAMPLES}
      />
      <DisruptionList shown={shown} highlighted={highlighted} onPoint={setPointed} onFocus={setFocused} />
    </aside>
  );
}

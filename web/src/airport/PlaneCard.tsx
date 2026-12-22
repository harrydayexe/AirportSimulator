import type { Ref } from "react";
import { type CommandResult, Emergency, type Session } from "../wasm/airport_play_wasm.js";
import type { PlainCard } from "../live";

/** What is known about the selected plane, beside it. */
export function PlaneCard({
  ref,
  id,
  card,
  adrift,
  command,
  onClose,
}: {
  ref: Ref<HTMLDivElement>;
  id: number;
  card: PlainCard;
  /** Whether there is no scene to place it in. */
  adrift: boolean;
  command: (run: (session: Session) => CommandResult) => void;
  onClose: () => void;
}) {
  return (
    <div ref={ref} className={adrift ? "card plane-card adrift" : "card plane-card"} role="group" aria-label={`Flight ${card.flight}`}>
      <div className="plane-title">
        <strong>{card.flight}</strong>
        <span className="sub">{card.aircraft}</span>
        <button type="button" aria-label="Close" onClick={onClose}>
          ×
        </button>
      </div>
      <div>{card.doing}</div>
      <div className="sub">{card.delay}</div>
      {card.canDeclare && (
        <div className="buttons">
          {card.canPanPan && (
            <button type="button" onClick={() => command((s) => s.declareEmergency(id, Emergency.PanPan))}>
              Pan-pan
            </button>
          )}
          <button type="button" onClick={() => command((s) => s.declareEmergency(id, Emergency.Mayday))}>
            Mayday
          </button>
        </div>
      )}
    </div>
  );
}

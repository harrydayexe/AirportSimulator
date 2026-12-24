import { type CommandResult, Emergency, type Session } from "../wasm/airport_play_wasm.js";
import type { PlainCard } from "../live";

/** What is known about the selected plane, in a fixed place. */
export function PlaneCard({
  id,
  card,
  command,
  onClose,
}: {
  id: number;
  card: PlainCard;
  command: (run: (session: Session) => CommandResult) => void;
  onClose: () => void;
}) {
  return (
    <div className="card plane-card" role="group" aria-label={`Flight ${card.flight}`}>
      <div className="plane-title">
        <strong>{card.flight}</strong>
        <span className="sub">{card.aircraft}</span>
        <button type="button" aria-label="Close" onClick={onClose}>
          ×
        </button>
      </div>
      <div>{card.doing}</div>
      <div className="sub">{card.delay}</div>
      {card.place && <div>{card.place}</div>}
      {card.onward && <div>{card.onward}</div>}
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

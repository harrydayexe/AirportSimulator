import { type CommandResult, Reason, type Session, StopScope, SurpriseKind, timeAt } from "../wasm/airport_play_wasm.js";
import type { PlainAirfield } from "../live";
import { Popover } from "./Popover";

const CLOSURES = [15, 30, 60];

/** Buttons that start disruptions, and end those that a person can end. */
export function DisruptionBar({
  airfield,
  open,
  message,
  command,
  onMayday,
}: {
  airfield: PlainAirfield | undefined;
  /** Whether the buttons show. A refusal shows either way. */
  open: boolean;
  /** Why the last command was refused, for as long as it shows. */
  message: string | undefined;
  command: (run: (session: Session) => CommandResult) => void;
  onMayday: () => void;
}) {
  const runways = airfield?.runways ?? [];
  const closed = runways.filter((r) => r.closedUntilS !== undefined);
  const stopped = airfield?.groundStops.some((s) => s.reason === Reason.Other) ?? false;
  const storm = airfield?.stormUntilS;
  const fog = airfield?.fogUntilS;
  const trigger = (kind: SurpriseKind) => command((s) => s.trigger(kind));

  return (
    <div className="disruptions">
      <p className="refusal" role="status">
        {message}
      </p>
      <div className="card bar" hidden={!open} role="group" aria-label="Disruptions">
        {closed.length < runways.length && (
          <Popover side="above" label="Close a runway">
            {(close) => (
              <ul className="closures">
                {runways
                  .filter((r) => r.closedUntilS === undefined)
                  .map((r) => (
                    <li key={r.name} role="group" aria-label={r.label}>
                      <strong>{r.label}</strong>
                      {CLOSURES.map((minutes) => (
                        <button
                          key={minutes}
                          type="button"
                          onClick={() => {
                            command((s) => s.closeRunway(r.name, minutes));
                            close();
                          }}
                        >
                          {minutes} min
                        </button>
                      ))}
                    </li>
                  ))}
              </ul>
            )}
          </Popover>
        )}
        {closed.map((r) =>
          r.canReopen ? (
            <button key={r.name} type="button" onClick={() => command((s) => s.openRunway(r.name))}>
              Reopen {r.name}
            </button>
          ) : (
            <span key={r.name} className="shut">
              {r.notice}
            </span>
          ),
        )}
        <button
          type="button"
          aria-pressed={stopped}
          onClick={() => command((s) => (stopped ? s.liftGroundStop() : s.groundStop(StopScope.All)))}
        >
          Ground stop
        </button>
        <button type="button" aria-pressed={storm !== undefined} onClick={() => trigger(SurpriseKind.Thunderstorm)}>
          Thunderstorm
          <Until atS={storm} />
        </button>
        <button type="button" aria-pressed={fog !== undefined} onClick={() => trigger(SurpriseKind.Fog)}>
          Fog
          <Until atS={fog} />
        </button>
        <button type="button" onClick={() => trigger(SurpriseKind.WindShift)}>
          Wind shift
        </button>
        <button type="button" onClick={onMayday}>
          Mayday
        </button>
      </div>
    </div>
  );
}

/** When something ends, if it is happening. */
function Until({ atS }: { atS: number | undefined }) {
  return atS === undefined ? null : <span className="until">until {timeAt(atS)}</span>;
}

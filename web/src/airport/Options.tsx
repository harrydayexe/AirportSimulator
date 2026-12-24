import { useState } from "react";
import { type CommandResult, type Session, SurpriseLevel, TrafficLevel, trafficWords } from "../wasm/airport_play_wasm.js";
import { type PlainAirfield, type PlainLayout, withDesign } from "../live";
import { EnumSelect } from "../parts";
import { parseSeed } from "../sim";
import type { Airport, Start } from "../useSession";

/** How busy `airport` is at `level`, in words. */
const trafficAt = (airport: Airport, level: TrafficLevel): string =>
  typeof airport === "string"
    ? withDesign(airport, (design) => design.trafficWords(level))
    : trafficWords(airport, level);

/** What a person changes now and then: surprises, gates and the seed. */
export function Options({
  stopped,
  layout,
  airfield,
  start,
  level,
  command,
  onStart,
}: {
  /** Whether the simulation has stopped, so that no session can start. */
  stopped: boolean;
  layout: PlainLayout;
  airfield: PlainAirfield;
  /** What a new session starts from. */
  start: Start;
  /** How often surprises come now. */
  level: SurpriseLevel;
  command: (run: (session: Session) => CommandResult) => void;
  onStart: (start: Start) => void;
}) {
  const [seedText, setSeedText] = useState(String(start.seed));
  const [traffic, setTraffic] = useState<number>(start.traffic);
  const [surprises, setSurprises] = useState<number>(level);
  const seed = parseSeed(seedText);

  return (
    <div className="options">
      <EnumSelect
        label="Surprises"
        e={SurpriseLevel}
        value={surprises}
        onChange={(level) => {
          setSurprises(level);
          command((s) => s.setSurprises(level));
        }}
      />
      {layout.terminals.map((t, i) => (
        <label key={t.name}>
          Gates open, {t.name}
          <select
            value={airfield.gates[i]?.open ?? 0}
            onChange={(e) => command((s) => s.setGates(t.name, Number(e.target.value)))}
          >
            {t.stands.map((_, gate) => (
              <option key={gate}>{gate + 1}</option>
            ))}
          </select>
        </label>
      ))}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (seed !== undefined) onStart({ ...start, seed, traffic, surprises });
        }}
      >
        <EnumSelect
          label="Traffic"
          e={TrafficLevel}
          value={traffic}
          words={(level) => trafficAt(start.airport, level)}
          onChange={setTraffic}
        />
        <label>
          Seed
          <input
            type="text"
            inputMode="numeric"
            pattern="\d{1,20}"
            required
            aria-invalid={seed === undefined}
            value={seedText}
            onChange={(e) => setSeedText(e.target.value.trim())}
          />
        </label>
        <button type="submit" disabled={seed === undefined || stopped}>
          New session
        </button>
      </form>
    </div>
  );
}

import { useState } from "react";
import { type CommandResult, type Session, SurpriseLevel, TrafficLevel } from "../wasm/airport_play_wasm.js";
import type { PlainAirfield, PlainLayout } from "../live";
import { EnumSelect } from "../parts";
import { parseSeed } from "../sim";
import type { SessionHandle, Start } from "../useSession";

/** What a person changes now and then: surprises, gates, the seed and records. */
export function Options({
  session,
  layout,
  airfield,
  start,
  level,
  command,
  onStart,
}: {
  session: SessionHandle;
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
          Gates open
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
        <EnumSelect label="Traffic" e={TrafficLevel} value={traffic} onChange={setTraffic} />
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
        <button type="submit" disabled={seed === undefined || session.stopped !== undefined}>
          New session
        </button>
      </form>
      <button type="button" disabled={session.stopped !== undefined} onClick={session.exportRecord}>
        Export record
      </button>
      <label>
        Import record
        <input
          type="file"
          disabled={session.stopped !== undefined}
          accept="application/json,.json"
          onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) void session.importRecord(file);
            e.target.value = "";
          }}
        />
      </label>
    </div>
  );
}

// The page where people design an airport.
import type { PlainDesign } from "../live";
import { designAddress } from "../pages";
import type { Chosen } from "./AirportPicker";
import { PageMenu } from "./PageMenu";

/** What an address asks for of a design. */
export interface Asked {
  /** The design it has, or else the one the page opens on. */
  design: PlainDesign | undefined;
  /** Whether to play it, not to draw it. */
  playing: boolean;
  /** Why it isn't the one asked for, if it isn't. */
  reason: string | undefined;
}

/** The page where people design an airport. */
export function DrawPage({
  asked,
  showing,
  opening,
  problem,
}: {
  asked: Asked | undefined;
  showing: boolean;
  /** The airport to play, until its first frame. */
  opening: Chosen | undefined;
  /** Why no airport can open, if none can. */
  problem: string | undefined;
}) {
  return (
    <div className="airport picker" hidden={!showing}>
      <div className="picker-page">
        <header>
          <PageMenu />
          <h1>Design an airport</h1>
        </header>
        {problem && (
          <p className="card notice" role="alert">
            {problem}
          </p>
        )}
        {asked?.reason && <p role="status">{asked.reason}</p>}
        {asked?.design && (
          <p>
            {asked.design.words}. <a href={designAddress(asked.design.code)}>Open airport</a>
          </p>
        )}
        {opening && <p role="status">Opening {opening.name}…</p>}
      </div>
    </div>
  );
}

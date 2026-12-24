import { type ReactNode, useEffect, useRef, useState } from "react";
import { type PlainAirportCard, copyLayoutOf, readDesign } from "../live";
import { addressOf, drawingAddress } from "../pages";
import type { Airport } from "../useSession";
import { Attribution, PageMenu } from "./PageMenu";
import { Previewer } from "./previews";

/** An airport to play. */
export interface Chosen {
  airport: Airport;
  name: string;
  /** What a page says while it opens. */
  opening: string;
}

/** What the card for an airport of one's own goes by, and the design in its picture. */
const CUSTOM = "custom";
const PICTURED = "large-wide/0.1710.3000/0.670.3000/0.-670.3000";

/** What the card of `airport` goes by. */
const cardOf = (airport: Airport): Airport => (typeof airport === "string" ? CUSTOM : airport);

/** The airports to choose from, each a link to its own address, after one to design. */
export function AirportPicker({
  cards,
  design,
  showing,
  opening,
  last,
  problem,
}: {
  cards: PlainAirportCard[];
  /** The code of the last design drawn, to go on with. */
  design: string | undefined;
  showing: boolean;
  /** The airport chosen, until its first frame. */
  opening: Chosen | undefined;
  /** The airport last left, to go on from with the keyboard. */
  last: Airport | undefined;
  /** Why there is nothing to choose from, if there isn't. */
  problem: string | undefined;
}) {
  const links = useRef(new Map<Airport, HTMLAnchorElement>());
  const pictures = useRef(new Map<Airport, HTMLCanvasElement>());
  const [drawn, setDrawn] = useState<ReadonlySet<Airport>>(new Set());
  const drawnRef = useRef(new Set<Airport>());

  const busy = opening !== undefined;
  useEffect(() => {
    if (!showing || busy) return;
    const all: Airport[] = cards.length ? [CUSTOM, ...cards.map((c) => c.preset)] : [];
    const waiting = all.filter((a) => !drawnRef.current.has(a));
    if (waiting.length === 0) return;
    const previewer = new Previewer();
    let request = 0;
    const next = () => {
      const airport = waiting.shift();
      const canvas = airport === undefined ? undefined : pictures.current.get(airport);
      if (airport === undefined || !canvas) return;
      previewer.draw(typeof airport === "string" ? readDesign(PICTURED).layout : copyLayoutOf(airport), canvas);
      drawnRef.current.add(airport);
      setDrawn(new Set(drawnRef.current));
      request = requestAnimationFrame(next);
    };
    request = requestAnimationFrame(next);
    return () => {
      cancelAnimationFrame(request);
      previewer.dispose();
    };
  }, [cards, showing, busy]);

  useEffect(() => {
    if (showing && !busy && last !== undefined) links.current.get(cardOf(last))?.focus();
  }, [showing, busy, last]);

  /** A card that links to `href`, with a picture of `airport` over its `facts`. */
  const card = (airport: Airport, href: string, facts: ReactNode) => (
    <li key={airport}>
      <a
        className="card"
        href={href}
        ref={(link) => {
          if (link) links.current.set(airport, link);
        }}
      >
        <span className="picture" aria-hidden="true">
          <canvas
            className={drawn.has(airport) ? "drawn" : ""}
            ref={(canvas) => {
              if (canvas) pictures.current.set(airport, canvas);
            }}
          />
          {opening && cardOf(opening.airport) === airport && <span className="opening">{opening.opening}</span>}
        </span>
        <span className="facts">{facts}</span>
      </a>
    </li>
  );

  return (
    <div className="airport picker" hidden={!showing}>
      <div className="picker-page">
        <header>
          <PageMenu />
          <div>
            <h1>Choose an airport</h1>
            <p className="sub">
              Real runways, usual winds and a normal day's traffic, or an airport of your own.
            </p>
          </div>
        </header>
        {problem && (
          <p className="card notice" role="alert">
            {problem}
          </p>
        )}
        <ul className="airports">
          {cards.length > 0 &&
            card(
              CUSTOM,
              drawingAddress(design),
              <>
                <strong>Custom</strong>
                <span className="sub">Your own airport</span>
                <span className="sub">Choose a terminal and draw the runways</span>
              </>,
            )}
          {cards.map((c) =>
            card(
              c.preset,
              addressOf(c.code),
              <>
                <span className="both">
                  <strong>{c.name}</strong> <span className="code">{c.code}</span>
                </span>
                <span className="sub">{c.place}</span>
                <span className="both small">
                  <span>{c.flights}</span> <span>{c.runways}</span>
                </span>
                <span className="share" aria-hidden="true">
                  <span style={{ width: `${c.sharePercent}%` }} />
                </span>
                <span className="sub">{c.note}</span>
              </>,
            ),
          )}
        </ul>
        <p className="visually-hidden" role="status">
          {opening?.opening}
        </p>
        <Attribution />
      </div>
    </div>
  );
}

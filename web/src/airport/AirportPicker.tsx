import { useEffect, useRef, useState } from "react";
import { type PlainAirportCard, copyLayoutOf } from "../live";
import { addressOf } from "../pages";
import type { Airport } from "../useSession";
import { Attribution, PageMenu } from "./PageMenu";
import { Previewer } from "./previews";

/** An airport to play, and its name. */
export interface Chosen {
  airport: Airport;
  name: string;
}

/** The airports to choose from, each a link to its own address. */
export function AirportPicker({
  cards,
  showing,
  opening,
  last,
  problem,
}: {
  cards: PlainAirportCard[];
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
    const waiting = cards.map((c) => c.preset).filter((p) => !drawnRef.current.has(p));
    if (waiting.length === 0) return;
    const previewer = new Previewer();
    let request = 0;
    const next = () => {
      const preset = waiting.shift();
      const canvas = preset === undefined ? undefined : pictures.current.get(preset);
      if (preset === undefined || !canvas) return;
      previewer.draw(copyLayoutOf(preset), canvas);
      drawnRef.current.add(preset);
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
    if (showing && !busy && last !== undefined) links.current.get(last)?.focus();
  }, [showing, busy, last]);

  return (
    <div className="airport picker" hidden={!showing}>
      <div className="picker-page">
        <header>
          <PageMenu />
          <div>
            <h1>Choose an airport</h1>
            <p className="sub">Real runways, usual winds and a normal day's traffic.</p>
          </div>
        </header>
        {problem && (
          <p className="card notice" role="alert">
            {problem}
          </p>
        )}
        <ul className="airports">
          {cards.map((card) => (
            <li key={card.preset}>
              <a
                className="card"
                href={addressOf(card.code)}
                ref={(link) => {
                  if (link) links.current.set(card.preset, link);
                }}
              >
                <span className="picture" aria-hidden="true">
                  <canvas
                    className={drawn.has(card.preset) ? "drawn" : ""}
                    ref={(canvas) => {
                      if (canvas) pictures.current.set(card.preset, canvas);
                    }}
                  />
                  {opening?.airport === card.preset && <span className="opening">Opening {card.name}…</span>}
                </span>
                <span className="facts">
                  <span className="both">
                    <strong>{card.name}</strong> <span className="code">{card.code}</span>
                  </span>
                  <span className="sub">{card.place}</span>
                  <span className="both small">
                    <span>{card.flights}</span> <span>{card.runways}</span>
                  </span>
                  <span className="share" aria-hidden="true">
                    <span style={{ width: `${card.sharePercent}%` }} />
                  </span>
                  <span className="sub">{card.note}</span>
                </span>
              </a>
            </li>
          ))}
        </ul>
        <p className="visually-hidden" role="status">
          {opening && `Opening ${opening.name}…`}
        </p>
        <Attribution />
      </div>
    </div>
  );
}

// The page where people design an airport. Every rule of what can be drawn,
// and everything worked out from it, is Rust's: the page only says what the
// person did, and shows the design that comes back or why there is none.
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { type PlainDesign, changeDesign, furthestOut, takenBands } from "../live";
import { designAddress, drawingAddress } from "../pages";
import { type Design, TerminalPlan } from "../wasm/airport_play_wasm.js";
import type { Chosen } from "./AirportPicker";
import { DrawPlan, type PlanActions } from "./DrawPlan";
import { PageMenu } from "./PageMenu";
import { type Grip, PLAN, inMetres, numberAfter } from "./plan";

/** What an address asks for of a design. */
export interface Asked {
  /** The design it has, or else the one the page opens on. */
  design: PlainDesign | undefined;
  /** Whether to play it, not to draw it. */
  playing: boolean;
  /** Why it isn't the one asked for, if it isn't. */
  reason: string | undefined;
}

/** Each size of terminal, with long piers and with more, shorter ones. */
const TERMINALS: [string, [TerminalPlan, TerminalPlan]][] = [
  ["Small", [TerminalPlan.SmallLong, TerminalPlan.SmallWide]],
  ["Medium", [TerminalPlan.MediumLong, TerminalPlan.MediumWide]],
  ["Large", [TerminalPlan.LargeLong, TerminalPlan.LargeWide]],
];
const SHAPES = ["Long piers", "Wide"];

/** Where Add a runway draws one, before it moves to the nearest free place. */
const NEW_RUNWAY = [-15_000, 0, 15_000, 0] as const;

/** Further out than the plan shows, whatever its shape. */
const FAR_DM = 10 * PLAN.height;

/** How long a design stays as it is before its address is written: browsers limit how often one may be. */
const WRITE_MS = 300;

/** A drag that is under way. */
interface Drag {
  grip: Grip;
  /** The design there was before it, which each step of the drag changes. */
  from: PlainDesign;
  selected: number | undefined;
}

/** Changes `design` so that what `grip` holds is at `to`. */
const put = (design: Design, grip: Grip, [x, y]: [number, number]): Design => {
  if (grip.does === "draw") return design.drawn(...grip.from, x, y);
  if (grip.does === "move") return design.moved(grip.runway, x, y);
  return design.stretched(grip.runway, grip.eastern, x, y);
};

/** The page where people design an airport. */
export function DrawPage({
  asked,
  showing,
  opening,
  problem,
  onDesign,
  onPanic,
}: {
  /** What the address asks for: another object each time that it changes, but not when this page writes it. */
  asked: Asked | undefined;
  showing: boolean;
  /** The airport to play, until its first frame. */
  opening: Chosen | undefined;
  /** Why no airport can open, if none can. */
  problem: string | undefined;
  /** Hears the code of the design whenever it has changed. */
  onDesign: (code: string) => void;
  /** Hears why the simulator can't be used again. */
  onPanic: (e: unknown) => void;
}) {
  const [design, setDesign] = useState<PlainDesign | undefined>();
  const [selected, setSelected] = useState<number | undefined>();
  const [reason, setReason] = useState<string | undefined>();
  const [drag, setDrag] = useState<Drag | undefined>();
  const dragRef = useRef<Drag | undefined>(undefined);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const addRef = useRef<HTMLButtonElement>(null);
  /** The code of the design whose address this page is at. */
  const writtenRef = useRef<string | undefined>(undefined);
  const code = design?.code;
  const reasonId = useId();

  const setDragging = (to: Drag | undefined) => {
    dragRef.current = to;
    setDrag(to);
  };

  useEffect(() => {
    if (!asked?.design) return;
    setDragging(undefined);
    setReason(asked.reason);
    writtenRef.current = asked.design.code;
    if (asked.design.code === code) return;
    setDesign(asked.design);
    setSelected(undefined);
    // Only a new address replaces the page's own design.
  }, [asked]);

  useEffect(() => {
    if (showing) headingRef.current?.focus({ preventScroll: true });
  }, [showing]);

  const writeAddress = () => {
    if (code === undefined || code === writtenRef.current) return;
    writtenRef.current = code;
    window.history.replaceState(null, "", drawingAddress(code));
  };
  const writeRef = useRef(writeAddress);
  writeRef.current = writeAddress;

  useEffect(() => {
    if (!drag && code !== undefined) onDesign(code);
  }, [drag, code, onDesign]);

  useEffect(() => {
    if (!showing || drag) return;
    const timer = setTimeout(() => writeRef.current(), WRITE_MS);
    return () => clearTimeout(timer);
  }, [showing, drag, code]);

  /** Shows `from` after `change`, with the runway selected that it drew or changed, or says why it can't be. Returns whether it could. */
  const show = (
    from: PlainDesign,
    change: (d: Design) => Design,
    select: (to: PlainDesign) => number | undefined,
  ): boolean => {
    let next: PlainDesign | string;
    try {
      next = changeDesign(from.code, change);
    } catch (e: unknown) {
      onPanic(e);
      return false;
    }
    if (typeof next === "string") {
      setReason(next);
      return false;
    }
    setReason(undefined);
    setDesign(next);
    setSelected(select(next));
    return true;
  };

  /** Puts what `grip` holds in `from` at `to`. */
  const place = (from: PlainDesign, grip: Grip, to: [number, number]) => {
    const runway = grip.does === "draw" ? undefined : grip.runway;
    show(
      from,
      (d) => put(d, grip, to),
      (after) => numberAfter(from.runways, runway, after.runways),
    );
  };

  const actions: PlanActions = {
    onSelect: (runway) => {
      if (runway === undefined || runway !== selected) setReason(undefined);
      setSelected(runway);
    },
    onGrab: (grip) => {
      if (!design) return;
      setReason(undefined);
      setDragging({ grip, from: design, selected });
    },
    onDrag: (grip, to) => {
      if (dragRef.current) place(dragRef.current.from, grip, to);
    },
    onDrop: (kept) => {
      const dropped = dragRef.current;
      setDragging(undefined);
      if (kept || !dropped) return;
      setReason(undefined);
      setDesign(dropped.from);
      setSelected(dropped.selected);
    },
    onNudge: (grip, to) => {
      if (design) place(design, grip, to);
    },
    onRemove: (runway) => remove(runway),
  };

  /** Removes a runway, and selects the one next to it. Returns whether it could. */
  const remove = (runway: number): boolean => {
    if (!design) return false;
    return show(
      design,
      (d) => d.without(runway),
      (after) => Math.min(runway, after.runways.length - 1),
    );
  };

  const placing = drag !== undefined && drag.grip.does !== "stretch";
  const bandsOf = drag?.from.code ?? code;
  const moving = drag?.grip.does === "move" ? drag.grip.runway : undefined;
  const bands = useMemo((): [number, number][] => {
    if (bandsOf === undefined) return [];
    const edge = furthestOut();
    return [[-FAR_DM, -edge], ...takenBands(bandsOf, moving), [edge, FAR_DM]];
  }, [bandsOf, moving]);

  const size = TERMINALS.findIndex(([, plans]) => design && plans.includes(design.terminal));
  const shape = TERMINALS[size]?.[1].indexOf(design!.terminal) ?? 0;
  const build = (plan: TerminalPlan) => {
    if (!design || plan === design.terminal) return;
    show(
      design,
      (d) => d.withTerminal(plan),
      () => selected,
    );
  };

  return (
    <div
      className="airport picker"
      hidden={!showing}
      onClickCapture={(e) => {
        if ((e.target as Element).closest("a")) writeAddress();
      }}
    >
      <div className="drawing">
        <header>
          <PageMenu />
          <div>
            <h1 ref={headingRef} tabIndex={-1} aria-describedby={reason && reasonId}>
              Design an airport
            </h1>
            <p className="sub">Choose a terminal, then draw runways round it.</p>
          </div>
          <a className="back" href="#airport">
            All airports
          </a>
        </header>
        {problem && (
          <p className="card notice" role="alert">
            {problem}
          </p>
        )}
        {design && (
          <div className="drawing-board" inert={opening !== undefined}>
            <div className="card plan-holder">
              <DrawPlan
                design={design}
                selected={selected}
                bands={bands}
                dragging={drag !== undefined}
                placing={placing}
                actions={actions}
              />
              <p id={reasonId} className="refusal" role="status">
                {reason}
              </p>
              {opening && <span className="opening">{opening.opening}</span>}
            </div>
            <div className="card drawing-panel">
              <section>
                <h2>Terminal</h2>
                <div className="buttons" role="group" aria-label="Size of the terminal">
                  {TERMINALS.map(([name, plans], i) => (
                    <button key={name} type="button" aria-pressed={i === size} onClick={() => build(plans[shape]!)}>
                      {name}
                    </button>
                  ))}
                </div>
                <div className="buttons" role="group" aria-label="Shape of the terminal">
                  {SHAPES.map((name, i) => (
                    <button
                      key={name}
                      type="button"
                      aria-pressed={i === shape}
                      onClick={() => build(TERMINALS[size]![1][i]!)}
                    >
                      {name}
                    </button>
                  ))}
                </div>
              </section>
              <section>
                <h2>Runways</h2>
                <ul>
                  {design.runways.map(({ lengthM }, i) => {
                    const { name } = design.layout.runways[i]!;
                    return (
                      <li key={i} className={selected === i ? "selected" : undefined}>
                        <strong>{name}</strong>
                        <span>{inMetres(lengthM)}</span>
                        <button
                          type="button"
                          aria-label={`Remove runway ${name}`}
                          title="Remove"
                          disabled={design.runways.length === 1}
                          onClick={() => {
                            remove(i);
                            addRef.current?.focus();
                          }}
                        >
                          ×
                        </button>
                      </li>
                    );
                  })}
                </ul>
                <button
                  ref={addRef}
                  type="button"
                  onClick={() =>
                    show(
                      design,
                      (d) => d.drawn(...NEW_RUNWAY),
                      (after) => numberAfter(design.runways, undefined, after.runways),
                    )
                  }
                >
                  Add a runway
                </button>
              </section>
              <section className="comes-to">
                <strong>{design.words}</strong>
                <span>{design.planesWords}</span>
                <span>{design.trafficWords}</span>
                <span className="sub">Traffic depends on the terminal, so more runways cope better.</span>
              </section>
              <a className="open" href={designAddress(design.code)}>
                Open airport
              </a>
            </div>
          </div>
        )}
        <p className="visually-hidden" role="status">
          {opening?.opening}
        </p>
      </div>
    </div>
  );
}

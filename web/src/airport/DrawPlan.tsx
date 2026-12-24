// The drawing page's plan of a design: a flat picture with north at the top,
// whose runways a pointer or the keyboard draws, moves, stretches and removes.
import { type KeyboardEvent, type PointerEvent, memo, useEffect, useId, useRef, useState } from "react";
import type { PlainDesign, PlainLayout, Spot } from "../live";
import { ROOFS, RUNWAY, TARMAC, WALLS } from "./colours";
import { type Grip, PLAN, dmPerPixel, endOf, heldAt, inMetres, toPlace } from "./plan";

/** A press that moves less than this is a click. */
const CLICK_PIXELS = 5;
const ALONG_STEP_DM = 500;
const OUT_STEP_DM = 100;
const STRETCH_STEP_DM = 1_000;

/** Far enough either side for the bands to fill a box of any shape. */
const FAR_DM = 10 * PLAN.width;

/** What the plan asks of the page. */
export interface PlanActions {
  /** Selects a runway, or none. */
  onSelect: (runway: number | undefined) => void;
  /** A drag of `grip` begins. */
  onGrab: (grip: Grip) => void;
  /** What the drag holds should be at `to`. */
  onDrag: (grip: Grip, to: Spot) => void;
  /** The drag ends, and what it made is kept or not. */
  onDrop: (kept: boolean) => void;
  /** Puts what `grip` holds at `to` at once. */
  onNudge: (grip: Grip, to: Spot) => void;
  /** Removes a runway, and returns whether it could. */
  onRemove: (runway: number) => boolean;
}

/** A pointer that is down on the plan. */
interface Press {
  pointer: number;
  x: number;
  y: number;
  grip: Grip;
  /** From the pointer to the middle of what it holds. */
  offset: Spot;
  dragging: boolean;
  to: Spot;
  request: number | undefined;
}

export function DrawPlan({
  design,
  selected,
  bands,
  dragging,
  placing,
  actions,
}: {
  design: PlainDesign;
  selected: number | undefined;
  /** The south and north edge of each band where no runway may go. */
  bands: [number, number][];
  dragging: boolean;
  /** Whether the drag is finding a place for a runway, which the bands matter to. */
  placing: boolean;
  actions: PlanActions;
}) {
  const svgRef = useRef<SVGSVGElement>(null);
  const pressRef = useRef<Press | undefined>(undefined);
  const runwaysRef = useRef<(SVGGElement | null)[]>([]);
  /** Whether the selected runway takes the focus once it is drawn. */
  const focusRef = useRef(false);
  const actionsRef = useRef(actions);
  actionsRef.current = actions;
  const [dm, setDm] = useState(dmPerPixel({ width: 1_000, height: 675 }));
  const id = useId();
  const { layout, runways } = design;

  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return;
    const watcher = new ResizeObserver(() => {
      const { width, height } = svg.getBoundingClientRect();
      if (width > 0 && height > 0) setDm(dmPerPixel({ width, height }));
    });
    watcher.observe(svg);
    return () => watcher.disconnect();
  }, []);

  /** Lets go of the pointer, and returns what it was doing. */
  const letGo = (): Press | undefined => {
    const press = pressRef.current;
    pressRef.current = undefined;
    if (press?.request !== undefined) cancelAnimationFrame(press.request);
    return press;
  };

  const letGoRef = useRef(letGo);
  letGoRef.current = letGo;
  useEffect(() => () => void letGoRef.current(), []);

  useEffect(() => {
    if (!dragging) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      letGoRef.current();
      actionsRef.current.onDrop(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dragging]);

  useEffect(() => {
    if (dragging) return;
    const wanted = focusRef.current || svgRef.current?.contains(document.activeElement);
    focusRef.current = false;
    if (wanted && selected !== undefined) runwaysRef.current[selected]?.focus({ preventScroll: true });
  }, [dragging, selected, runways.length]);

  const down = (e: PointerEvent<SVGSVGElement>) => {
    if (!e.isPrimary || e.button !== 0 || pressRef.current) return;
    const at = toPlace(e.clientX, e.clientY, e.currentTarget.getBoundingClientRect());
    const grip = gripOf(e.target as Element, at);
    const held = heldAt(grip, runways);
    e.currentTarget.setPointerCapture(e.pointerId);
    pressRef.current = {
      pointer: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      grip,
      offset: [held[0] - at[0], held[1] - at[1]],
      dragging: false,
      to: held,
      request: undefined,
    };
  };

  const move = (e: PointerEvent<SVGSVGElement>) => {
    const press = pressRef.current;
    if (!press || press.pointer !== e.pointerId) return;
    if (!press.dragging) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < CLICK_PIXELS) return;
      press.dragging = true;
      actions.onGrab(press.grip);
    }
    const [x, y] = toPlace(e.clientX, e.clientY, e.currentTarget.getBoundingClientRect());
    press.to = [x + press.offset[0], y + press.offset[1]];
    press.request ??= requestAnimationFrame(() => {
      press.request = undefined;
      actionsRef.current.onDrag(press.grip, press.to);
    });
  };

  const up = (e: PointerEvent<SVGSVGElement>) => {
    if (pressRef.current?.pointer !== e.pointerId) return;
    move(e);
    const press = letGo()!;
    if (!press.dragging) {
      actions.onSelect(press.grip.does === "draw" ? undefined : press.grip.runway);
      return;
    }
    actionsRef.current.onDrag(press.grip, press.to);
    focusRef.current = true;
    actionsRef.current.onDrop(true);
  };

  const cancel = (e: PointerEvent<SVGSVGElement>) => {
    if (pressRef.current?.pointer !== e.pointerId) return;
    if (letGo()?.dragging) actionsRef.current.onDrop(false);
  };

  const steer = (e: KeyboardEvent, runway: number) => {
    if (dragging) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      actions.onSelect(runway);
      return;
    }
    if (e.key === "Delete" || e.key === "Backspace") {
      e.preventDefault();
      focusRef.current = actions.onRemove(runway);
      return;
    }
    const step = STEPS[e.key];
    if (!step || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    const [east, north] = step;
    if (e.shiftKey && east === 0) return;
    const grip: Grip = e.shiftKey ? { does: "stretch", runway, eastern: true } : { does: "move", runway };
    const [x, y] = heldAt(grip, runways);
    const along = e.shiftKey ? STRETCH_STEP_DM : ALONG_STEP_DM;
    actions.onNudge(grip, [x + east * along, y + north * OUT_STEP_DM]);
  };

  return (
    <svg
      ref={svgRef}
      className={placing ? "plan placing" : "plan"}
      viewBox={`${-PLAN.width / 2} ${-PLAN.height / 2} ${PLAN.width} ${PLAN.height}`}
      role="application"
      aria-label="Plan of the airport, with north at the top"
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={cancel}
    >
      <desc id={`${id}-keys`}>
        Arrow keys move a runway. Shift with left and right moves its eastern end. Delete removes it.
      </desc>
      <defs>
        <pattern
          id={`${id}-taken`}
          width={7 * dm}
          height={7 * dm}
          patternUnits="userSpaceOnUse"
          patternTransform="rotate(45)"
        >
          <line y2={7 * dm} strokeWidth={3 * dm} />
        </pattern>
      </defs>
      <g className="taken">
        {bands.map(([south, north]) => (
          <rect
            key={south}
            x={-FAR_DM}
            y={-north}
            width={2 * FAR_DM}
            height={north - south}
            fill={`url(#${id}-taken)`}
          />
        ))}
      </g>
      <Ground layout={layout} dm={dm} />
      {runways.map((runway, i) => {
        const [west, y] = endOf(runway, false);
        const [east] = endOf(runway, true);
        const { name, widthDm } = layout.runways[i]!;
        const line = { x1: west, x2: east, y1: -y, y2: -y };
        const width = Math.max(widthDm, 4 * dm);
        return (
          <g
            key={i}
            ref={(element) => {
              runwaysRef.current[i] = element;
            }}
            className={selected === i ? "runway selected" : "runway"}
            data-runway={i}
            tabIndex={0}
            role="button"
            aria-pressed={selected === i}
            aria-label={`Runway ${name}, ${inMetres(runway.lengthM)}`}
            aria-describedby={`${id}-keys`}
            onFocus={() => actions.onSelect(i)}
            onKeyDown={(e) => steer(e, i)}
          >
            <line className="ring" {...line} strokeWidth={width + 8 * dm} />
            <line {...line} stroke={RUNWAY} strokeWidth={width} />
            <line className="reach" {...line} strokeWidth={Math.max(widthDm, 28 * dm)} />
            {[west, east].map((x) => (
              <g key={x === east ? "east" : "west"} className="handle" data-end={x === east ? "east" : "west"}>
                <circle cx={x} cy={-y} r={6 * dm} strokeWidth={2.5 * dm} />
                <circle className="reach" cx={x} cy={-y} r={15 * dm} />
              </g>
            ))}
          </g>
        );
      })}
      <g className="names" aria-hidden="true" fontSize={12 * dm} strokeWidth={4 * dm}>
        {runways.map(({ alongM, outM, lengthM }, i) => (
          <text key={i} x={alongM * 10} y={-outM * 10 + (isNameAbove(outM * 10, dm) ? -13 : 22) * dm}>
            <tspan>{layout.runways[i]!.name}</tspan> {inMetres(lengthM)}
          </text>
        ))}
      </g>
    </svg>
  );
}

/** Which way each arrow key goes, east and north. */
const STEPS: Record<string, [number, number]> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, 1],
  ArrowDown: [0, -1],
};

/** Whether the name of a runway `y` north of the terminal goes above it: on its far side, if the plan has room there. */
function isNameAbove(y: number, dm: number): boolean {
  const hasRoom = Math.abs(y) + 28 * dm <= PLAN.height / 2;
  return y > 0 === hasRoom;
}

/** What a press on `element`, at the place `at`, takes hold of. */
function gripOf(element: Element, at: Spot): Grip {
  const number = element.closest<SVGElement>("[data-runway]")?.dataset.runway;
  if (number === undefined) return { does: "draw", from: at };
  const runway = Number(number);
  const end = element.closest<SVGElement>("[data-end]")?.dataset.end;
  return end === undefined ? { does: "move", runway } : { does: "stretch", runway, eastern: end === "east" };
}

/** A way through `spots`, as an SVG path. */
const through = (spots: Spot[]): string => `M${spots.map(([x, y]) => `${x} ${-y}`).join("L")}`;

/** The taxiways of `layout`, as an SVG path. */
function taxiways({ taxiPoints, taxiOffsets }: PlainLayout): string {
  const lines = Array.from(taxiOffsets.subarray(1), (end, i) => {
    const flat = taxiPoints.subarray(2 * taxiOffsets[i]!, 2 * end);
    return through(Array.from({ length: flat.length / 2 }, (_, p): Spot => [flat[2 * p]!, flat[2 * p + 1]!]));
  });
  return lines.join("");
}

/** Everything on the ground but the runways. */
const Ground = memo(function Ground({ layout, dm }: { layout: PlainLayout; dm: number }) {
  const stands = [...layout.terminals.flatMap((t) => t.stands), ...layout.remoteStands];
  return (
    <g className="ground">
      <path d={layout.aprons.map((apron) => `${through(apron)}Z`).join("")} fill={TARMAC} />
      <path d={taxiways(layout)} stroke={TARMAC} strokeWidth={Math.max(layout.taxiwayWidthDm, dm)} />
      <path
        d={layout.buildings.map((b) => `${through(b.corners)}Z`).join("")}
        fill={ROOFS}
        stroke={WALLS}
        strokeWidth={dm / 2}
      />
      <path className="stands" d={stands.map(({ x, y }) => `M${x} ${-y}h0`).join("")} stroke={WALLS} strokeWidth={260} />
    </g>
  );
});

// The drawing page's plan: where a decimetre of the airport is in pixels and
// the other way, and which runway stays selected when a change numbers them
// afresh.
import type { PlainDesignRunway, Spot } from "../live";

/** What the plan always shows round the middle of the terminal, in decimetres: 8,000 by 5,400 m. */
export const PLAN = { width: 80_000, height: 54_000 } as const;

/** Where the plan is on the page, in pixels. */
export interface PlanBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** How many decimetres a pixel of a plan of this size is: the plan keeps its shape, with grass where it doesn't fill the box. */
export const dmPerPixel = ({ width, height }: Pick<PlanBox, "width" | "height">): number =>
  Math.max(PLAN.width / width, PLAN.height / height);

/** The place on the airport, in decimetres, that is at a point of the page. */
export function toPlace(pageX: number, pageY: number, box: PlanBox): Spot {
  const dm = dmPerPixel(box);
  return [
    Math.round((pageX - box.left - box.width / 2) * dm),
    Math.round((box.top + box.height / 2 - pageY) * dm),
  ];
}

/** The point of the page where a place on the airport is. */
export function toPage([x, y]: Spot, box: PlanBox): { x: number; y: number } {
  const dm = dmPerPixel(box);
  return { x: box.left + box.width / 2 + x / dm, y: box.top + box.height / 2 - y / dm };
}

/** What a drag on the plan holds: a runway it draws from a place, or one it moves or stretches. */
export type Grip =
  | { does: "draw"; from: Spot }
  | { does: "move"; runway: number }
  | { does: "stretch"; runway: number; eastern: boolean };

const DM_PER_M = 10;

/** The middle of a runway. */
export const middleOf = ({ alongM, outM }: PlainDesignRunway): Spot => [alongM * DM_PER_M, outM * DM_PER_M];

/** The eastern end of a runway, or the western. */
export const endOf = ({ alongM, outM, lengthM }: PlainDesignRunway, eastern: boolean): Spot => [
  (alongM + (eastern ? lengthM : -lengthM) / 2) * DM_PER_M,
  outM * DM_PER_M,
];

/** The place of what `grip` holds before it is dragged. */
export function heldAt(grip: Grip, runways: readonly PlainDesignRunway[]): Spot {
  if (grip.does === "draw") return grip.from;
  const runway = runways[grip.runway]!;
  return grip.does === "move" ? middleOf(runway) : endOf(runway, grip.eastern);
}

const same = (a: PlainDesignRunway, b: PlainDesignRunway) =>
  a.alongM === b.alongM && a.outM === b.outM && a.lengthM === b.lengthM;

/**
 * The number in `after` of the runway that a change drew, or that it moved or
 * stretched from number `changed` of `before`: the one that isn't among the
 * others there were.
 */
export function numberAfter(
  before: readonly PlainDesignRunway[],
  changed: number | undefined,
  after: readonly PlainDesignRunway[],
): number | undefined {
  const others = before.filter((_, i) => i !== changed);
  const number = after.findIndex((runway) => !others.some((other) => same(runway, other)));
  return number < 0 ? undefined : number;
}

/** A length as the page writes it, such as 3,000 m. */
export const inMetres = (lengthM: number): string => `${lengthM.toLocaleString("en-GB")} m`;

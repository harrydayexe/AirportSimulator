// Shapes on and under the airport, built from the session's layout: flat
// patches of ground, painted markings, buildings and their shadows. Layout
// points are decimetres east and north; scene points are units of 10 m with
// east +x, up +y and north -z.
import { BufferAttribute, BufferGeometry, ShapeUtils, Vector2 } from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import type { PlainLayout, Spot } from "../live";
import { BuildingKind } from "../wasm/airport_play_wasm.js";

/** Decimetres in one unit. */
export const DM_PER_UNIT = 100;

/** The view bearing that has north at the top of its slant. */
const SQUARE_VIEW_DEG = 90;
/** How far a shadow falls for each unit of height, east and north, in that view. */
const SHADOW_FALL: Spot = [0.45, 0.3];

const TAXI_LINE_WIDTH_DM = 25;

/** `spot` turned about the origin as far as a view along `viewDeg` is from one along east. */
export function turnedTo(viewDeg: number, [x, y]: Spot): Spot {
  const clockwise = ((viewDeg - SQUARE_VIEW_DEG) * Math.PI) / 180;
  const [sin, cos] = [Math.sin(clockwise), Math.cos(clockwise)];
  return [x * cos + y * sin, y * cos - x * sin];
}

/** How far a shadow falls for each unit of height, east and north, seen along `viewDeg`. */
export const shadowFall = (viewDeg: number): Spot => turnedTo(viewDeg, SHADOW_FALL);

/** Flat patches facing up, collected into one geometry. */
export class Flat {
  private readonly points: number[] = [];

  constructor(private readonly height: number) {}

  /** A convex patch, its corners anticlockwise from above. */
  patch(corners: Spot[]): this {
    for (let i = 2; i < corners.length; i++) {
      for (const [x, y] of [corners[0]!, corners[i - 1]!, corners[i]!]) {
        this.points.push(x / DM_PER_UNIT, this.height, -y / DM_PER_UNIT);
      }
    }
    return this;
  }

  /** A patch of any shape, its corners in order either way round. */
  shape(corners: Spot[]): this {
    const outline = corners.map(([x, y]) => new Vector2(x, y));
    for (const face of ShapeUtils.triangulateShape(outline, [])) {
      const [a, b, c] = face.map((i) => corners[i]!) as [Spot, Spot, Spot];
      const left = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 0;
      this.patch(left ? [a, b, c] : [a, c, b]);
    }
    return this;
  }

  /** A line of `width` from `a` to `b`, going on `past` each end. */
  strip(a: Spot, b: Spot, width: number, past = 0): this {
    const { along, across, length } = axes(a, b);
    if (length === 0) return this;
    const at = (from: Spot, on: number, off: number): Spot => [
      from[0] + along[0] * on + across[0] * off,
      from[1] + along[1] * on + across[1] * off,
    ];
    const w = width / 2;
    return this.patch([at(a, -past, -w), at(b, past, -w), at(b, past, w), at(a, -past, w)]);
  }

  build(): BufferGeometry {
    const g = new BufferGeometry();
    g.setAttribute("position", new BufferAttribute(new Float32Array(this.points), 3));
    g.computeVertexNormals();
    return g;
  }
}

/** The directions along and to the left of the way from `a` to `b`. */
function axes(a: Spot, b: Spot): { along: Spot; across: Spot; length: number } {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const length = Math.hypot(dx, dy);
  const along: Spot = length === 0 ? [0, 0] : [dx / length, dy / length];
  return { along, across: [-along[1], along[0]], length };
}

/** Each taxi line of the layout, as pairs of points. */
function taxiLines(layout: PlainLayout): [Spot, Spot][] {
  const at = (p: number): Spot => [layout.taxiPoints[2 * p]!, layout.taxiPoints[2 * p + 1]!];
  const lines: [Spot, Spot][] = [];
  for (let line = 0; line + 1 < layout.taxiOffsets.length; line++) {
    for (let p = layout.taxiOffsets[line]! + 1; p < layout.taxiOffsets[line + 1]!; p++) lines.push([at(p - 1), at(p)]);
  }
  return lines;
}

/** Aprons and taxiways. */
export function tarmac(layout: PlainLayout, height: number): BufferGeometry {
  const flat = new Flat(height);
  for (const apron of layout.aprons) flat.patch(apron);
  const width = layout.taxiwayWidthDm;
  for (const [a, b] of taxiLines(layout)) flat.strip(a, b, width, width / 2);
  return flat.build();
}

export type RunwayLayout = PlainLayout["runways"][number];

const lowOf = (r: RunwayLayout): Spot => [r.lowX, r.lowY];
const highOf = (r: RunwayLayout): Spot => [r.highX, r.highY];

export function runway(r: RunwayLayout, height: number): BufferGeometry {
  return new Flat(height).strip(lowOf(r), highOf(r), r.widthDm, r.widthDm / 2).build();
}

/** The strokes of each letter and digit, between points of a cell 2 wide and 4 tall. */
const STROKES: Record<string, [Spot, Spot][]> = (() => {
  const [bl, br, ml, mr, tl, tr]: Spot[] = [
    [0, 0],
    [2, 0],
    [0, 2],
    [2, 2],
    [0, 4],
    [2, 4],
  ] as [Spot, Spot, Spot, Spot, Spot, Spot];
  const segment = {
    a: [tl, tr],
    b: [mr, tr],
    c: [br, mr],
    d: [bl, br],
    e: [bl, ml],
    f: [ml, tl],
    g: [ml, mr],
  } as Record<string, [Spot, Spot]>;
  const of = (names: string): [Spot, Spot][] => [...names].map((n) => segment[n]!);
  return {
    "0": of("abcdef"),
    "1": of("bc"),
    "2": of("abged"),
    "3": of("abgcd"),
    "4": of("fgbc"),
    "5": of("afgcd"),
    "6": of("afgecd"),
    "7": of("abc"),
    "8": of("abcdefg"),
    "9": of("abcdfg"),
    L: of("fed"),
    C: of("afed"),
    R: [...of("abgfe"), [ml, br]],
  };
})();

/** Paints a runway end's name, to be read by a plane landing there. */
function paintName(flat: Flat, name: string, threshold: Spot, towards: Spot, start: number, size: number): void {
  const { along, across } = axes(threshold, towards);
  const rows = [name.replace(/\D/g, ""), name.replace(/\d/g, "")].filter((row) => row !== "");
  rows.reverse().forEach((row, up) => {
    const width = row.length * 3 - 1;
    [...row].forEach((letter, i) => {
      const at = ([x, y]: Spot): Spot => {
        const right = (i * 3 + x - width / 2) * size;
        const on = start + (up * 6 + y) * size;
        return [
          threshold[0] + along[0] * on - across[0] * right,
          threshold[1] + along[1] * on - across[1] * right,
        ];
      };
      for (const [a, b] of STROKES[letter] ?? []) flat.strip(at(a), at(b), size * 0.55, size * 0.27);
    });
  });
}

const THRESHOLD_BARS = 8;
const NAME_FROM_DM = 900;
const CENTRELINE_FROM_DM = 2_600;
const ARROW_EVERY_DM = 600;

/** Threshold bars and the name at one end and, where planes touch down further in, a line there and arrows up to it. */
function paintEnd(flat: Flat, name: string, end: Spot, towards: Spot, widthDm: number, displacedDm: number): void {
  const { along, across } = axes(end, towards);
  const at = (on: number, off: number): Spot => [
    end[0] + along[0] * on + across[0] * off,
    end[1] + along[1] * on + across[1] * off,
  ];
  if (displacedDm > 0) {
    flat.strip(at(displacedDm, -widthDm * 0.46), at(displacedDm, widthDm * 0.46), 30);
    const arrows = Math.max(1, Math.floor((displacedDm - 100) / ARROW_EVERY_DM));
    const every = displacedDm / arrows;
    for (let tip = every - 130; tip > 0; tip += every) {
      if (tip > displacedDm) break;
      flat.strip(at(tip - 330, 0), at(tip - 30, 0), 22);
      for (const side of [-1, 1]) flat.strip(at(tip - 130, side * 75), at(tip, 0), 26);
    }
  }
  for (let i = 0; i < THRESHOLD_BARS; i++) {
    const off = ((i + 0.5) / THRESHOLD_BARS - 0.5) * widthDm * 0.84;
    flat.strip(at(displacedDm + 120, off), at(displacedDm + 560, off), (widthDm / THRESHOLD_BARS) * 0.45);
  }
  paintName(flat, name, end, towards, displacedDm + NAME_FROM_DM, widthDm * 0.12);
}

/** Centrelines, threshold bars, runway names and taxi lines. */
export function markings(layout: PlainLayout, taxiHeight: number, runwayHeight: number): BufferGeometry {
  const lines = new Flat(taxiHeight);
  for (const [a, b] of taxiLines(layout)) lines.strip(a, b, TAXI_LINE_WIDTH_DM);
  const paint = new Flat(runwayHeight);
  for (const r of layout.runways) {
    const [low, high] = [lowOf(r), highOf(r)];
    const { along, across, length } = axes(low, high);
    const on = (from: number, off: number): Spot => [
      low[0] + along[0] * from + across[0] * off,
      low[1] + along[1] * from + across[1] * off,
    ];
    const last = length - r.highDisplacedDm - CENTRELINE_FROM_DM;
    for (let from = r.lowDisplacedDm + CENTRELINE_FROM_DM; from + 400 <= last; from += 800) {
      paint.strip(on(from, 0), on(from + 400, 0), 20);
    }
    for (const side of [-1, 1]) {
      paint.strip(on(0, side * r.widthDm * 0.46), on(length, side * r.widthDm * 0.46), 15);
    }
    paintEnd(paint, r.low, low, high, r.widthDm, r.lowDisplacedDm);
    paintEnd(paint, r.high, high, low, r.widthDm, r.highDisplacedDm);
  }
  return joined([lines.build(), paint.build()]);
}

/** One stand's marking, its nose end pointing north: a line in and a stop bar. */
export function standMark(height: number): BufferGeometry {
  return new Flat(height).strip([0, -330], [0, 330], 30).strip([-110, 330], [110, 330], 45).build();
}

/** A cross as wide as a runway, painted near a closed runway's end. */
export function cross(height: number): BufferGeometry {
  return new Flat(height).strip([-300, -300], [300, 300], 110).strip([-300, 300], [300, -300], 110).build();
}

/** `parts` as one shape, which replaces them. */
export function joined(parts: BufferGeometry[]): BufferGeometry {
  const geometry = mergeGeometries(parts);
  for (const part of parts) part.dispose();
  return geometry;
}

/** Upright walls between `bottom` and `top`, over the sides of a shape whose corners go round anticlockwise. */
function walls(corners: Spot[], bottom: number, top: number): BufferGeometry {
  const points: number[] = [];
  corners.forEach((a, i) => {
    const b = corners[(i + 1) % corners.length]!;
    const [low, high] = [bottom / DM_PER_UNIT, top / DM_PER_UNIT];
    const at = ([x, y]: Spot, up: number) => [x / DM_PER_UNIT, up, -y / DM_PER_UNIT];
    points.push(...at(a, low), ...at(b, low), ...at(b, high), ...at(a, low), ...at(b, high), ...at(a, high));
  });
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(points), 3));
  g.computeVertexNormals();
  return g;
}

/** `corners` made `factor` times as far from their middle. */
function widened(corners: Spot[], factor: number): Spot[] {
  const middle = (axis: 0 | 1) => corners.reduce((sum, c) => sum + c[axis], 0) / corners.length;
  const [x, y] = [middle(0), middle(1)];
  return corners.map((c): Spot => [x + (c[0] - x) * factor, y + (c[1] - y) * factor]);
}

interface Block {
  base: Spot[];
  bottom: number;
  top: number;
}

/** The blocks that make up the buildings: the tower's cab is wider than its shaft. */
function blocks(layout: PlainLayout): Block[] {
  return layout.buildings.flatMap(({ kind, corners, heightDm }) =>
    kind === BuildingKind.Tower
      ? [
          { base: corners, bottom: 0, top: heightDm * 0.8 },
          { base: widened(corners, 1.9), bottom: heightDm * 0.8, top: heightDm },
        ]
      : [{ base: corners, bottom: 0, top: heightDm }],
  );
}

/** The smallest convex shape round `spots`, anticlockwise. */
export function hull(spots: Spot[]): Spot[] {
  const sorted = spots.toSorted((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (ordered: Spot[]): Spot[] => {
    const line: Spot[] = [];
    for (const p of ordered) {
      while (line.length > 1) {
        const [a, b] = [line[line.length - 2]!, line[line.length - 1]!];
        if ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 0) break;
        line.pop();
      }
      line.push(p);
    }
    return line.slice(0, -1);
  };
  return [...half(sorted), ...half(sorted.toReversed())];
}

export interface BuildingShapes {
  walls: BufferGeometry;
  roofs: BufferGeometry;
  shadows: BufferGeometry;
}

/** The buildings and where their shadows fall, or nothing for an airport without any. */
export function buildings(layout: PlainLayout, shadowHeight: number): BuildingShapes | undefined {
  const all = blocks(layout);
  if (all.length === 0) return undefined;
  const [east, north] = shadowFall(layout.viewDeg);
  const shadows = new Flat(shadowHeight);
  for (const { base, bottom, top } of all) {
    const at = (height: number) => base.map(([x, y]): Spot => [x + east * height, y + north * height]);
    shadows.patch(hull([...at(bottom), ...at(top)]));
  }
  return {
    walls: joined(all.map(({ base, bottom, top }) => walls(base, bottom, top))),
    roofs: joined(all.map(({ base, top }) => new Flat(top / DM_PER_UNIT).patch(base).build())),
    shadows: shadows.build(),
  };
}

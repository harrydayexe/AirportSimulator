// Shapes on and under the airport, built from the session's layout: flat
// patches of ground, painted markings, buildings and their shadows. Layout
// points are decimetres east and north; scene points are units of 10 m with
// east +x, up +y and north -z.
import { BoxGeometry, BufferAttribute, BufferGeometry } from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import type { PlainLayout, Rect } from "../live";
import { BuildingKind } from "../wasm/airport_play_wasm.js";

/** Decimetres in one unit. */
export const DM_PER_UNIT = 100;

/** A point on the ground, in decimetres east and north. */
export type Spot = [number, number];

/** How far a shadow falls for each unit of height: east, and north. */
export const SHADOW_FALL: Spot = [0.45, 0.3];

const TAXIWAY_WIDTH_DM = 400;
const TAXI_LINE_WIDTH_DM = 25;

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

  rect({ minX, minY, maxX, maxY }: Rect): this {
    return this.patch([
      [minX, minY],
      [maxX, minY],
      [maxX, maxY],
      [minX, maxY],
    ]);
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
  for (const apron of layout.aprons) flat.rect(apron);
  for (const [a, b] of taxiLines(layout)) flat.strip(a, b, TAXIWAY_WIDTH_DM, TAXIWAY_WIDTH_DM / 2);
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
    const clear = 2_600;
    for (let from = clear; from + 400 <= length - clear; from += 800) {
      paint.strip(on(from, 0), on(from + 400, 0), 20);
    }
    for (const side of [-1, 1]) {
      paint.strip(on(0, side * r.widthDm * 0.46), on(length, side * r.widthDm * 0.46), 15);
    }
    const bars = 8;
    for (let i = 0; i < bars; i++) {
      const off = ((i + 0.5) / bars - 0.5) * r.widthDm * 0.84;
      paint.strip(on(120, off), on(560, off), (r.widthDm / bars) * 0.45);
      paint.strip(on(length - 560, off), on(length - 120, off), (r.widthDm / bars) * 0.45);
    }
    const size = r.widthDm * 0.12;
    paintName(paint, r.low, low, high, 900, size);
    paintName(paint, r.high, high, low, 900, size);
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

function joined(parts: BufferGeometry[]): BufferGeometry {
  const geometry = mergeGeometries(parts);
  for (const part of parts) part.dispose();
  return geometry;
}

/** A block over `footprint` from `bottom` to `top`, without its floor. */
function block({ minX, minY, maxX, maxY }: Rect, bottom: number, top: number): { walls: BufferGeometry; roof: BufferGeometry } {
  const box = new BoxGeometry(
    (maxX - minX) / DM_PER_UNIT,
    (top - bottom) / DM_PER_UNIT,
    (maxY - minY) / DM_PER_UNIT,
  ).toNonIndexed();
  box.deleteAttribute("uv");
  box.translate((minX + maxX) / 2 / DM_PER_UNIT, (top + bottom) / 2 / DM_PER_UNIT, -(minY + maxY) / 2 / DM_PER_UNIT);
  const side = (from: number, to: number) => {
    const g = new BufferGeometry();
    for (const name of ["position", "normal"]) {
      const all = box.getAttribute(name).array as Float32Array;
      g.setAttribute(name, new BufferAttribute(all.slice(from * 3, to * 3), 3));
    }
    return g;
  };
  const roof = side(12, 18);
  const walls = joined([side(0, 12), side(24, 36)]);
  box.dispose();
  return { walls, roof };
}

/** `rect` made `factor` times as large about its middle. */
function widened({ minX, minY, maxX, maxY }: Rect, factor: number): Rect {
  const [x, y] = [(minX + maxX) / 2, (minY + maxY) / 2];
  const [w, h] = [((maxX - minX) / 2) * factor, ((maxY - minY) / 2) * factor];
  return { minX: x - w, minY: y - h, maxX: x + w, maxY: y + h };
}

/** The blocks that make up the buildings: the tower's cab is wider than its shaft. */
function blocks(layout: PlainLayout): { base: Rect; bottom: number; top: number }[] {
  return layout.buildings.flatMap(({ kind, footprint, heightDm }) =>
    kind === BuildingKind.Tower
      ? [
          { base: footprint, bottom: 0, top: heightDm * 0.8 },
          { base: widened(footprint, 1.9), bottom: heightDm * 0.8, top: heightDm },
        ]
      : [{ base: footprint, bottom: 0, top: heightDm }],
  );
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
  const parts = all.map(({ base, bottom, top }) => block(base, bottom, top));
  const shadows = new Flat(shadowHeight);
  for (const { base, bottom, top } of all) {
    const near = shifted(base, bottom);
    const far = shifted(base, top);
    shadows.patch([
      [near.minX, near.minY],
      [near.maxX, near.minY],
      [far.maxX, far.minY],
      [far.maxX, far.maxY],
      [far.minX, far.maxY],
      [near.minX, near.maxY],
    ]);
  }
  return {
    walls: joined(parts.map((p) => p.walls)),
    roofs: joined(parts.map((p) => p.roof)),
    shadows: shadows.build(),
  };
}

function shifted({ minX, minY, maxX, maxY }: Rect, height: number): Rect {
  const [east, north] = [SHADOW_FALL[0] * height, SHADOW_FALL[1] * height];
  return { minX: minX + east, minY: minY + north, maxX: maxX + east, maxY: maxY + north };
}

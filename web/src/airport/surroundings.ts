// The land round an airport: patches of ground, roads, railways and rivers
// as one flat mesh, and houses and trees scattered over it near the fence.
import {
  BoxGeometry,
  type BufferGeometry,
  Color,
  ConeGeometry,
  Euler,
  Float32BufferAttribute,
  Matrix4,
  Quaternion,
  Vector3,
} from "three";
import type { PlainLayout, PlainSurroundings, Spot } from "../live";
import { AreaKind, GroundKind, LineKind } from "../wasm/airport_play_wasm.js";
import * as colours from "./colours";
import { DM_PER_UNIT, Flat, joined } from "./ground";
import { scatterer } from "./random";

/** How far apart the layers lie, in units. */
const LAYER_STEP = 0.01;
/** How far the ground goes on each way, which fills the furthest view: 40 km. */
const GROUND_REACH_DM = 400_000;

const AREAS = [
  AreaKind.Water,
  AreaKind.Land,
  AreaKind.Hills,
  AreaKind.Marsh,
  AreaKind.Woods,
  AreaKind.Houses,
  AreaKind.City,
  AreaKind.Works,
] as const;
const LINES = [LineKind.River, LineKind.Railway, LineKind.Road, LineKind.Motorway] as const;

const LINE_WIDTHS_DM: Record<LineKind, number> = {
  [LineKind.River]: 400,
  [LineKind.Railway]: 140,
  [LineKind.Road]: 280,
  [LineKind.Motorway]: 600,
};

/** `flat` as a shape all of one colour. */
function tinted(flat: Flat, colour: string): BufferGeometry {
  const geometry = flat.build();
  const { r, g, b } = new Color(colour);
  const count = geometry.getAttribute("position").count;
  geometry.setAttribute("color", new Float32BufferAttribute(Array.from({ length: count }, () => [r, g, b]).flat(), 3));
  return geometry;
}

/** Everything flat outside the airport, the highest of it at `top` units, coloured by its corners. The layers are in order from the lowest. */
export function land({ surroundings, ring }: PlainLayout, top: number): BufferGeometry {
  const layers = 1 + AREAS.length + LINES.length;
  const heightOf = (layer: number) => top - (layers - layer) * LAYER_STEP;
  const { x, y } = ring;
  const [near, far] = [-GROUND_REACH_DM, GROUND_REACH_DM];
  const all = new Flat(heightOf(0)).patch([
    [x + near, y + near],
    [x + far, y + near],
    [x + far, y + far],
    [x + near, y + far],
  ]);
  const parts = [tinted(all, surroundings ? colours.GROUNDS[surroundings.ground] : colours.GRASS)];
  if (!surroundings) return joined(parts);
  AREAS.forEach((kind, i) => {
    const flat = new Flat(heightOf(1 + i));
    for (const patch of surroundings.patches) if (patch.kind === kind) flat.shape(patch.corners);
    parts.push(tinted(flat, colours.AREAS[kind]));
  });
  LINES.forEach((kind, i) => {
    const flat = new Flat(heightOf(1 + AREAS.length + i));
    const width = LINE_WIDTHS_DM[kind];
    for (const { points } of surroundings.lines.filter((l) => l.kind === kind)) {
      points.slice(1).forEach((to, p) => flat.strip(points[p]!, to, width, width / 3));
    }
    parts.push(tinted(flat, colours.LINES[kind]));
  });
  const grass = surroundings.ground === GroundKind.Sand ? colours.DRY_GRASS : colours.GRASS;
  parts.push(tinted(new Flat(top).shape(surroundings.fence), grass));
  return joined(parts);
}

const MOST_OF_EACH = 1_200;
const TRIES = 40_000;
/** How far from the fence the furthest is. */
const REACH_DM = 15_000;
/** The room each has to itself, which its middle stays within. */
const PLOT_DM = { house: 450, block: 700, tree: 300 } as const;

/** What may stand somewhere: each has its room, and how far from a road's edge or the fence its middle is at least. */
type Kind = keyof typeof PLOT_DM;
const CLEAR_DM: Record<Kind, number> = { house: 120, block: 260, tree: 90 };

/** Something scattered: where, what, and three numbers from 0 to 1 to vary it by. */
export interface Scattered {
  kind: Kind;
  at: Spot;
  vary: [number, number, number];
}

function inside(corners: Spot[], [x, y]: Spot): boolean {
  let odd = false;
  corners.forEach(([ax, ay], i) => {
    const [bx, by] = corners[(i + 1) % corners.length]!;
    if (ay > y !== by > y && x < ax + ((y - ay) / (by - ay)) * (bx - ax)) odd = !odd;
  });
  return odd;
}

function distanceTo(a: Spot, b: Spot, [x, y]: Spot): number {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  const squared = dx * dx + dy * dy;
  const t = squared === 0 ? 0 : Math.min(1, Math.max(0, ((x - a[0]) * dx + (y - a[1]) * dy) / squared));
  return Math.hypot(x - a[0] - t * dx, y - a[1] - t * dy);
}

/** How far `at` is from the nearest part of the way along `points`. */
const distanceFrom = (points: Spot[], at: Spot): number =>
  Math.min(...points.slice(1).map((to, i) => distanceTo(points[i]!, to, at)));

const ON_AREA: Partial<Record<AreaKind, Kind>> = {
  [AreaKind.Houses]: "house",
  [AreaKind.City]: "block",
  [AreaKind.Woods]: "tree",
};
const ON_GROUND: Partial<Record<GroundKind, Kind>> = {
  [GroundKind.Houses]: "house",
  [GroundKind.City]: "block",
  [GroundKind.Trees]: "tree",
};

/** What stands at `at`, by the uppermost patch there, if anything does. */
function standsAt({ patches, ground }: PlainSurroundings, at: Spot): Kind | undefined {
  const patch = patches.findLast((p) => inside(p.corners, at));
  return patch ? ON_AREA[patch.kind] : ON_GROUND[ground];
}

/** Houses, blocks and trees near the fence, the same every time: none on a road, in water or inside the fence. */
export function scatter(surroundings: PlainSurroundings): Scattered[] {
  const { fence, lines } = surroundings;
  const [xs, ys] = [fence.map((c) => c[0]), fence.map((c) => c[1])];
  const [west, south] = [Math.min(...xs) - REACH_DM, Math.min(...ys) - REACH_DM];
  const [wide, tall] = [Math.max(...xs) + REACH_DM - west, Math.max(...ys) + REACH_DM - south];
  const random = scatterer();
  const around = [...fence, fence[0]!];
  const taken = new Set<string>();
  const room = { building: MOST_OF_EACH, tree: MOST_OF_EACH };
  const all: Scattered[] = [];
  for (let i = 0; i < TRIES && room.building + room.tree > 0; i++) {
    const spot: Spot = [west + random() * wide, south + random() * tall];
    const vary: Scattered["vary"] = [random(), random(), random()];
    const kind = standsAt(surroundings, spot);
    const share = kind === "tree" ? "tree" : "building";
    if (!kind || room[share] === 0) continue;
    const plot = PLOT_DM[kind];
    const [column, row] = [Math.floor(spot[0] / plot), Math.floor(spot[1] / plot)];
    const name = `${share} ${plot} ${column} ${row}`;
    const at: Spot = [(column + 0.5 + (vary[0] - 0.5) * 0.3) * plot, (row + 0.5 + (vary[1] - 0.5) * 0.3) * plot];
    const gap = distanceFrom(around, at);
    if (taken.has(name) || gap > REACH_DM || gap < CLEAR_DM[kind] || inside(fence, at)) continue;
    if (standsAt(surroundings, at) !== kind) continue;
    if (lines.some((l) => distanceFrom(l.points, at) < LINE_WIDTHS_DM[l.kind] / 2 + CLEAR_DM[kind])) continue;
    taken.add(name);
    room[share]--;
    all.push({ kind, at, vary });
  }
  return all;
}

const TURN_ABOUT = Math.PI / 2;

/** How each kind is made from a shape one unit in size: how wide, tall and deep, in units. */
const SIZE: Record<Kind, (vary: number) => [number, number, number]> = {
  house: () => [1.4, 0.7, 1],
  block: (vary) => [3.5, 1.2 + vary * 2.3, 2.5],
  tree: (vary) => [1 + vary * 0.6, 1.2 + vary * 0.8, 1 + vary * 0.6],
};

/** Where a copy of its shape goes to be `thing`, in line with a view along `viewDeg`. */
export function placed({ kind, at: [x, y], vary }: Scattered, viewDeg: number): Matrix4 {
  const along = ((90 - viewDeg) * Math.PI) / 180;
  const turn = along + (vary[0] < 0.5 ? TURN_ABOUT : 0);
  return new Matrix4().compose(
    new Vector3(x / DM_PER_UNIT, 0, -y / DM_PER_UNIT),
    new Quaternion().setFromEuler(new Euler(0, turn, 0)),
    new Vector3(...SIZE[kind](vary[2])),
  );
}

/** A block of one unit standing on the ground, without its floor. */
export function blockShape(): BufferGeometry {
  const box = new BoxGeometry(1, 1, 1).translate(0, 0.5, 0);
  const floor = { from: 18, to: 24 };
  box.setIndex(Array.from(box.getIndex()!.array).filter((_, i) => i < floor.from || i >= floor.to));
  return box;
}

/** A tree of one unit. */
export const treeShape = (): BufferGeometry => new ConeGeometry(0.5, 1, 6, 1, true).translate(0, 0.5, 0);

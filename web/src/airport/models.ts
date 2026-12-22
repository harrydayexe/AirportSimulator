// The five planes, built from cylinders, cones and flat wings. One unit is
// 10 m; a plane's nose points along +x, its left wing along -z, and its
// wheels are at y = 0.
import { BufferAttribute, BufferGeometry, Color, CylinderGeometry } from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { Shape } from "../wasm/airport_play_wasm.js";
import { BODY, ENGINES, WINDOWS, WINGS } from "./colours";

/** One shape in its parts: each is drawn many times over in one draw call. */
export interface Model {
  /** Everything but the fin, with its colours in the vertices. */
  body: BufferGeometry;
  /** The fin, painted in the airline's colour. */
  tail: BufferGeometry;
  /** The whole plane pressed flat. */
  shadow: BufferGeometry;
}

/** How long and wide each shape is drawn, in units, by its number. */
export const SIZES: Record<Shape, { length: number; span: number }> = {
  [Shape.Light]: { length: 2.8, span: 2.8 },
  [Shape.Turboprop]: { length: 5.0, span: 5.0 },
  [Shape.Narrow]: { length: 6.8, span: 6.6 },
  [Shape.Wide]: { length: 8.4, span: 8.2 },
  [Shape.Jumbo]: { length: 9.2, span: 9.0 },
};

interface Recipe {
  /** The fuselage's radius, as a part of the length. */
  radius: number;
  /** How much taller than wide the fuselage is. */
  tall: number;
  /** How far back the wing tips are, as a part of the length. */
  sweep: number;
  /** Where the wings meet the fuselage: -1 at its belly, 1 at its top. */
  wingAt: number;
  /** The engines, by how far along each wing they hang. */
  engines: number[];
  /** Whether propellers turn in front of the engines. */
  propellers: boolean;
}

const RECIPES: Record<Shape, Recipe> = {
  [Shape.Light]: { radius: 0.07, tall: 1.1, sweep: 0.0, wingAt: 0.9, engines: [], propellers: true },
  [Shape.Turboprop]: { radius: 0.056, tall: 1, sweep: 0.02, wingAt: 0.9, engines: [0.3], propellers: true },
  [Shape.Narrow]: { radius: 0.058, tall: 1.05, sweep: 0.17, wingAt: -0.5, engines: [0.32], propellers: false },
  [Shape.Wide]: { radius: 0.062, tall: 1.05, sweep: 0.2, wingAt: -0.5, engines: [0.33], propellers: false },
  [Shape.Jumbo]: { radius: 0.066, tall: 1.3, sweep: 0.2, wingAt: -0.6, engines: [0.3, 0.58], propellers: false },
};

const SIDES = 12;
const ENGINE_SIDES = 8;

type Point = [number, number, number];

/** A cylinder or cone along x, from `x0` to `x1`, tilted up to `rise` at `x0`. */
function tube(x0: number, r0: number, x1: number, r1: number, y: number, z = 0, tall = 1, sides = SIDES, rise = 0) {
  const g = new CylinderGeometry(r1, r0, x1 - x0, sides, 1, r0 > 0.001 && r1 > 0.001 && sides === SIDES);
  g.rotateZ(-Math.PI / 2);
  g.scale(1, tall, 1);
  const p = g.getAttribute("position");
  for (let i = 0; i < p.count; i++) if (p.getX(i) < 0) p.setY(i, p.getY(i) + rise);
  g.translate((x0 + x1) / 2, y, z);
  return g;
}

/** A thin slab between a root edge and a tip edge, each from its front to its back point. */
function slab(root: [Point, Point], tip: [Point, Point], thickness: Point): BufferGeometry {
  const [dx, dy, dz] = thickness.map((t) => t / 2) as Point;
  const up = [root[0], root[1], tip[1], tip[0]].map(([x, y, z]): Point => [x + dx, y + dy, z + dz]);
  const down = [root[0], root[1], tip[1], tip[0]].map(([x, y, z]): Point => [x - dx, y - dy, z - dz]);
  const faces: Point[][] = [up, [...down].reverse()];
  for (let i = 0; i < 4; i++) {
    const j = (i + 1) % 4;
    faces.push([up[j]!, up[i]!, down[i]!, down[j]!]);
  }
  const middle = [0, 1, 2].map((axis) => [...up, ...down].reduce((sum, p) => sum + p[axis]!, 0) / 8) as Point;
  const positions: number[] = [];
  for (const [a, b, c, d] of faces as [Point, Point, Point, Point][]) {
    const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]] as Point;
    const v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]] as Point;
    const outward =
      (u[1] * v[2] - u[2] * v[1]) * (a[0] - middle[0]) +
        (u[2] * v[0] - u[0] * v[2]) * (a[1] - middle[1]) +
        (u[0] * v[1] - u[1] * v[0]) * (a[2] - middle[2]) >
      0;
    const corners = outward ? [a, b, c, a, c, d] : [a, c, b, a, d, c];
    for (const corner of corners) positions.push(...corner);
  }
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(positions), 3));
  g.computeVertexNormals();
  return g;
}

/** Both wings of a pair: from the fuselage's middle to `halfSpan` each side. */
function wings(front: number, chord: number, tipFront: number, tipChord: number, halfSpan: number, y: number, rise: number) {
  return [-1, 1].map((side) =>
    slab(
      [
        [front, y, 0],
        [front - chord, y, 0],
      ],
      [
        [tipFront, y + rise, side * halfSpan],
        [tipFront - tipChord, y + rise, side * halfSpan],
      ],
      [0, chord * 0.07, 0],
    ),
  );
}

/** Joins parts into one geometry, each part in its own colour. */
function join(parts: [BufferGeometry, string][]): BufferGeometry {
  const plain = parts.map(([part, colour]) => {
    const g = part.index ? part.toNonIndexed() : part;
    g.deleteAttribute("uv");
    const { r, g: green, b } = new Color(colour);
    const count = g.getAttribute("position").count;
    const colours = new Float32Array(count * 3);
    for (let i = 0; i < count; i++) colours.set([r, green, b], i * 3);
    g.setAttribute("color", new BufferAttribute(colours, 3));
    if (g !== part) part.dispose();
    return g;
  });
  const joined = mergeGeometries(plain);
  for (const g of plain) g.dispose();
  return joined;
}

/** `parts` seen from straight above, as one flat geometry. */
function flatten(parts: BufferGeometry[]): BufferGeometry {
  const positions = parts.flatMap((g) => Array.from(g.getAttribute("position").array));
  for (let i = 1; i < positions.length; i += 3) positions[i] = 0;
  const g = new BufferGeometry();
  g.setAttribute("position", new BufferAttribute(new Float32Array(positions), 3));
  return g;
}

export function buildModel(shape: Shape): Model {
  const { length: l, span } = SIZES[shape];
  const { radius, tall, sweep, wingAt, engines, propellers } = RECIPES[shape];
  const r = radius * l;
  const half = l / 2;
  const jet = !propellers;
  const engineRadius = r * (jet ? 0.55 : 0.36);
  const y = r * tall + (jet ? engineRadius * 1.1 : r * 0.5);
  const tailStart = -half + 0.27 * l;
  const noseStart = half - 0.13 * l;
  const parts: [BufferGeometry, string][] = [
    [tube(tailStart, r, noseStart, r, y, 0, tall), BODY],
    [tube(noseStart, r, half - 0.045 * l, r * 0.66, y, 0, tall), BODY],
    [tube(half - 0.045 * l, r * 0.66, half, 0, y, 0, tall), BODY],
    [tube(-half + 0.01 * l, r * 0.16, tailStart, r, y, 0, tall, SIDES, r * 0.5 * tall), BODY],
    [tube(noseStart + 0.012 * l, r * 0.97, noseStart + 0.05 * l, r * 0.6, y + r * 0.3 * tall, 0, tall * 0.8), WINDOWS],
  ];

  const chord = (jet ? 0.2 : 0.15) * l;
  const wingFront = (jet ? 0.12 : 0.08) * l;
  const wingY = y + wingAt * r * tall;
  const rise = jet ? span * 0.035 : 0;
  const tipChord = chord * (jet ? 0.32 : 0.7);
  for (const wing of wings(wingFront, chord, wingFront - sweep * l, tipChord, span / 2, wingY, rise)) {
    parts.push([wing, WINGS]);
  }
  const tailFront = -half + 0.155 * l;
  const tailY = y + r * (jet ? 0.45 : 0.6);
  for (const plane of wings(tailFront, chord * 0.55, tailFront - sweep * l * 0.4, chord * 0.32, span * 0.17, tailY, 0)) {
    parts.push([plane, WINGS]);
  }

  for (const along of engines) {
    for (const side of [-1, 1]) {
      const z = side * along * (span / 2);
      const front = wingFront - along * sweep * l + (jet ? 0.055 : 0.06) * l;
      const engineY = wingY + along * rise - (jet ? engineRadius * 0.9 : 0);
      const back = front - (jet ? 0.11 : 0.16) * l;
      parts.push([tube(back, engineRadius * 0.7, front, engineRadius, engineY, z, 1, ENGINE_SIDES), ENGINES]);
      if (propellers) parts.push([propeller(front, engineY, z, span * 0.075), WINDOWS]);
    }
  }
  if (propellers && engines.length === 0) parts.push([propeller(half - 0.03 * l, y, 0, span * 0.1), WINDOWS]);

  const finHeight = 0.17 * l;
  const fin = slab(
    [
      [-half + 0.19 * l, y + r * tall * 0.55, 0],
      [-half + 0.025 * l, y + r * tall * 0.55, 0],
    ],
    [
      [-half + 0.07 * l, y + r * tall + finHeight, 0],
      [-half, y + r * tall + finHeight, 0],
    ],
    [0, 0, r * 0.22],
  );
  const shadow = flatten([...parts.map(([g]) => (g.index ? g.toNonIndexed() : g)), fin]);
  return { body: join(parts), tail: fin, shadow };
}

/** Two crossed blades. */
function propeller(x: number, y: number, z: number, reach: number): BufferGeometry {
  const blades = [0, 1].map((turn) =>
    slab(
      turn
        ? [
            [x, y - reach, z - 0.03],
            [x, y - reach, z + 0.03],
          ]
        : [
            [x, y - 0.03, z - reach],
            [x, y + 0.03, z - reach],
          ],
      turn
        ? [
            [x, y + reach, z - 0.03],
            [x, y + reach, z + 0.03],
          ]
        : [
            [x, y - 0.03, z + reach],
            [x, y + 0.03, z + reach],
          ],
      [0.03, 0, 0],
    ),
  );
  const joined = mergeGeometries(blades);
  for (const blade of blades) blade.dispose();
  return joined;
}

/** How many triangles a geometry draws. */
export function triangles(geometry: BufferGeometry): number {
  return (geometry.index?.count ?? geometry.getAttribute("position").count) / 3;
}

/** The turn about y that points a model's nose along `heading`, in tenths of a degree. */
export function yawOf(heading: number): number {
  return Math.PI / 2 - (heading / 10) * (Math.PI / 180);
}

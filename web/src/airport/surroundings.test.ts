import { beforeAll, expect, test } from "bun:test";
import { type PlainLayout, type PlainSurroundings, type Spot, copyLayout } from "../live";
import init, { AreaKind, GroundKind, LineKind, Preset, Session, SessionOptions } from "../wasm/airport_play_wasm.js";
import { triangles } from "./models";
import { blockShape, land, scatter, treeShape } from "./surroundings";

beforeAll(async () => {
  const bytes = await Bun.file(new URL("../wasm/airport_play_wasm_bg.wasm", import.meta.url)).arrayBuffer();
  await init({ module_or_path: bytes });
});

function layoutOf(preset: Preset): PlainLayout {
  const options = new SessionOptions();
  options.preset = preset;
  const session = new Session(options);
  options.free();
  const layout = copyLayout(session);
  session.free();
  return layout;
}

const square = (half: number): Spot[] => [
  [-half, -half],
  [half, -half],
  [half, half],
  [-half, half],
];

/** An airport 2 km across in a town, with a lake to the east and a road to the north. */
const TOWN: PlainSurroundings = {
  ground: GroundKind.Houses,
  fence: square(10_000),
  patches: [
    {
      kind: AreaKind.Water,
      corners: [
        [12_000, -30_000],
        [30_000, -30_000],
        [30_000, 30_000],
        [12_000, 30_000],
      ],
    },
  ],
  lines: [
    {
      kind: LineKind.Motorway,
      points: [
        [-30_000, 15_000],
        [30_000, 15_000],
      ],
    },
  ],
  names: [],
};

test("nothing stands on a road, in water, inside the fence or far from it", () => {
  const all = scatter(TOWN);
  expect(all.length).toBe(1_200);
  for (const { kind, at } of all) {
    const [x, y] = at;
    expect(kind).toBe("house");
    expect(Math.max(Math.abs(x), Math.abs(y))).toBeGreaterThan(10_000);
    expect(Math.hypot(Math.max(0, Math.abs(x) - 10_000), Math.max(0, Math.abs(y) - 10_000))).toBeLessThanOrEqual(15_000);
    expect(x).toBeLessThan(12_000);
    expect(Math.abs(y - 15_000)).toBeGreaterThan(300);
  }
  expect(scatter(TOWN)).toEqual(all);
});

test.each([
  ["Heathrow", Preset.Heathrow],
  ["O'Hare", Preset.OHare],
  ["Atlanta", Preset.Atlanta],
  ["Hong Kong", Preset.HongKong],
])("the land round %s takes 25,000 triangles at most", (_, preset) => {
  const layout = layoutOf(preset);
  const all = scatter(layout.surroundings!);
  const trees = all.filter((thing) => thing.kind === "tree").length;
  expect(trees).toBeLessThanOrEqual(1_200);
  expect(all.length - trees).toBeLessThanOrEqual(1_200);
  const count =
    triangles(land(layout, 0)) + (all.length - trees) * triangles(blockShape()) + trees * triangles(treeShape());
  expect(count).toBeLessThanOrEqual(25_000);
});

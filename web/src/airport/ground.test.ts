import { expect, test } from "bun:test";
import { Shape } from "../wasm/airport_play_wasm.js";
import { hull, shadowFall, turnedTo } from "./ground";
import { SIZES } from "./models";
import { scaleOf } from "./planes";

test.each([
  [90, 100, 0],
  [180, 0, -100],
  [0, 0, 100],
  [120, 86.6, -50],
])("east in a view along %d points %d east and %d north", (viewDeg, east, north) => {
  const [x, y] = turnedTo(viewDeg, [100, 0]);
  expect(x).toBeCloseTo(east, 1);
  expect(y).toBeCloseTo(north, 1);
});

test("shadows turn with the view and stay as long", () => {
  const length = Math.hypot(...shadowFall(90));
  for (const viewDeg of [27, 78, 118]) expect(Math.hypot(...shadowFall(viewDeg))).toBeCloseTo(length);
});

test("a hull goes anticlockwise round the outermost points only", () => {
  const spots: [number, number][] = [
    [0, 0],
    [2, 2],
    [4, 0],
    [2, 0],
    [4, 4],
    [0, 4],
  ];
  expect(hull(spots)).toEqual([
    [0, 0],
    [4, 0],
    [4, 4],
    [0, 4],
  ]);
});

test("a plane is larger from far away, but never wide enough to touch the next", () => {
  const close = 10;
  const far = 1;
  expect(scaleOf(Shape.Narrow, 75, close)).toBe(0.75);
  // 6.6 units at 75% are 4.95: 14 pixels take 2.83 a unit.
  expect(scaleOf(Shape.Narrow, 75, 14 / (4.95 * 1.2))).toBeCloseTo(0.9);
  expect(scaleOf(Shape.Turboprop, 75, far)).toBeCloseTo(0.75 * 1.6);
  for (const shape of [Shape.Light, Shape.Turboprop, Shape.Narrow, Shape.Wide, Shape.Jumbo]) {
    expect(scaleOf(shape, 75, far) * SIZES[shape].span).toBeLessThanOrEqual(7.2001);
    expect(scaleOf(shape, 100, far)).toBeGreaterThanOrEqual(1);
  }
});

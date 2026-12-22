import { expect, test } from "bun:test";
import { nearest } from "./pick";

const points = [
  { x: 0, y: 0 },
  { x: 30, y: 0 },
  { x: 100, y: 100 },
];
const pick = (x: number, y: number) => nearest(points.length, (row) => points[row]!, x, y);

test("a click picks the nearest plane within 24 pixels", () => {
  expect(pick(10, 0)).toBe(0);
  expect(pick(20, 0)).toBe(1);
  expect(pick(100, 124)).toBe(2);
  expect(pick(100, 125)).toBeUndefined();
  expect(nearest(0, () => points[0]!, 0, 0)).toBeUndefined();
});

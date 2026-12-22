import { expect, test } from "bun:test";
import { Euler, Vector3 } from "three";
import { Shape } from "../wasm/airport_play_wasm.js";
import { SIZES, buildModel, triangles, yawOf } from "./models";

const SHAPES = [Shape.Light, Shape.Turboprop, Shape.Narrow, Shape.Wide, Shape.Jumbo];

test.each([
  [0, 0, -1],
  [900, 1, 0],
  [1800, 0, 1],
  [2700, -1, 0],
])("heading %d points the nose at x %d, z %d", (heading, x, z) => {
  const nose = new Vector3(1, 0, 0).applyEuler(new Euler(0, yawOf(heading), 0));
  expect(nose.x).toBeCloseTo(x);
  expect(nose.z).toBeCloseTo(z);
});

test.each([
  [Shape.Light, 28, 28],
  [Shape.Turboprop, 50, 50],
  [Shape.Narrow, 68, 66],
  [Shape.Wide, 84, 82],
  [Shape.Jumbo, 92, 90],
])("shape %d is %d m long and %d m across", (shape, length, span) => {
  const { body, tail, shadow } = buildModel(shape);
  for (const g of [body, tail, shadow]) g.computeBoundingBox();
  const box = body.boundingBox!.clone().union(tail.boundingBox!);
  expect((box.max.x - box.min.x) * 10).toBeCloseTo(length);
  expect((box.max.z - box.min.z) * 10).toBeCloseTo(span);
  expect(box.max.x).toBeCloseTo(length / 20);
  expect(box.min.y).toBeGreaterThan(-0.001);
  expect(box.min.y).toBeLessThan(0.2);
  expect(shadow.boundingBox!.min.x).toBeCloseTo(box.min.x);
  expect(shadow.boundingBox!.max.z).toBeCloseTo(box.max.z);
  expect(shadow.boundingBox!.max.y).toBe(0);
  expect(SIZES[shape]).toEqual({ length: length / 10, span: span / 10 });
});

test("110 planes of any shape stay well inside the budget of 100,000 triangles", () => {
  for (const shape of SHAPES) {
    const { body, tail, shadow } = buildModel(shape);
    expect(110 * (triangles(body) + triangles(tail) + triangles(shadow))).toBeLessThan(80_000);
  }
});

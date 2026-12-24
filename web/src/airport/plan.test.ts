import { expect, test } from "bun:test";
import type { PlainDesignRunway } from "../live";
import { type PlanBox, dmPerPixel, endOf, heldAt, inMetres, middleOf, numberAfter, toPage, toPlace } from "./plan";

const WIDE: PlanBox = { left: 100, top: 50, width: 1_600, height: 540 };
const TALL: PlanBox = { left: 0, top: 200, width: 320, height: 640 };

test("the plan keeps its shape in a box of any other", () => {
  expect(dmPerPixel(WIDE)).toBe(100);
  expect(dmPerPixel(TALL)).toBe(250);
});

test("the middle of the box is the middle of the terminal, and up is north", () => {
  expect(toPlace(900, 320, WIDE)).toEqual([0, 0]);
  expect(toPlace(910, 300, WIDE)).toEqual([1_000, 2_000]);
  expect(toPlace(0, 200, TALL)).toEqual([-40_000, 80_000]);
});

test("a place turned into pixels and back is the same place", () => {
  for (const box of [WIDE, TALL, { left: 12.5, top: 87.25, width: 873.5, height: 611 }]) {
    for (const place of [[0, 0], [-35_000, 25_000], [12_340, -6_700]] as [number, number][]) {
      const { x, y } = toPage(place, box);
      expect(toPlace(x, y, box)).toEqual(place);
    }
  }
});

const runway = (alongM: number, outM: number, lengthM: number): PlainDesignRunway => ({ alongM, outM, lengthM });
const [NORTH, INNER, SOUTH] = [runway(0, 1_710, 3_000), runway(-300, 670, 2_500), runway(0, -670, 3_000)];

test("a drag holds a runway by its middle or an end", () => {
  const runways = [NORTH, INNER];
  expect(middleOf(INNER)).toEqual([-3_000, 6_700]);
  expect(endOf(INNER, true)).toEqual([9_500, 6_700]);
  expect(endOf(INNER, false)).toEqual([-15_500, 6_700]);
  expect(heldAt({ does: "draw", from: [5, 6] }, runways)).toEqual([5, 6]);
  expect(heldAt({ does: "move", runway: 1 }, runways)).toEqual([-3_000, 6_700]);
  expect(heldAt({ does: "stretch", runway: 0, eastern: true }, runways)).toEqual([15_000, 17_100]);
});

test("the runway a change made stays selected, whatever its number is now", () => {
  const before = [NORTH, INNER, SOUTH];
  expect(numberAfter([NORTH, SOUTH], undefined, before)).toBe(1);
  const moved = runway(0, -1_710, 3_000);
  expect(numberAfter(before, 0, [INNER, SOUTH, moved])).toBe(2);
  expect(numberAfter(before, 1, [NORTH, runway(-300, 670, 2_600), SOUTH])).toBe(1);
  expect(numberAfter(before, 2, before)).toBe(2);
});

test("after a runway goes, none is new", () => {
  expect(numberAfter([NORTH, INNER, SOUTH], 1, [NORTH, SOUTH])).toBeUndefined();
});

test("lengths are written with a comma for the thousands", () => {
  expect(inMetres(3_000)).toBe("3,000 m");
});

import { expect, test } from "bun:test";
import { addressOf, airportAt, asksForAirport, designAddress, designAt, drawingAddress, pageOf } from "./pages";

const AIRPORTS = [{ code: "LHR" }, { code: "SFO" }];

test.each([
  ["#airport/lhr", "LHR"],
  ["#airport/LHR", "LHR"],
  ["#airport/sfo", "SFO"],
  ["#airport/xyz", undefined],
  ["#airport/", undefined],
  ["#airport", undefined],
  ["", undefined],
])("%p asks for airport %p", (hash, code) => {
  expect(pageOf(hash)).toBe("#airport");
  expect(airportAt(hash, AIRPORTS)?.code).toBe(code);
});

test("an airport's own address leads to it", () => {
  expect(addressOf("LHR")).toBe("#airport/lhr");
  expect(airportAt(addressOf("SFO"), AIRPORTS)?.code).toBe("SFO");
  expect(asksForAirport(addressOf("LHR"))).toBe(true);
  expect(asksForAirport("#airport")).toBe(false);
});

const CODE = "large-wide/0.1710.3000/-300.-680.2800";

test.each([
  ["#airport/draw", false, undefined],
  ["#airport/draw/", false, undefined],
  [`#airport/draw/${CODE}`, false, CODE],
  ["#airport/custom", true, undefined],
  [`#airport/custom/${CODE}`, true, CODE],
  ["#airport/custom/nonsense", true, "nonsense"],
])("%p asks for a design, in any case", (hash, playing, code) => {
  for (const written of [hash, hash.toUpperCase()]) {
    expect(pageOf(written)).toBe("#airport");
    expect(designAt(written)).toEqual({ playing, code });
    expect(airportAt(written, AIRPORTS)).toBeUndefined();
  }
});

test.each(["#airport", "#airport/", "#airport/lhr", "#airport/drawn", "#airport/customs/x", "#live", ""])(
  "%p asks for no design",
  (hash) => {
    expect(designAt(hash)).toBeUndefined();
  },
);

test("a design's code read back is the code written", () => {
  expect(designAt(designAddress(CODE))).toEqual({ playing: true, code: CODE });
  expect(designAt(drawingAddress(CODE))).toEqual({ playing: false, code: CODE });
  expect(designAt(drawingAddress())).toEqual({ playing: false, code: undefined });
});

test("the other pages keep their addresses", () => {
  expect(pageOf("#live")).toBe("#live");
  expect(pageOf("#nowhere")).toBe("#airport");
  expect(airportAt("#live", AIRPORTS)).toBeUndefined();
});

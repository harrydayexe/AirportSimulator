import { expect, test } from "bun:test";
import { addressOf, airportAt, asksForAirport, pageOf } from "./pages";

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

test("the other pages keep their addresses", () => {
  expect(pageOf("#live")).toBe("#live");
  expect(pageOf("#nowhere")).toBe("#airport");
  expect(airportAt("#live", AIRPORTS)).toBeUndefined();
});

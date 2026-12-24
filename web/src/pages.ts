/** The pages of the app, each at its own `#` address. */
export const PAGES = [
  { hash: "#airport", label: "Airport" },
  { hash: "#runways", label: "Runway timeline" },
  { hash: "#replicas", label: "Replica view" },
  { hash: "#live", label: "Live (debug)" },
] as const;
export type Page = (typeof PAGES)[number]["hash"];

const AIRPORT = "#airport/";

/** The page named by the address's `#`, the airport unless it names another. */
export function pageOf(hash: string): Page {
  return PAGES.find((p) => p.hash === hash)?.hash ?? "#airport";
}

/** The address of the airport with this three-letter code. */
export const addressOf = (code: string): string => AIRPORT + code.toLowerCase();

/** Whether the address asks for one airport, known or not. */
export const asksForAirport = (hash: string): boolean => hash.startsWith(AIRPORT);

/** The one of `airports` that the address asks for, if there is one. */
export function airportAt<A extends { code: string }>(hash: string, airports: readonly A[]): A | undefined {
  return airports.find((a) => addressOf(a.code) === hash.toLowerCase());
}

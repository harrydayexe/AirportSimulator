import { EXTRA_PAGES, type ExtraPage } from "#extra-pages";

export type Page = "#airport" | ExtraPage["hash"];

/** The pages of the app, each at its own `#` address. A demo build has only the first. */
export const PAGES: readonly { hash: Page; label: string }[] = [{ hash: "#airport", label: "Airport" }, ...EXTRA_PAGES];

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

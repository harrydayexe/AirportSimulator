/** The pages of the app, each at its own `#` address. */
export const PAGES = [
  { hash: "#airport", label: "Airport" },
  { hash: "#runways", label: "Runway timeline" },
  { hash: "#replicas", label: "Replica view" },
  { hash: "#live", label: "Live (debug)" },
] as const;
export type Page = (typeof PAGES)[number]["hash"];

const AIRPORT = "#airport/";
const DRAW = `${AIRPORT}draw`;
const CUSTOM = `${AIRPORT}custom`;

/** The page named by the address's `#`, the airport unless it names another. */
export function pageOf(hash: string): Page {
  return PAGES.find((p) => p.hash === hash)?.hash ?? "#airport";
}

/** The address of the airport with this three-letter code. */
export const addressOf = (code: string): string => AIRPORT + code.toLowerCase();

/** Whether the address asks for one airport, known or not. */
export const asksForAirport = (hash: string): boolean => hash.startsWith(AIRPORT);

/** The address of the page that draws the design with this code, or the one it opens on. */
export const drawingAddress = (code?: string): string => (code === undefined ? DRAW : `${DRAW}/${code}`);

/** The address that plays the design with this code. */
export const designAddress = (code: string): string => `${CUSTOM}/${code}`;

/** A design that an address asks for. */
export interface DesignAsked {
  /** Whether to play it, not to draw it. */
  playing: boolean;
  /** What the address has for its code, which may be of no design. */
  code: string | undefined;
}

/** The design that the address asks for, if it asks for one. */
export function designAt(hash: string): DesignAsked | undefined {
  const address = hash.toLowerCase();
  const start = [DRAW, CUSTOM].find((s) => address === s || address.startsWith(`${s}/`));
  if (start === undefined) return undefined;
  return { playing: start === CUSTOM, code: address.slice(start.length + 1) || undefined };
}

/** The one of `airports` that the address asks for, if there is one. */
export function airportAt<A extends { code: string }>(hash: string, airports: readonly A[]): A | undefined {
  return airports.find((a) => addressOf(a.code) === hash.toLowerCase());
}

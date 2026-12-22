/** The pages of the app, each at its own `#` address. */
export const PAGES = [
  { hash: "#airport", label: "Airport" },
  { hash: "#runways", label: "Runway timeline" },
  { hash: "#replicas", label: "Replica view" },
  { hash: "#live", label: "Live (debug)" },
] as const;
export type Page = (typeof PAGES)[number]["hash"];

/** The page named by the address's `#`, the airport unless it names another. */
export function pageOf(hash: string): Page {
  return PAGES.find((p) => p.hash === hash)?.hash ?? "#airport";
}

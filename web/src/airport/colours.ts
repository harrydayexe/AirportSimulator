// The look of the airport page's scene (design/phase-3-3-isometric-front-end.md, section 4).

import { AreaKind, GroundKind, LineKind } from "../wasm/airport_play_wasm.js";

/** The airport's own grass, and where the land round it is sand. */
export const GRASS = "#b7c79c";
export const DRY_GRASS = "#d9cfae";
export const TARMAC = "#a3a8ab";
export const RUNWAY = "#5b6068";
export const MARKINGS = "#eef0ee";
export const WALLS = "#cfe0e8";
export const ROOFS = "#f7f5ef";
export const RUNWAY_CLOSED = "#b8493d";
export const RUNWAY_INSPECTED = "#c9912f";
export const CLOSED_GATE = "#8b9194";
export const RAIN = "#dfe8ee";

// The land round an airport is paler than the airfield, which stays the subject.

const WATER = "#a9c9d6";
const CITY = "#d9d5ca";
const HOUSES = "#dcd8cd";

/** What covers the ground where nothing else does. */
export const GROUNDS: Record<GroundKind, string> = {
  [GroundKind.Fields]: "#c9d2a4",
  [GroundKind.City]: CITY,
  [GroundKind.Houses]: HOUSES,
  [GroundKind.Sand]: "#e3d6b8",
  [GroundKind.Sea]: WATER,
  [GroundKind.Trees]: "#a9bd8d",
};

export const AREAS: Record<AreaKind, string> = {
  [AreaKind.Water]: WATER,
  [AreaKind.Land]: "#cbd1ae",
  [AreaKind.Hills]: "#a3b98a",
  [AreaKind.Marsh]: "#b9c4a0",
  [AreaKind.Woods]: "#9db884",
  [AreaKind.Houses]: HOUSES,
  [AreaKind.City]: CITY,
  [AreaKind.Works]: "#cfcbc4",
};

export const LINES: Record<LineKind, string> = {
  [LineKind.River]: WATER,
  [LineKind.Railway]: "#6f6a66",
  [LineKind.Road]: "#b9b6ae",
  [LineKind.Motorway]: "#8f9aa3",
};

/** Houses, blocks and trees, a little lighter or darker than what they stand on. */
export const SCATTERED = { house: "#ebe6da", block: "#e6e3da", tree: "#8fac76" } as const;

/** How much of its colour tarmac keeps when wet. */
export const WET = 0.72;

export const BODY = "#f7f5ef";
export const WINGS = "#dde2e4";
export const ENGINES = "#aab3b8";
export const WINDOWS = "#37424b";

/** Eight invented tail colours, by `livery`. No real airline's. */
export const LIVERIES = [
  "#2f5d9b", // blue
  "#d9622b", // orange
  "#2e8b72", // sea green
  "#8a3f8f", // purple
  "#c23b4b", // red
  "#e0ac2b", // yellow
  "#4aa3c7", // sky
  "#5d6b2f", // olive
];

export const RING_MAYDAY = "#d4282b";
export const RING_PAN_PAN = "#f0a020";
export const RING_SELECTED = "#1f6fd6";

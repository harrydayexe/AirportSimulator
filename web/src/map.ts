// The airport from above on a 2D canvas: the debug page's picture, and the
// airport page's small map. Turning decimetres and tenths of a degree into
// pixels and radians is drawing; everything else comes from the session.
import { Phase } from "./wasm/airport_play_wasm.js";
import {
  type Aircraft,
  type Frame,
  type PlainAirfield,
  type PlainLayout,
  FLAG_DELAYED,
  FLAG_MAYDAY,
  FLAG_PAN_PAN,
} from "./live";

/** A colour for each phase, by number. */
export const PHASE_COLOURS = [
  "#7a8ce0", // Inbound
  "#a970d6", // Holding
  "#2a78d6", // Approach
  "#d03b3b", // GoAround
  "#1f9bb5", // Rollout
  "#2f8a4c", // TaxiIn
  "#c9a227", // WaitingForGate
  "#898781", // AtGate
  "#6c6b66", // AtStand
  "#b8741a", // Pushback
  "#eb6834", // TaxiOut
  "#e0a030", // HoldingShort
  "#c4448f", // TakeOffRoll
  "#8f4fc4", // Climb
  "#5a5a5a", // Diverting
  "#a02020", // Stopped
];

/** What the map draws. */
export interface MapPicture {
  layout: PlainLayout;
  airfield: PlainAirfield;
  frame: Frame;
  roster: Map<number, Aircraft>;
}

/** A canvas ready to draw on, with a box of decimetres fitted to it. */
interface Sheet {
  ctx: CanvasRenderingContext2D;
  px: (x: number) => number;
  py: (y: number) => number;
  scale: number;
  ink: string;
  muted: string;
}

/** The west, south, east and north edges of a box of decimetres. */
type Box = [number, number, number, number];

const RED = "#d03b3b";
const AMBER = "#e0a030";
const GREEN = "#2f8a4c";

/** Clears `canvas` and fits the box to it. */
function sheet(
  canvas: HTMLCanvasElement,
  [minX, minY, maxX, maxY]: Box,
  ground: string | undefined = undefined,
): Sheet | undefined {
  const ctx = canvas.getContext("2d");
  if (!ctx) return undefined;
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const style = getComputedStyle(canvas);
  ctx.fillStyle = ground ?? (style.getPropertyValue("--surface-1") || "#fff");
  ctx.fillRect(0, 0, w, h);
  const scale = Math.min(w / (maxX - minX), h / (maxY - minY));
  const offX = (w - (maxX - minX) * scale) / 2;
  const offY = (h - (maxY - minY) * scale) / 2;
  return {
    ctx,
    px: (x) => offX + (x - minX) * scale,
    py: (y) => offY + (maxY - y) * scale,
    scale,
    ink: style.getPropertyValue("--text-primary") || "#000",
    muted: style.getPropertyValue("--text-muted") || "#888",
  };
}

/** Runways: grey when open, red when closed or inspected. */
function drawRunways({ ctx, px, py, scale }: Sheet, { layout, airfield }: MapPicture, leastWidth: number): void {
  layout.runways.forEach((r, i) => {
    const state = airfield.runways[i];
    const closed = state?.closedUntilS !== undefined || state?.inspectionUntilS !== undefined;
    ctx.strokeStyle = closed ? RED : "#55544f";
    ctx.lineWidth = Math.max(leastWidth, r.widthDm * scale);
    ctx.beginPath();
    ctx.moveTo(px(r.lowX), py(r.lowY));
    ctx.lineTo(px(r.highX), py(r.highY));
    ctx.stroke();
  });
}

function circle(ctx: CanvasRenderingContext2D, x: number, y: number, radius: number): void {
  ctx.beginPath();
  ctx.arc(x, y, radius, 0, 2 * Math.PI);
}

/** The ring planes wait on, faintly. */
function drawRing({ ctx, px, py, scale, muted }: Sheet, { ring }: PlainLayout): void {
  ctx.save();
  ctx.globalAlpha = 0.45;
  ctx.strokeStyle = muted;
  ctx.lineWidth = 1;
  circle(ctx, px(ring.x), py(ring.y), ring.radius * scale);
  ctx.stroke();
  ctx.restore();
}

/** One aircraft: a dot coloured by phase, a tick along its heading, and a ring in an emergency. */
function drawAircraft({ ctx, px, py, ink }: Sheet, frame: Frame, row: number, radius: number): void {
  const x = px(frame.x[row]!);
  const y = py(frame.y[row]!);
  const radians = (frame.heading[row]! / 10) * (Math.PI / 180);
  const tick = radius * 2.5;
  const colour = PHASE_COLOURS[frame.phase[row]!] ?? ink;
  ctx.strokeStyle = colour;
  ctx.lineWidth = radius / 2;
  ctx.beginPath();
  ctx.moveTo(x, y);
  ctx.lineTo(x + tick * Math.sin(radians), y - tick * Math.cos(radians));
  ctx.stroke();
  ctx.fillStyle = colour;
  circle(ctx, x, y, radius);
  ctx.fill();
  const flag = frame.flags[row]!;
  if (flag & (FLAG_PAN_PAN | FLAG_MAYDAY)) {
    ctx.strokeStyle = flag & FLAG_MAYDAY ? RED : AMBER;
    ctx.lineWidth = 2;
    circle(ctx, x, y, radius + 3);
    ctx.stroke();
  }
}

function drawTaxiways({ ctx, px, py }: Sheet, { taxiOffsets, taxiPoints }: PlainLayout): void {
  for (let line = 0; line + 1 < taxiOffsets.length; line++) {
    ctx.beginPath();
    for (let p = taxiOffsets[line]!; p < taxiOffsets[line + 1]!; p++) {
      ctx.lineTo(px(taxiPoints[2 * p]!), py(taxiPoints[2 * p + 1]!));
    }
    ctx.stroke();
  }
}

/** Draws an airport's runways and taxiways alone, flat, in these colours. */
export function drawPlan(
  canvas: HTMLCanvasElement,
  layout: PlainLayout,
  { ground, taxiway, runway }: { ground: string; taxiway: string; runway: string },
): void {
  const { groundMinX, groundMinY, groundMaxX, groundMaxY } = layout;
  const page = sheet(canvas, [groundMinX, groundMinY, groundMaxX, groundMaxY], ground);
  if (!page) return;
  const { ctx, px, py, scale } = page;
  ctx.strokeStyle = taxiway;
  ctx.lineWidth = Math.max(1, layout.taxiwayWidthDm * scale);
  drawTaxiways(page, layout);
  ctx.strokeStyle = runway;
  for (const r of layout.runways) {
    ctx.lineWidth = Math.max(2, r.widthDm * scale);
    ctx.beginPath();
    ctx.moveTo(px(r.lowX), py(r.lowY));
    ctx.lineTo(px(r.highX), py(r.highY));
    ctx.stroke();
  }
}

/** Draws the layout and the aircraft of the frame now: the ground alone, or the whole scene. */
export function drawMap(canvas: HTMLCanvasElement, picture: MapPicture, ground: boolean): void {
  const { layout: l, airfield, frame, roster } = picture;
  const page = ground
    ? sheet(canvas, [l.groundMinX, l.groundMinY, l.groundMaxX, l.groundMaxY])
    : sheet(canvas, [l.minX, l.minY, l.maxX, l.maxY]);
  if (!page) return;
  const { ctx, px, py, ink, muted } = page;

  ctx.strokeStyle = muted;
  ctx.lineWidth = 1;
  drawTaxiways(page, l);

  drawRunways(page, picture, 3);
  ctx.font = "11px system-ui, sans-serif";
  l.runways.forEach((r, i) => {
    ctx.fillStyle = ink;
    ctx.fillText(r.low, px(r.lowX) + 4, py(r.lowY) - 4);
    ctx.fillText(r.high, px(r.highX) + 4, py(r.highY) - 4);
    const end = airfield.runways[i]?.activeEnd;
    if (!end) return;
    const [x, y] = end === r.low ? [r.lowX, r.lowY] : [r.highX, r.highY];
    ctx.fillStyle = GREEN;
    circle(ctx, px(x), py(y), 4);
    ctx.fill();
  });

  // Buildings.
  ctx.strokeStyle = muted;
  ctx.lineWidth = 1;
  for (const { corners } of l.buildings) {
    ctx.beginPath();
    for (const [x, y] of corners) ctx.lineTo(px(x), py(y));
    ctx.closePath();
    ctx.stroke();
  }

  // Stands and terminals.
  ctx.fillStyle = muted;
  for (const t of l.terminals) {
    for (const s of t.stands) ctx.fillRect(px(s.x) - 2, py(s.y) - 2, 4, 4);
    ctx.fillStyle = ink;
    ctx.fillText(t.name, px(t.x) + 6, py(t.y) + 4);
    ctx.fillStyle = muted;
  }
  for (const s of l.remoteStands) ctx.strokeRect(px(s.x) - 2, py(s.y) - 2, 4, 4);

  drawRing(page, l);

  ctx.font = "10px system-ui, sans-serif";
  for (let i = 0; i < frame.ids.length; i++) {
    drawAircraft(page, frame, i, 4);
    // Parked aircraft go unlabelled, or the stands would be unreadable.
    if (frame.phase[i] === Phase.AtGate || frame.phase[i] === Phase.AtStand) continue;
    ctx.fillStyle = frame.flags[i]! & FLAG_DELAYED ? RED : ink;
    ctx.fillText(roster.get(frame.ids[i]!)?.flight ?? String(frame.ids[i]), px(frame.x[i]!) + 6, py(frame.y[i]!) - 6);
  }
}

/** A plane on the airspace map, and where, in pixels. */
export interface MapSpot {
  id: number;
  x: number;
  y: number;
}

/**
 * Draws the runways, the holding ring and the planes in the air, over the
 * whole scene, with a ring round the `selected` one. Returns where each is.
 */
export function drawAirspace(canvas: HTMLCanvasElement, picture: MapPicture, selected: number | undefined): MapSpot[] {
  const { layout: l, frame } = picture;
  const page = sheet(canvas, [l.minX, l.minY, l.maxX, l.maxY]);
  if (!page) return [];
  const { ctx, px, py, ink } = page;
  drawRunways(page, picture, 2.5);
  drawRing(page, l);
  const spots: MapSpot[] = [];
  for (let i = 0; i < frame.ids.length; i++) {
    if (frame.z[i]! === 0) continue;
    drawAircraft(page, frame, i, 2.5);
    const spot = { id: frame.ids[i]!, x: px(frame.x[i]!), y: py(frame.y[i]!) };
    spots.push(spot);
    if (spot.id !== selected) continue;
    ctx.strokeStyle = ink;
    ctx.lineWidth = 1.5;
    circle(ctx, spot.x, spot.y, 9);
    ctx.stroke();
  }
  return spots;
}

// The airport from above on a 2D canvas: the debug page's picture. Turning
// decimetres and tenths of a degree into pixels and radians is drawing;
// everything else comes from the session.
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
];

/** What the map draws. */
export interface MapPicture {
  layout: PlainLayout;
  airfield: PlainAirfield;
  frame: Frame;
  roster: Map<number, Aircraft>;
}

/** Draws the layout and the aircraft of the frame now: the ground alone, or the whole scene. */
export function drawMap(canvas: HTMLCanvasElement, { layout: l, airfield, frame, roster }: MapPicture, ground: boolean) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const style = getComputedStyle(canvas);
  const paper = style.getPropertyValue("--surface-1") || "#fff";
  const ink = style.getPropertyValue("--text-primary") || "#000";
  const muted = style.getPropertyValue("--text-muted") || "#888";
  ctx.fillStyle = paper;
  ctx.fillRect(0, 0, w, h);

  // The box to fit: the whole scene, or the ground alone.
  const [minX, minY, maxX, maxY] = ground
    ? [l.groundMinX, l.groundMinY, l.groundMaxX, l.groundMaxY]
    : [l.minX, l.minY, l.maxX, l.maxY];
  const scale = Math.min(w / (maxX - minX), h / (maxY - minY));
  const offX = (w - (maxX - minX) * scale) / 2;
  const offY = (h - (maxY - minY) * scale) / 2;
  const px = (x: number) => offX + (x - minX) * scale;
  const py = (y: number) => offY + (maxY - y) * scale;

  // Taxi lines.
  ctx.strokeStyle = muted;
  ctx.lineWidth = 1;
  for (let line = 0; line + 1 < l.taxiOffsets.length; line++) {
    ctx.beginPath();
    for (let p = l.taxiOffsets[line]!; p < l.taxiOffsets[line + 1]!; p++) {
      const x = px(l.taxiPoints[2 * p]!);
      const y = py(l.taxiPoints[2 * p + 1]!);
      if (p === l.taxiOffsets[line]) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();
  }

  // Runways: grey when open, red when closed, with the active end marked.
  l.runways.forEach((r, i) => {
    const state = airfield.runways[i];
    const closed = state?.closedUntilS !== undefined || state?.inspectionUntilS !== undefined;
    ctx.strokeStyle = closed ? "#d03b3b" : "#55544f";
    ctx.lineWidth = Math.max(3, r.widthDm * scale);
    ctx.beginPath();
    ctx.moveTo(px(r.lowX), py(r.lowY));
    ctx.lineTo(px(r.highX), py(r.highY));
    ctx.stroke();
    ctx.fillStyle = ink;
    ctx.font = "11px system-ui, sans-serif";
    ctx.fillText(r.low, px(r.lowX) + 4, py(r.lowY) - 4);
    ctx.fillText(r.high, px(r.highX) + 4, py(r.highY) - 4);
    if (state?.activeEnd) {
      const [x, y] = state.activeEnd === r.low ? [r.lowX, r.lowY] : [r.highX, r.highY];
      ctx.fillStyle = "#2f8a4c";
      ctx.beginPath();
      ctx.arc(px(x), py(y), 4, 0, 2 * Math.PI);
      ctx.fill();
    }
  });

  // Buildings.
  ctx.strokeStyle = muted;
  for (const { footprint: b } of l.buildings) {
    ctx.strokeRect(px(b.minX), py(b.maxY), px(b.maxX) - px(b.minX), py(b.minY) - py(b.maxY));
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

  // Holding fixes.
  ctx.strokeStyle = muted;
  for (const f of l.fixes) {
    ctx.beginPath();
    ctx.arc(px(f.x), py(f.y), 3, 0, 2 * Math.PI);
    ctx.stroke();
  }

  // Aircraft: a dot coloured by phase, a tick along the heading, the flight.
  const { ids, x: xs, y: ys, heading: headings, phase: phases, flags } = frame;
  ctx.font = "10px system-ui, sans-serif";
  for (let i = 0; i < ids.length; i++) {
    const x = px(xs[i]!);
    const y = py(ys[i]!);
    const radians = (headings[i]! / 10) * (Math.PI / 180);
    ctx.strokeStyle = PHASE_COLOURS[phases[i]!] ?? ink;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + 10 * Math.sin(radians), y - 10 * Math.cos(radians));
    ctx.stroke();
    ctx.fillStyle = PHASE_COLOURS[phases[i]!] ?? ink;
    ctx.beginPath();
    ctx.arc(x, y, 4, 0, 2 * Math.PI);
    ctx.fill();
    const flag = flags[i]!;
    if (flag & (FLAG_PAN_PAN | FLAG_MAYDAY)) {
      ctx.strokeStyle = flag & FLAG_MAYDAY ? "#d03b3b" : "#e0a030";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.arc(x, y, 7, 0, 2 * Math.PI);
      ctx.stroke();
    }
    // Parked aircraft go unlabelled, or the stands would be unreadable.
    if (phases[i] === Phase.AtGate || phases[i] === Phase.AtStand) continue;
    ctx.fillStyle = flag & FLAG_DELAYED ? "#d03b3b" : ink;
    ctx.fillText(roster.get(ids[i]!)?.flight ?? String(ids[i]), x + 6, y - 6);
  }
}

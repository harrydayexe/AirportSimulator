/** How near the pointer a plane must be for a click to pick it, in pixels. */
export const PICK_PIXELS = 24;

/** Whichever of `count` points is nearest to (`x`, `y`) and near enough to pick. */
export function nearest(
  count: number,
  at: (row: number) => { x: number; y: number },
  x: number,
  y: number,
): number | undefined {
  let best: number | undefined;
  let bestDistance = PICK_PIXELS;
  for (let row = 0; row < count; row++) {
    const p = at(row);
    const distance = Math.hypot(p.x - x, p.y - y);
    if (distance <= bestDistance) {
      best = row;
      bestDistance = distance;
    }
  }
  return best;
}

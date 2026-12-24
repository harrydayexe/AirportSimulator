/** A generator of numbers from 0 to 1 that gives the same ones every time, for scattering what is only to be looked at. */
export function scatterer(): () => number {
  let seed = 1;
  return () => {
    seed = (seed * 16_807) % 2_147_483_647;
    return seed / 2_147_483_647;
  };
}

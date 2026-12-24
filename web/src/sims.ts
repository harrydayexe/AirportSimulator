/**
 * The seeds a test that plays whole simulations tries: only the last of
 * `all`, or every one with `SIMS=1` set, as `just sims-web` does.
 */
export function seedsToPlay<Run>(all: readonly Run[]): Run[] {
  return process.env.SIMS ? [...all] : all.slice(-1);
}

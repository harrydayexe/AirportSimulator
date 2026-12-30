const MAX_SEED = 2n ** 64n - 1n;

/** The seed typed in, or `undefined` if it is not a whole number from 0 to 2^64 - 1. */
export function parseSeed(text: string): bigint | undefined {
  if (!/^\d{1,20}$/.test(text)) return undefined;
  const seed = BigInt(text);
  return seed <= MAX_SEED ? seed : undefined;
}

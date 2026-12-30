// Stands in for `extraPages.ts` in a demo build, which has the airport page and nothing else.
import type * as Full from "./extraPages";

export const EXTRA_PAGES: typeof Full.EXTRA_PAGES = [];

export const ExtraPages: typeof Full.ExtraPages = () => null;

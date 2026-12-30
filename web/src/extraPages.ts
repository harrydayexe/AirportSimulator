// The pages beside the airport page, for whoever works on the simulator. Imported as `#extra-pages`,
// which a demo build (`just web-build-demo`) resolves to `extraPages.demo.ts` instead, so that none
// of their code, nor the replicas' wasm bundle, is in it.
import { type ComponentType, lazy } from "react";
import type { Page } from "./pages";

export interface ExtraPage {
  hash: "#runways" | "#replicas" | "#live";
  label: string;
}

export interface ExtraPagesProps {
  /** The page showing, which may be the airport page. */
  page: Page;
  /** Whether the live session's wasm bundle can be used. */
  playReady: boolean;
  /** Why that bundle didn't load, if it didn't. */
  loadError: string | undefined;
}

export const EXTRA_PAGES: readonly ExtraPage[] = [
  { hash: "#runways", label: "Runway timeline" },
  { hash: "#replicas", label: "Replica view" },
  { hash: "#live", label: "Live (debug)" },
];

// Loaded on its own because these pages import the airport page's parts, which import this file.
export const ExtraPages: ComponentType<ExtraPagesProps> = lazy(() => import("./ExtraViews"));

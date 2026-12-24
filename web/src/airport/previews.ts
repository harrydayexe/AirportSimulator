// Pictures of the airports to choose from: the scene of each, drawn once
// without planes and copied to a small canvas of its own.
import type { WebGLRenderer } from "three";
import type { Frame, PlainLayout } from "../live";
import { drawPlan } from "../map";
import { GRASS, RUNWAY, TARMAC } from "./colours";
import { AirportScene, rendererFor } from "./scene";

/** The size each is drawn at, in pixels of the page: larger than a card, so that it stays sharp. */
const SIZE = { width: 400, height: 250 };

const NO_PLANES: Frame = {
  ids: new Uint32Array(),
  x: new Int32Array(),
  y: new Int32Array(),
  z: new Int32Array(),
  heading: new Uint16Array(),
  phase: new Uint8Array(),
  flags: new Uint8Array(),
};

/** Draws one airport after another with one renderer, because browsers limit how many a page may have. */
export class Previewer {
  private readonly easel = document.createElement("canvas");
  private readonly renderer: WebGLRenderer | undefined;

  constructor() {
    const { width, height } = SIZE;
    this.easel.setAttribute("aria-hidden", "true");
    this.easel.style.cssText = `position: fixed; left: -${2 * width}px; width: ${width}px; height: ${height}px`;
    document.body.append(this.easel);
    try {
      this.renderer = rendererFor(this.easel);
    } catch {
      this.renderer = undefined;
    }
  }

  /** Draws the airport of `layout` on `canvas`: as the scene shows it, or as a flat plan without WebGL. */
  draw(layout: PlainLayout, canvas: HTMLCanvasElement): void {
    if (!this.renderer) {
      drawPlan(canvas, layout, { ground: GRASS, taxiway: TARMAC, runway: RUNWAY });
      return;
    }
    const scene = new AirportScene(this.easel, layout, this.renderer);
    scene.update(NO_PLANES, new Map());
    canvas.width = this.easel.width;
    canvas.height = this.easel.height;
    canvas.getContext("2d")?.drawImage(this.easel, 0, 0);
    scene.dispose();
  }

  dispose(): void {
    this.renderer?.dispose();
    this.renderer?.forceContextLoss();
    this.easel.remove();
  }
}

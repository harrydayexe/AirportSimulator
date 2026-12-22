// The scene's camera: a fixed slanting view that pans and zooms but never
// turns, and glides between its named views.
import { MOUSE, OrthographicCamera, TOUCH, Vector3 } from "three";
import { MapControls } from "three/addons/controls/MapControls.js";

/** The parts of the airport the buttons go to. */
export type View = "airport" | "gates" | "runway";

/** A box on the ground to show, in units, and how tall what stands on it is. */
export interface Box {
  minX: number;
  minZ: number;
  maxX: number;
  maxZ: number;
  height: number;
}

/** Pixels at each edge of the canvas that controls cover. */
export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

const FROM_TARGET = new Vector3(300, 480, 560);
const GLIDE_MS = 500;
const MAX_ZOOM = 14;
const MARGIN = 1.04;

const eased = (t: number) => t * t * (3 - 2 * t);

export class SceneCamera {
  readonly camera = new OrthographicCamera(-1, 1, 1, -1, 1, 6_000);
  private readonly controls: MapControls;
  private readonly right = new Vector3();
  private readonly up = new Vector3();
  insets: Insets = { top: 0, right: 0, bottom: 0, left: 0 };
  private size = { width: 1, height: 1 };
  /** Where this class last put the view, to notice when the user has moved it. */
  private readonly placed = new Vector3();
  private placedZoom = 1;
  private readonly before = new Vector3();
  /** The box last gone to, until the user moves the view. */
  private showing: Box | undefined;
  private glide: { from: Vector3; to: Vector3; fromZoom: number; toZoom: number; startMs: number } | undefined;

  constructor(
    canvas: HTMLCanvasElement,
    private readonly bounds: Box,
    private readonly still: () => boolean,
  ) {
    this.camera.position.copy(FROM_TARGET);
    this.camera.lookAt(0, 0, 0);
    this.camera.updateMatrixWorld();
    this.camera.matrixWorld.extractBasis(this.right, this.up, new Vector3());
    this.controls = new MapControls(this.camera, canvas);
    this.controls.enableRotate = false;
    this.controls.enableDamping = false;
    this.controls.zoomToCursor = true;
    this.controls.maxZoom = MAX_ZOOM;
    this.controls.mouseButtons = { LEFT: MOUSE.PAN, MIDDLE: MOUSE.DOLLY, RIGHT: MOUSE.PAN };
    this.controls.touches = { ONE: TOUCH.PAN, TWO: TOUCH.DOLLY_PAN };
    this.controls.addEventListener("start", this.stopGliding);
  }

  private readonly stopGliding = () => {
    if (this.glide) this.showing = undefined;
    this.glide = undefined;
  };

  /** Fits the canvas's new size, keeping a view that is still showing in place. */
  resize(width: number, height: number): void {
    this.size = { width, height };
    this.camera.left = -width / 2;
    this.camera.right = width / 2;
    this.camera.top = height / 2;
    this.camera.bottom = -height / 2;
    this.camera.updateProjectionMatrix();
    this.controls.minZoom = this.fit(this.bounds).zoom * 0.8;
    if (this.showing) this.jump(this.showing);
  }

  setInsets(insets: Insets): void {
    this.insets = insets;
    if (this.showing) this.jump(this.showing);
  }

  /** Goes to `box`: gliding there, or at once if the user prefers less motion. */
  show(box: Box, nowMs: number): void {
    this.showing = box;
    if (this.still()) {
      this.jump(box);
      return;
    }
    const { target, zoom } = this.fit(box);
    this.glide = {
      from: this.controls.target.clone(),
      to: target,
      fromZoom: this.camera.zoom,
      toZoom: zoom,
      startMs: nowMs,
    };
  }

  jump(box: Box): void {
    const { target, zoom } = this.fit(box);
    this.showing = box;
    this.glide = undefined;
    this.place(target, zoom);
  }

  /** Moves the view by pixels, or closer by a factor, as the arrow and plus keys do. */
  nudge(right: number, up: number, closer: number): void {
    this.showing = undefined;
    this.glide = undefined;
    const zoom = Math.min(MAX_ZOOM, Math.max(this.controls.minZoom, this.camera.zoom * closer));
    this.place(this.controls.target.clone().add(this.across(right, up, zoom)), zoom);
  }

  update(nowMs: number): void {
    if (this.glide) {
      const { from, to, fromZoom, toZoom, startMs } = this.glide;
      const t = eased(Math.min(1, Math.max(0, (nowMs - startMs) / GLIDE_MS)));
      this.place(from.clone().lerp(to, t), fromZoom * (toZoom / fromZoom) ** t);
      if (t >= 1) this.glide = undefined;
      return;
    }
    const { target } = this.controls;
    this.before.copy(target);
    const zoom = this.camera.zoom;
    this.controls.update();
    if (!this.before.equals(this.placed) || zoom !== this.placedZoom) this.showing = undefined;
    const x = Math.min(this.bounds.maxX, Math.max(this.bounds.minX, target.x));
    const z = Math.min(this.bounds.maxZ, Math.max(this.bounds.minZ, target.z));
    if (x !== target.x || z !== target.z) this.place(new Vector3(x, 0, z), this.camera.zoom);
  }

  dispose(): void {
    this.controls.removeEventListener("start", this.stopGliding);
    this.controls.dispose();
  }

  private place(target: Vector3, zoom: number): void {
    this.placed.copy(target);
    this.placedZoom = zoom;
    this.controls.target.copy(target);
    this.camera.position.copy(target).add(FROM_TARGET);
    this.camera.zoom = zoom;
    this.camera.updateProjectionMatrix();
    this.camera.updateMatrixWorld();
  }

  /** The move over the ground that shifts the picture by pixels right and up at `zoom`. */
  private across(right: number, up: number, zoom: number): Vector3 {
    const rise = FROM_TARGET.y / FROM_TARGET.length();
    const away = new Vector3(-FROM_TARGET.x, 0, -FROM_TARGET.z).normalize();
    return this.right
      .clone()
      .multiplyScalar(right / zoom)
      .add(away.multiplyScalar(up / zoom / rise));
  }

  /** The middle and zoom that fill what the controls leave free with `box`. */
  private fit({ minX, minZ, maxX, maxZ, height }: Box): { target: Vector3; zoom: number } {
    const centre = new Vector3((minX + maxX) / 2, 0, (minZ + maxZ) / 2);
    let [wide, tall] = [0, 0];
    for (const x of [minX, maxX]) {
      for (const z of [minZ, maxZ]) {
        for (const y of [0, height]) {
          const corner = new Vector3(x, y, z).sub(centre);
          wide = Math.max(wide, Math.abs(corner.dot(this.right)));
          tall = Math.max(tall, Math.abs(corner.dot(this.up)));
        }
      }
    }
    const { top, right, bottom, left } = this.insets;
    const free = {
      width: Math.max(100, this.size.width - left - right),
      height: Math.max(100, this.size.height - top - bottom),
    };
    const zoom = Math.min(MAX_ZOOM, free.width / (2 * wide * MARGIN), free.height / (2 * tall * MARGIN));
    const target = centre.add(this.across((right - left) / 2, (top - bottom) / 2, zoom));
    return { target, zoom };
  }
}

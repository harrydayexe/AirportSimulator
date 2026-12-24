// The scene's camera: a fixed slanting view that pans and zooms but never
// turns, and glides between its named views.
import { Box3, MOUSE, OrthographicCamera, TOUCH, Vector3 } from "three";
import { MapControls } from "three/addons/controls/MapControls.js";
import type { Spot } from "../live";
import { DM_PER_UNIT, turnedTo } from "./ground";

/** The parts of the airport the buttons go to. */
export type View = "airport" | "gates" | "runway";

/** Points on the ground to show, in decimetres, with the room to leave round them and how tall what stands there is, in units. */
export interface Sight {
  spots: Spot[];
  margin: number;
  height: number;
}

/** Pixels at each edge of the canvas that controls cover. */
export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

/** From what the camera looks at to the camera, in a view along east. */
const FROM_TARGET = { east: 300, up: 480, north: -560 } as const;
/** How far behind and in front of the camera there may be ground in the picture, in units. */
const NEARER = 5_000;
const FURTHER = 7_000;
const GLIDE_MS = 500;
const MAX_ZOOM = 14;
const MARGIN = 1.04;

const eased = (t: number) => t * t * (3 - 2 * t);

export class SceneCamera {
  readonly camera = new OrthographicCamera(-1, 1, 1, -1, -NEARER, FURTHER);
  private readonly controls: MapControls;
  private readonly fromTarget: Vector3;
  /** Which way over the ground is up in the picture. */
  private readonly away: Vector3;
  /** How much shorter that makes a way over the ground look. */
  private readonly rise: number;
  private readonly right = new Vector3();
  private readonly up = new Vector3();
  insets: Insets = { top: 0, right: 0, bottom: 0, left: 0 };
  private size = { width: 1, height: 1 };
  /** Where this class last put the view, to notice when the user has moved it. */
  private readonly placed = new Vector3();
  private placedZoom = 1;
  private readonly before = new Vector3();
  private readonly bounds = new Box3();
  /** What was last gone to, until the user moves the view. */
  private showing: Sight | undefined;
  private glide: { from: Vector3; to: Vector3; fromZoom: number; toZoom: number; startMs: number } | undefined;

  constructor(
    canvas: HTMLCanvasElement,
    /** Everything there is to see, which the view stays over. */
    private readonly whole: Sight,
    /** The bearing the picture is turned to. */
    viewDeg: number,
    private readonly still: () => boolean,
  ) {
    const [east, north] = turnedTo(viewDeg, [FROM_TARGET.east, FROM_TARGET.north]);
    this.fromTarget = new Vector3(east, FROM_TARGET.up, -north);
    this.away = new Vector3(-east, 0, north).normalize();
    this.rise = this.fromTarget.y / this.fromTarget.length();
    this.camera.position.copy(this.fromTarget);
    this.camera.lookAt(0, 0, 0);
    this.camera.updateMatrixWorld();
    this.camera.matrixWorld.extractBasis(this.right, this.up, new Vector3());
    const room = new Vector3(whole.margin, 0, whole.margin);
    this.bounds.setFromPoints(whole.spots.map(([x, y]) => new Vector3(x / DM_PER_UNIT, 0, -y / DM_PER_UNIT)));
    this.bounds.expandByVector(room);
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
    this.controls.minZoom = this.fit(this.whole).zoom * 0.8;
    if (this.showing) this.jump(this.showing);
  }

  setInsets(insets: Insets): void {
    this.insets = insets;
    if (this.showing) this.jump(this.showing);
  }

  /** Goes to `sight`: gliding there, or at once if the user prefers less motion. */
  show(sight: Sight, nowMs: number): void {
    this.showing = sight;
    if (this.still()) {
      this.jump(sight);
      return;
    }
    const { target, zoom } = this.fit(sight);
    this.glide = {
      from: this.controls.target.clone(),
      to: target,
      fromZoom: this.camera.zoom,
      toZoom: zoom,
      startMs: nowMs,
    };
  }

  jump(sight: Sight): void {
    const { target, zoom } = this.fit(sight);
    this.showing = sight;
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
    const { min, max } = this.bounds;
    const x = Math.min(max.x, Math.max(min.x, target.x));
    const z = Math.min(max.z, Math.max(min.z, target.z));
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
    this.camera.position.copy(target).add(this.fromTarget);
    this.camera.zoom = zoom;
    this.camera.updateProjectionMatrix();
    this.camera.updateMatrixWorld();
  }

  /** The move over the ground that shifts the picture by pixels right and up at `zoom`. */
  private across(right: number, up: number, zoom: number): Vector3 {
    return this.right
      .clone()
      .multiplyScalar(right / zoom)
      .addScaledVector(this.away, up / zoom / this.rise);
  }

  /** The middle and zoom that fill what the controls leave free with `sight`. */
  private fit({ spots, margin, height }: Sight): { target: Vector3; zoom: number } {
    const rights: number[] = [];
    const ups: number[] = [];
    const corner = new Vector3();
    for (const [x, y] of spots) {
      corner.set(x / DM_PER_UNIT, 0, -y / DM_PER_UNIT);
      rights.push(corner.dot(this.right));
      ups.push(corner.dot(this.up));
    }
    const [west, east] = [Math.min(...rights) - margin, Math.max(...rights) + margin];
    const low = Math.min(...ups) - margin * this.rise;
    const high = Math.max(...ups) + margin * this.rise + height * this.up.y;
    const { top, right, bottom, left } = this.insets;
    const free = {
      width: Math.max(100, this.size.width - left - right),
      height: Math.max(100, this.size.height - top - bottom),
    };
    const zoom = Math.min(MAX_ZOOM, free.width / ((east - west) * MARGIN), free.height / ((high - low) * MARGIN));
    const target = this.across((west + east) / 2, (low + high) / 2, 1).add(
      this.across((right - left) / 2, (top - bottom) / 2, zoom),
    );
    return { target, zoom };
  }
}

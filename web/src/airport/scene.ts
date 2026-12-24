// The airport page's scene, drawn with three.js. It takes the session's
// layout, airfield and frames as they are and knows nothing about React or
// the session. One unit is 10 m: east is +x, up is +y, north is -z.
import {
  AlwaysStencilFunc,
  BufferAttribute,
  BufferGeometry,
  Color,
  DirectionalLight,
  EqualStencilFunc,
  HemisphereLight,
  IncrementStencilOp,
  InstancedMesh,
  LineBasicMaterial,
  LineSegments,
  type Material,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshLambertMaterial,
  Quaternion,
  RingGeometry,
  Scene,
  Vector3,
  WebGLRenderer,
} from "three";
import {
  type Aircraft,
  type Frame,
  type PlainAirfield,
  type PlainLayout,
  type Spot,
  FLAG_MAYDAY,
  FLAG_PAN_PAN,
} from "../live";
import { Reason, type Shape, Surface, Visibility } from "../wasm/airport_play_wasm.js";
import { type Insets, SceneCamera, type Sight, type View } from "./camera";
import * as colours from "./colours";
import {
  DM_PER_UNIT,
  buildings,
  cross,
  markings,
  runway as runwayShape,
  shadowFall,
  standMark,
  tarmac,
} from "./ground";
import { SIZES, yawOf } from "./models";
import { scatterer } from "./random";
import { type Scattered, blockShape, land, placed, scatter, treeShape } from "./surroundings";
import { Planes, placeOf, scaleOf } from "./planes";

/** How high each flat layer lies, in units, so that none flickers against another. */
const LAYER = { land: 0.01, tarmac: 0.02, runway: 0.05, shadows: 0.09, paint: 0.07 } as const;

const DIM_MS = 1_000;
const STORM_LIGHT = 0.55;
const SKY_LIGHT = 1.5;
/** Makes flat ground exactly its own colour: a surface shows light divided by pi. */
const SUN_LIGHT = (Math.PI - SKY_LIGHT) * Math.hypot(1, ...shadowFall(0));
const MOST_PIXELS = 2;

const RAIN_LINES = 700;
/** How long a raindrop takes from the top of the canvas to the bottom. */
const RAIN_FALL_MS = 650;
const RINGS = 64;
const RING_LEAST_PIXELS = 15;
const PULSE_MS = 1_100;

/** The part of the canvas a point is at, in pixels from its top left. */
export interface Pixel {
  x: number;
  y: number;
}

/** What the last frame cost. */
export interface Cost {
  calls: number;
  triangles: number;
  geometries: number;
  textures: number;
}

/** What draws scenes on `canvas`. Throws if the browser cannot give it a WebGL context. */
export const rendererFor = (canvas: HTMLCanvasElement): WebGLRenderer =>
  new WebGLRenderer({ canvas, antialias: true, stencil: true });

export class AirportScene {
  private readonly renderer: WebGLRenderer;
  private readonly scene = new Scene();
  private readonly view: SceneCamera;
  private readonly sky = new HemisphereLight("#ffffff", "#cfd8bd", SKY_LIGHT);
  private readonly sun = new DirectionalLight("#fffaf0", SUN_LIGHT);
  private readonly materials: Material[] = [];
  private readonly tarmac: MeshLambertMaterial;
  private readonly runways: MeshLambertMaterial[];
  private readonly crosses: InstancedMesh;
  private readonly stands: InstancedMesh;
  private readonly rain: LineSegments;
  private readonly rings: InstancedMesh;
  private readonly planes: Planes;
  private readonly stillness = window.matchMedia("(prefers-reduced-motion: reduce)");
  private storm = false;
  private dim = 0;
  private lastMs = performance.now();
  private airfield: PlainAirfield | undefined;
  private selected: number | undefined;
  private readonly matrix = new Matrix4();
  private readonly position = new Vector3();
  private readonly turn = new Quaternion();
  private readonly size = new Vector3();
  private readonly ringColours = {
    mayday: new Color(colours.RING_MAYDAY),
    panPan: new Color(colours.RING_PAN_PAN),
    selected: new Color(colours.RING_SELECTED),
  };

  /**
   * Draws the airport of `layout` on `canvas`, with `lent`, a renderer for
   * that canvas that outlives the scene, or one of its own.
   *
   * Throws if the browser cannot give the canvas a WebGL context.
   */
  constructor(
    private readonly canvas: HTMLCanvasElement,
    readonly layout: PlainLayout,
    private readonly lent?: WebGLRenderer,
  ) {
    this.renderer = lent ?? rendererFor(canvas);
    const fall = shadowFall(layout.viewDeg);
    this.sun.position.set(-fall[0], 1, fall[1]).multiplyScalar(100);
    this.scene.add(this.sky, this.sun);

    const underAll = { vertexColors: true, depthTest: false, depthWrite: false };
    const ground = new Mesh(land(layout, LAYER.land), this.keep(new MeshLambertMaterial(underAll)));
    ground.renderOrder = -1;
    this.scene.add(ground);
    this.addScattered();
    this.tarmac = this.lambert(colours.TARMAC);
    this.scene.add(new Mesh(tarmac(layout, LAYER.tarmac), this.tarmac));
    this.runways = layout.runways.map((r) => {
      const material = this.lambert(colours.RUNWAY);
      this.scene.add(new Mesh(runwayShape(r, LAYER.runway), material));
      return material;
    });
    const paint = this.lambert(colours.MARKINGS);
    this.scene.add(new Mesh(markings(layout, LAYER.runway, LAYER.paint), paint));
    this.stands = this.addStands();
    this.crosses = new InstancedMesh(cross(LAYER.paint + 0.01), paint, Math.max(1, 2 * layout.runways.length));
    this.crosses.count = 0;
    this.crosses.frustumCulled = false;
    this.scene.add(this.crosses);

    const shadow = this.keep(
      new MeshBasicMaterial({
        color: "#1c2a1c",
        transparent: true,
        opacity: 0.26,
        depthWrite: false,
        stencilWrite: true,
        stencilFunc: EqualStencilFunc,
        stencilRef: 0,
        stencilZPass: IncrementStencilOp,
      }),
    );
    const shapes = buildings(layout, LAYER.shadows);
    if (shapes) {
      const shade = new Mesh(shapes.shadows, shadow);
      shade.renderOrder = 1;
      this.scene.add(
        new Mesh(shapes.walls, this.lambert(colours.WALLS)),
        new Mesh(shapes.roofs, this.lambert(colours.ROOFS)),
        shade,
      );
    }

    this.planes = new Planes(
      this.scene,
      {
        body: this.keep(new MeshLambertMaterial({ vertexColors: true })),
        tail: this.keep(new MeshLambertMaterial()),
        shadow,
      },
      LAYER.shadows,
      fall,
      layout.planePercent,
    );
    this.rain = this.addRain();
    this.rings = this.addRings();

    this.view = new SceneCamera(canvas, this.everything(), layout.viewDeg, () => this.stillness.matches);
    this.resize();
    this.view.jump(this.sightOf("airport"));
  }

  private keep<M extends Material>(material: M): M {
    this.materials.push(material);
    return material;
  }

  private lambert(colour: string): MeshLambertMaterial {
    return this.keep(new MeshLambertMaterial({ color: colour }));
  }

  /** Houses and trees round the airport, as copies of two shapes. */
  private addScattered(): void {
    const { surroundings, viewDeg } = this.layout;
    if (!surroundings) return;
    const all = scatter(surroundings);
    const add = (shape: BufferGeometry, things: Scattered[]) => {
      const mesh = new InstancedMesh(shape, this.lambert("#ffffff"), Math.max(1, things.length));
      mesh.count = things.length;
      things.forEach((thing, i) => {
        mesh.setMatrixAt(i, placed(thing, viewDeg));
        mesh.setColorAt(i, new Color(colours.SCATTERED[thing.kind]));
      });
      this.scene.add(mesh);
    };
    add(
      blockShape(),
      all.filter((thing) => thing.kind !== "tree"),
    );
    add(
      treeShape(),
      all.filter((thing) => thing.kind === "tree"),
    );
  }

  private addStands(): InstancedMesh {
    const stands = [...this.layout.terminals.flatMap((t) => t.stands), ...this.layout.remoteStands];
    const mesh = new InstancedMesh(standMark(LAYER.paint), this.lambert("#ffffff"), Math.max(1, stands.length));
    mesh.count = stands.length;
    mesh.frustumCulled = false;
    const open = new Color(colours.MARKINGS);
    stands.forEach((s, i) => {
      this.turn.setFromAxisAngle(new Vector3(0, 1, 0), yawOf(s.heading) - Math.PI / 2);
      this.position.set(s.x / DM_PER_UNIT, 0, -s.y / DM_PER_UNIT);
      mesh.setMatrixAt(i, this.matrix.compose(this.position, this.turn, this.size.set(1, 1, 1)));
      mesh.setColorAt(i, open);
    });
    this.scene.add(mesh);
    return mesh;
  }

  /** Slanting lines over the canvas, two canvases tall so that they can fall for ever. */
  private addRain(): LineSegments {
    const points: number[] = [];
    const random = scatterer();
    for (let i = 0; i < RAIN_LINES; i++) {
      const [x, y] = [random() - 0.5, random()];
      const length = 0.02 + random() * 0.03;
      for (const up of [0, 1]) points.push(x, y + up, 0, x + length * 0.12, y + up + length, 0);
    }
    const geometry = new BufferGeometry();
    geometry.setAttribute("position", new BufferAttribute(new Float32Array(points), 3));
    const material = this.keep(
      new LineBasicMaterial({ color: colours.RAIN, transparent: true, opacity: 0.55, depthTest: false }),
    );
    const rain = new LineSegments(geometry, material);
    rain.frustumCulled = false;
    rain.renderOrder = 5;
    rain.visible = false;
    this.scene.add(rain);
    return rain;
  }

  private addRings(): InstancedMesh {
    const material = this.keep(
      new MeshBasicMaterial({ transparent: true, depthTest: false, stencilFunc: AlwaysStencilFunc }),
    );
    const rings = new InstancedMesh(new RingGeometry(0.84, 1, 40), material, RINGS);
    rings.setColorAt(0, this.ringColours.selected);
    rings.count = 0;
    rings.frustumCulled = false;
    rings.renderOrder = 6;
    this.scene.add(rings);
    return rings;
  }

  /** Both ends of every runway. */
  private runwayEnds(): Spot[] {
    return this.layout.runways.flatMap((r): Spot[] => [
      [r.lowX, r.lowY],
      [r.highX, r.highY],
    ]);
  }

  /** Every end and corner of the taxiways. */
  private taxiCorners(): Spot[] {
    const flat = this.layout.taxiPoints;
    return Array.from({ length: flat.length / 2 }, (_, i): Spot => [flat[2 * i]!, flat[2 * i + 1]!]);
  }

  /** Everything on the ground. */
  private everything(): Sight {
    const { terminals, remoteStands } = this.layout;
    const stands = [...terminals.flatMap((t) => t.stands), ...remoteStands].map((s): Spot => [s.x, s.y]);
    return { spots: [...this.runwayEnds(), ...this.taxiCorners(), ...stands], margin: 30, height: 0 };
  }

  /** What each view shows: the field (with its taxiways, on open grass), the busiest terminal, or the approach end of a runway in use. */
  private sightOf(view: View): Sight {
    const l = this.layout;
    if (view === "gates") {
      const taken = l.terminals.map((_, i) => this.airfield?.gates[i]?.occupied.length ?? 0);
      const busiest = l.terminals[taken.indexOf(Math.max(...taken))]!;
      return { spots: busiest.stands.map((s): Spot => [s.x, s.y]), margin: 5, height: 1.4 };
    }
    if (view === "runway") {
      const used = this.airfield?.runways.findIndex((r) => r.activeEnd !== undefined) ?? -1;
      const r = l.runways[Math.max(0, used)]!;
      const low = this.airfield?.runways[used]?.activeEnd !== r.high;
      const [near, far]: [Spot, Spot] = low
        ? [
            [r.lowX, r.lowY],
            [r.highX, r.highY],
          ]
        : [
            [r.highX, r.highY],
            [r.lowX, r.lowY],
          ];
      const partWay: Spot = [near[0] + (far[0] - near[0]) * 0.22, near[1] + (far[1] - near[1]) * 0.22];
      return { spots: [near, partWay], margin: 26, height: 6 };
    }
    const paved = [...l.buildings.flatMap((b) => b.corners), ...l.aprons.flat()];
    const taxiways = l.surroundings ? [] : this.taxiCorners();
    return { spots: [...this.runwayEnds(), ...taxiways, ...paved], margin: 6, height: 0 };
  }

  setView(view: View): void {
    this.view.show(this.sightOf(view), performance.now());
  }

  /** Keeps the views clear of the controls over the canvas's edges. */
  setInsets(insets: Insets): void {
    this.view.setInsets(insets);
  }

  /** What the controls cover, as last set. */
  get insets(): Insets {
    return this.view.insets;
  }

  /** Moves the view by pixels, or closer by a factor. */
  nudge(right: number, up: number, closer: number): void {
    this.view.nudge(right, up, closer);
  }

  /** Marks the plane with this identifier, or none. */
  select(id: number | undefined): void {
    this.selected = id;
  }

  setAirfield(airfield: PlainAirfield): void {
    this.airfield = airfield;
    const wet = airfield.surface === Surface.Wet ? colours.WET : 1;
    this.tarmac.color.set(colours.TARMAC).multiplyScalar(wet);
    let crossed = 0;
    airfield.runways.forEach((state, i) => {
      const closed = state.closedUntilS !== undefined;
      const inspected = state.inspectionUntilS !== undefined;
      const colour = closed ? colours.RUNWAY_CLOSED : inspected ? colours.RUNWAY_INSPECTED : colours.RUNWAY;
      this.runways[i]?.color.set(colour).multiplyScalar(closed || inspected ? Math.sqrt(wet) : wet);
      const r = this.layout.runways[i];
      if (!r || !(closed || inspected)) return;
      for (const share of [0.09, 0.91]) {
        const x = r.lowX + (r.highX - r.lowX) * share;
        const y = r.lowY + (r.highY - r.lowY) * share;
        this.turn.setFromAxisAngle(new Vector3(0, 1, 0), Math.atan2(r.highY - r.lowY, r.highX - r.lowX));
        this.position.set(x / DM_PER_UNIT, 0, -y / DM_PER_UNIT);
        const scale = r.widthDm / 500;
        this.crosses.setMatrixAt(
          crossed++,
          this.matrix.compose(this.position, this.turn, this.size.set(scale, 1, scale)),
        );
      }
    });
    this.crosses.count = crossed;
    this.crosses.instanceMatrix.needsUpdate = true;
    this.colourStands(airfield);
    this.storm = airfield.groundStops.some((s) => s.reason === Reason.Storm);
  }

  /** Greys the stands of closed gates. */
  private colourStands(airfield: PlainAirfield): void {
    const [open, shut] = [new Color(colours.MARKINGS), new Color(colours.CLOSED_GATE)];
    let row = 0;
    this.layout.terminals.forEach((terminal, t) => {
      const last = airfield.gates[t]?.open ?? terminal.stands.length;
      terminal.stands.forEach((_, gate) => this.stands.setColorAt(row++, gate < last ? open : shut));
    });
    if (this.stands.instanceColor) this.stands.instanceColor.needsUpdate = true;
  }

  /** Whether planes cannot see far, for the haze over the canvas. */
  static foggy(airfield: PlainAirfield): boolean {
    return airfield.visibility === Visibility.Low;
  }

  /** Draws `frame`. */
  update(frame: Frame, roster: ReadonlyMap<number, Aircraft>): void {
    const now = performance.now();
    const elapsed = Math.min(250, now - this.lastMs);
    this.lastMs = now;
    this.view.update(now);
    this.planes.update(frame, roster, this.view.camera.zoom);
    this.ringPlanes(frame, roster, now);
    this.weather(elapsed, now);
    this.renderer.render(this.scene, this.view.camera);
  }

  private weather(elapsed: number, now: number): void {
    const towards = this.storm ? 1 : 0;
    const step = this.stillness.matches ? 1 : elapsed / DIM_MS;
    this.dim += Math.min(step, Math.max(-step, towards - this.dim));
    const light = 1 - (1 - STORM_LIGHT) * this.dim;
    this.sky.intensity = SKY_LIGHT * (1 - (1 - STORM_LIGHT) * 0.6 * this.dim);
    this.sun.intensity = SUN_LIGHT * light * (1 - 0.35 * this.dim);
    this.rain.visible = this.dim > 0.01;
    if (!this.rain.visible) return;
    const { camera } = this.view;
    const tall = (camera.top - camera.bottom) / camera.zoom;
    const wide = (camera.right - camera.left) / camera.zoom;
    const fallen = this.stillness.matches ? 0 : (now / RAIN_FALL_MS) % 1;
    this.position.set(0, -tall * (0.5 + fallen), -10).applyQuaternion(camera.quaternion);
    this.rain.position.copy(camera.position).add(this.position);
    this.rain.quaternion.copy(camera.quaternion);
    this.rain.scale.set(wide, tall, 1);
    (this.rain.material as LineBasicMaterial).opacity = 0.55 * this.dim;
  }

  /** Rings emergencies and the selected plane. */
  private ringPlanes(frame: Frame, roster: ReadonlyMap<number, Aircraft>, now: number): void {
    const pulse = this.stillness.matches ? 1 : 1 + 0.12 * Math.sin((now / PULSE_MS) * 2 * Math.PI);
    let count = 0;
    const ring = (row: number, colour: Color, grow: number) => {
      if (count >= RINGS) return;
      const shape = roster.get(frame.ids[row]!)?.shape;
      if (shape === undefined) return;
      const radius = (this.ringPixels(shape) / this.view.camera.zoom) * grow;
      placeOf(frame, row, this.position);
      this.rings.setMatrixAt(
        count,
        this.matrix.compose(this.position, this.view.camera.quaternion, this.size.set(radius, radius, radius)),
      );
      this.rings.setColorAt(count++, colour);
    };
    for (let i = 0; i < frame.ids.length; i++) {
      const flags = frame.flags[i]!;
      if (frame.ids[i] === this.selected) ring(i, this.ringColours.selected, 1.25);
      if (flags & FLAG_MAYDAY) ring(i, this.ringColours.mayday, pulse);
      else if (flags & FLAG_PAN_PAN) ring(i, this.ringColours.panPan, pulse);
    }
    this.rings.count = count;
    this.rings.instanceMatrix.needsUpdate = true;
    if (this.rings.instanceColor) this.rings.instanceColor.needsUpdate = true;
  }

  /** How many pixels from the middle of a plane of `shape` a ring round it is. */
  ringPixels(shape: Shape): number {
    const { zoom } = this.view.camera;
    const span = SIZES[shape].span * scaleOf(shape, this.layout.planePercent, zoom);
    return Math.max(span * 0.72 * zoom, RING_LEAST_PIXELS);
  }

  /** Where on the canvas the plane in `row` of `frame` is. */
  pixelOf(frame: Frame, row: number): Pixel {
    return this.pixel(placeOf(frame, row, this.position));
  }

  /** Where on the canvas the middle of runway `index` is, if there is one. */
  pixelOfRunway(index: number): Pixel | undefined {
    const r = this.layout.runways[index];
    if (!r) return undefined;
    return this.pixel(
      this.position.set((r.lowX + r.highX) / 2 / DM_PER_UNIT, 0, -(r.lowY + r.highY) / 2 / DM_PER_UNIT),
    );
  }

  /** Where on the canvas a point on the ground is, in decimetres. */
  pixelOfGround(x: number, y: number): Pixel {
    return this.pixel(this.position.set(x / DM_PER_UNIT, 0, -y / DM_PER_UNIT));
  }

  /** How far clockwise from straight up in the picture something on `bearingDeg` is, in degrees. */
  slantOf(bearingDeg: number): number {
    const here = this.pixelOfGround(0, 0);
    const bearing = (bearingDeg * Math.PI) / 180;
    const there = this.pixelOfGround(Math.sin(bearing) * 1e5, Math.cos(bearing) * 1e5);
    return (Math.atan2(there.x - here.x, here.y - there.y) * 180) / Math.PI;
  }

  private pixel(at: Vector3): Pixel {
    at.project(this.view.camera);
    return {
      x: ((at.x + 1) / 2) * this.canvas.clientWidth,
      y: ((1 - at.y) / 2) * this.canvas.clientHeight,
    };
  }

  /** Fits the picture to the canvas's size on the page. */
  resize(): void {
    const { clientWidth: width, clientHeight: height } = this.canvas;
    if (width === 0 || height === 0) return;
    this.renderer.setPixelRatio(Math.min(MOST_PIXELS, window.devicePixelRatio || 1));
    this.renderer.setSize(width, height, false);
    this.view.resize(width, height);
  }

  /** What the last frame took to draw. */
  cost(): Cost {
    const { render, memory } = this.renderer.info;
    return {
      calls: render.calls,
      triangles: render.triangles,
      geometries: memory.geometries,
      textures: memory.textures,
    };
  }

  /** Frees everything the scene holds on the graphics card. */
  dispose(): void {
    this.view.dispose();
    this.planes.dispose();
    this.scene.traverse((o) => {
      if (o instanceof InstancedMesh) o.dispose();
      if (o instanceof Mesh || o instanceof LineSegments) o.geometry.dispose();
    });
    this.scene.clear();
    for (const material of this.materials) material.dispose();
    this.sun.dispose();
    this.sky.dispose();
    if (!this.lent) this.renderer.dispose();
  }
}

// Every plane of the scene, drawn as many copies of five shapes: fifteen
// draw calls however many there are.
import {
  Color,
  DynamicDrawUsage,
  InstancedMesh,
  Matrix4,
  type Material,
  type Object3D,
  Quaternion,
  Vector3,
} from "three";
import type { Aircraft, Frame, Spot } from "../live";
import type { Shape } from "../wasm/airport_play_wasm.js";
import { LIVERIES } from "./colours";
import { DM_PER_UNIT } from "./ground";
import { type Model, SIZES, buildModel, yawOf } from "./models";

const FIRST_ROOM = 256;
const UP = new Vector3(0, 1, 0);
/** The fewest pixels a wingspan is drawn across, if that takes no more than `MOST_LARGER`. */
const LEAST_SPAN_PIXELS = 14;
const MOST_LARGER = 1.6;
/** The widest a plane is made, in units: any wider and it would touch the one at the next gate. */
const MOST_SPAN = 7.2;

/** The copies of one shape. */
interface Fleet {
  model: Model;
  body: InstancedMesh;
  tail: InstancedMesh;
  shadow: InstancedMesh;
  room: number;
  count: number;
}

export interface PlaneMaterials {
  body: Material;
  tail: Material;
  shadow: Material;
}

/** Where a plane's middle is, in units. */
export function placeOf(frame: Frame, row: number, to: Vector3): Vector3 {
  return to.set(frame.x[row]! / DM_PER_UNIT, frame.z[row]! / DM_PER_UNIT, -frame.y[row]! / DM_PER_UNIT);
}

/** How many times its size in `SIZES` a plane is drawn, where `percent` suits the airport and a unit is `zoom` pixels. */
export function scaleOf(shape: Shape, percent: number, zoom: number): number {
  const scale = percent / 100;
  const span = SIZES[shape].span * scale;
  const most = Math.max(1, Math.min(MOST_LARGER, MOST_SPAN / span));
  return scale * Math.min(most, Math.max(1, LEAST_SPAN_PIXELS / (span * zoom)));
}

export class Planes {
  private readonly fleets: Fleet[];
  private readonly colours = LIVERIES.map((c) => new Color(c));
  private readonly matrix = new Matrix4();
  private readonly position = new Vector3();
  private readonly turn = new Quaternion();
  private readonly size = new Vector3(1, 1, 1);

  constructor(
    private readonly parent: Object3D,
    private readonly materials: PlaneMaterials,
    private readonly shadowHeight: number,
    /** How far shadows fall for each unit of height, east and north. */
    private readonly fall: Spot,
    private readonly percent: number,
  ) {
    this.fleets = Object.keys(SIZES).map((shape) => {
      const model = buildModel(Number(shape));
      return { model, ...this.meshes(model, FIRST_ROOM), room: FIRST_ROOM, count: 0 };
    });
  }

  private meshes(model: Model, room: number): Pick<Fleet, "body" | "tail" | "shadow"> {
    const mesh = (geometry: Model["body"], material: Material, order: number) => {
      const m = new InstancedMesh(geometry, material, room);
      m.frustumCulled = false;
      m.renderOrder = order;
      m.count = 0;
      m.instanceMatrix.setUsage(DynamicDrawUsage);
      this.parent.add(m);
      return m;
    };
    const { body, tail, shadow } = this.materials;
    const meshes = {
      body: mesh(model.body, body, 2),
      tail: mesh(model.tail, tail, 2),
      shadow: mesh(model.shadow, shadow, 1),
    };
    for (let i = 0; i < room; i++) meshes.tail.setColorAt(i, this.colours[0]!);
    meshes.tail.instanceColor!.setUsage(DynamicDrawUsage);
    return meshes;
  }

  private remove({ body, tail, shadow }: Pick<Fleet, "body" | "tail" | "shadow">): void {
    for (const mesh of [body, tail, shadow]) {
      this.parent.remove(mesh);
      mesh.dispose();
    }
  }

  /** Draws the planes of `frame`, where a unit is `zoom` pixels. */
  update(frame: Frame, roster: ReadonlyMap<number, Aircraft>, zoom: number): void {
    const scales = this.fleets.map((_, shape) => scaleOf(shape, this.percent, zoom));
    for (const fleet of this.fleets) fleet.count = 0;
    for (let i = 0; i < frame.ids.length; i++) {
      const aircraft = roster.get(frame.ids[i]!);
      if (!aircraft) continue;
      const fleet = this.fleets[aircraft.shape]!;
      if (fleet.count === fleet.room) this.grow(fleet, frame.ids.length);
      const at = fleet.count++;
      const { position, matrix, turn, size } = this;
      turn.setFromAxisAngle(UP, yawOf(frame.heading[i]!));
      size.setScalar(scales[aircraft.shape]!);
      placeOf(frame, i, position);
      matrix.compose(position, turn, size);
      matrix.toArray(fleet.body.instanceMatrix.array, at * 16);
      matrix.toArray(fleet.tail.instanceMatrix.array, at * 16);
      const height = position.y;
      const [east, north] = this.fall;
      position.set(position.x + east * height, this.shadowHeight, position.z - north * height);
      matrix.compose(position, turn, size);
      matrix.toArray(fleet.shadow.instanceMatrix.array, at * 16);
      this.colours[aircraft.livery]!.toArray(fleet.tail.instanceColor!.array, at * 3);
    }
    for (const { body, tail, shadow, count } of this.fleets) {
      for (const mesh of [body, tail, shadow]) {
        mesh.count = count;
        mesh.instanceMatrix.needsUpdate = true;
      }
      tail.instanceColor!.needsUpdate = true;
    }
  }

  /** Makes room for at least `wanted` copies, keeping those already placed. */
  private grow(fleet: Fleet, wanted: number): void {
    let room = fleet.room;
    while (room < wanted) room *= 2;
    const old = { body: fleet.body, tail: fleet.tail, shadow: fleet.shadow };
    const grown = this.meshes(fleet.model, room);
    for (const part of ["body", "tail", "shadow"] as const) {
      grown[part].instanceMatrix.array.set(old[part].instanceMatrix.array);
    }
    grown.tail.instanceColor!.array.set(old.tail.instanceColor!.array);
    this.remove(old);
    Object.assign(fleet, grown, { room });
  }

  dispose(): void {
    for (const fleet of this.fleets) {
      this.remove(fleet);
      for (const geometry of Object.values(fleet.model)) geometry.dispose();
    }
  }
}

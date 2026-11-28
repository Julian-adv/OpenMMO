import type { ObjectDef, ObjectPlacement } from '../stores/editorStore'
import type { Position } from '../network/networkTypes'
import { shortestWrappedDeltaX } from '../terrain/world-wrap'

export function normalizeYaw(yaw: number): number {
  return ((yaw % 360) + 360) % 360
}

export interface Doorway {
  /** Door index: 0 is the entrance, side doors follow. */
  door: number
  leaves: { node: string; openDeg: number }[]
  ax: number
  az: number
  bx: number
  bz: number
}

/** World segments of an object's doors, as the server's `shelter::doorways`. */
export function doorwaysOf(
  placement: ObjectPlacement,
  def: Pick<ObjectDef, 'perimeter' | 'swingDoor' | 'sideDoors'>
): Doorway[] {
  const perimeter = def.perimeter
  if (!perimeter) return []
  const yaw = (placement.rotation * Math.PI) / 180
  const cos = Math.cos(yaw)
  const sin = Math.sin(yaw)
  const hw = perimeter.entranceWidth / 2
  const hd = perimeter.depth / 2
  const doors = [
    ...(def.swingDoor
      ? [{ door: 0, segment: [-hw, hd, hw, hd], leaves: def.swingDoor.leaves }]
      : []),
    ...(def.sideDoors ?? []).map((side, index) => ({
      door: index + 1,
      segment: side.segment,
      leaves: side.leaves,
    })),
  ]
  return doors.map(({ door, segment: [ax, az, bx, bz], leaves }) => ({
    door,
    leaves,
    ax: placement.x + ax * cos + az * sin,
    az: placement.z - ax * sin + az * cos,
    bx: placement.x + bx * cos + bz * sin,
    bz: placement.z - bx * sin + bz * cos,
  }))
}

/** A world XZ offset or direction in the placement's local frame. */
function toLocal(
  placement: ObjectPlacement,
  x: number,
  z: number
): [number, number] {
  const yaw = (placement.rotation * Math.PI) / 180
  const cos = Math.cos(yaw)
  const sin = Math.sin(yaw)
  return [x * cos - z * sin, x * sin + z * cos]
}

/** Where a point lies in a shelter: the perimeter, an annex by index, or outside. */
export function shelterRoomAt(
  point: Position,
  placement: ObjectPlacement,
  perimeter: NonNullable<ObjectDef['perimeter']>,
  annexes: NonNullable<ObjectDef['annexes']> = []
): 'perimeter' | number | null {
  const [x, z] = toLocal(
    placement,
    shortestWrappedDeltaX(placement.x, point.x),
    point.z - placement.z
  )
  const y = point.y - placement.y
  if (y <= -0.3) return null
  if (
    Math.abs(x) < perimeter.width / 2 &&
    Math.abs(z) < perimeter.depth / 2 &&
    y < perimeter.height
  )
    return 'perimeter'
  const annex = annexes.findIndex(
    (a) =>
      x > a.x[0] &&
      x < a.x[1] &&
      z > a.z[0] &&
      z < a.z[1] &&
      y < (a.height ?? perimeter.height)
  )
  return annex < 0 ? null : annex
}

export function isInsideShelter(
  point: Position,
  placement: ObjectPlacement,
  perimeter: NonNullable<ObjectDef['perimeter']>,
  annexes: NonNullable<ObjectDef['annexes']> = []
): boolean {
  return shelterRoomAt(point, placement, perimeter, annexes) !== null
}

/** True when a `cutawaySides` wall stands between a viewer inside the shelter
 *  and the camera; `view` is the world ray from the viewer toward the camera. */
export function shelterSideBlocksView(
  side: NonNullable<ObjectDef['cutawaySides']>[number],
  point: Position,
  placement: ObjectPlacement,
  view: { x: number; z: number }
): boolean {
  const [nx, nz] = side.normal
  const [vx, vz] = toLocal(placement, view.x, view.z)
  const toward = nx * vx + nz * vz
  if (side.at === undefined) return toward > 0
  const [x, z] = toLocal(
    placement,
    shortestWrappedDeltaX(placement.x, point.x),
    point.z - placement.z
  )
  return (side.at - (nx * x + nz * z)) * toward > 0
}

import type * as THREE from 'three'
import { viewRay } from './camera-view'

const PARALLEL = 1e-6

/** Ray parameter run [lo, hi] inside [min, max] along one axis; false on a miss. */
function slab(
  p: number,
  d: number,
  min: number,
  max: number,
  out: [number, number]
): boolean {
  if (Math.abs(d) < PARALLEL) {
    if (p < min || p > max) return false
    out[0] = -Infinity
    out[1] = Infinity
    return true
  }
  const a = (min - p) / d
  const b = (max - p) / d
  out[0] = Math.min(a, b)
  out[1] = Math.max(a, b)
  return true
}

const runX: [number, number] = [0, 0]
const runZ: [number, number] = [0, 0]

/**
 * Camera ray–AABB run. The ray from the player toward the camera is
 * R(s) = (px + s·vx, py + s, pz + s·vz) for s ≥ 0, with (vx, vz) = `viewRay`;
 * returns the length of s inside the box, negative when it misses.
 */
export function viewRayRun(
  px: number,
  py: number,
  pz: number,
  minX: number,
  minY: number,
  minZ: number,
  maxX: number,
  maxY: number,
  maxZ: number
): number {
  const sHigh = maxY - py
  if (sHigh <= 0) return -1
  if (!slab(px, viewRay.x, minX, maxX, runX)) return -1
  if (!slab(pz, viewRay.z, minZ, maxZ, runZ)) return -1
  const sMin = Math.max(runX[0], runZ[0], minY - py, 0)
  return Math.min(runX[1], runZ[1], sHigh) - sMin
}

/** The box occludes when the view ray runs more than `minDepth` inside it;
 *  `margin` widens the box in XZ. Shared by the housing/tree/dungeon occluders. */
export function isoCameraOccludesPlayer(
  box: THREE.Box3,
  px: number,
  py: number,
  pz: number,
  minDepth: number,
  margin = 0
): boolean {
  return (
    viewRayRun(
      px,
      py,
      pz,
      box.min.x - margin,
      box.min.y,
      box.min.z - margin,
      box.max.x + margin,
      box.max.y,
      box.max.z + margin
    ) > minDepth
  )
}

/** True when [min, max] lies wholly on the side of `p` the ray leaves behind. */
function behind(d: number, min: number, max: number, p: number): boolean {
  return d > PARALLEL ? max <= p : d < -PARALLEL && min >= p
}

/**
 * `isoCameraOccludesPlayer` with about `margin` metres of screen slack, so walls
 * that clip the figure's edge count too. Boxes wholly behind the player on
 * either axis never count.
 */
export function isoCameraOccludesNearPlayer(
  box: THREE.Box3,
  px: number,
  py: number,
  pz: number,
  minDepth: number,
  margin: number
): boolean {
  if (behind(viewRay.x, box.min.x, box.max.x, px)) return false
  if (behind(viewRay.z, box.min.z, box.max.z, pz)) return false
  return isoCameraOccludesPlayer(
    box,
    px,
    py,
    pz,
    minDepth,
    margin * Math.SQRT1_2
  )
}

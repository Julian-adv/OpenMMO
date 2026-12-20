import type { Frustum, Vector3 } from 'three'

// Clip a ray from the tree along its shadow against the expanded view.
export function treeInView(
  view: Frustum,
  center: Vector3,
  radius: number,
  shadow: Vector3
): boolean {
  let enter = 0
  let exit = Infinity
  for (const plane of view.planes) {
    const distance = plane.distanceToPoint(center) + radius
    const speed = plane.normal.dot(shadow)
    if (speed > 0) enter = Math.max(enter, -distance / speed)
    else if (speed < 0) exit = Math.min(exit, -distance / speed)
    else if (distance < 0) return false
    if (enter > exit) return false
  }
  return true
}

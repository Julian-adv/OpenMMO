import { writable } from 'svelte/store'

export const INITIAL_YAW = -Math.PI / 4

/** Ray from the player toward the camera, per metre of rise. */
export const viewRay = { x: -1, z: 1 }

/** Camera yaw (radians), the offset's atan2(x, z). */
export const cameraYaw = writable(INITIAL_YAW)

let lastYaw = INITIAL_YAW

export function getCameraYaw(): number {
  return lastYaw
}

/** Publish the camera's offset from its aim point. */
export function setCameraView(x: number, y: number, z: number) {
  if (y <= 0.001) return
  viewRay.x = x / y
  viewRay.z = z / y
  const yaw = Math.atan2(x, z)
  if (Math.abs(yaw - lastYaw) < 1e-4) return
  lastYaw = yaw
  cameraYaw.set(yaw)
}

/** Sides facing the camera: bit 0 east (else west), bit 1 north (else south). */
export function viewQuadrant(): number {
  return (viewRay.x > 0 ? 1 : 0) | (viewRay.z < 0 ? 2 : 0)
}

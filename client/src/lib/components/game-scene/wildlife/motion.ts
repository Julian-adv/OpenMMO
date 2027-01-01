import { MathUtils, type Object3D } from 'three'
import { shortestWrappedDeltaX } from '../../../terrain/world-wrap'
import type { Position } from '../../../utils/movementUtils'

export const boarSideImpact = 0.9

export function boarRunRate(
  previous: Position | undefined,
  current: Position,
  expected: number
) {
  if (!previous || expected <= 0) return 1
  const travel = Math.hypot(
    shortestWrappedDeltaX(previous.x, current.x),
    current.z - previous.z
  )
  return travel > 2 * expected ? 1 : travel / expected
}

export const hoofedHitDuration = 0.4

export function pulse(t: number, start: number, peak: number, end: number) {
  return (
    MathUtils.smoothstep(t, start, peak) - MathUtils.smoothstep(t, peak, end)
  )
}

export function flinchNeck(neck: Object3D, t: number) {
  const jolt = pulse(t, 0, 0.075, 0.22)
  const recover = pulse(t, 0.09, 0.2, hoofedHitDuration)
  neck.rotation.x = -0.31 * jolt + 0.19 * recover
  neck.rotation.z = 0.23 * jolt - 0.055 * recover
}

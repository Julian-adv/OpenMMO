import { MathUtils, type Object3D } from 'three'
import { travelDistance } from '../../../utils/autoTravel'
import type { Position } from '../../../utils/movementUtils'

export function movementRate(
  previous: Position | undefined,
  current: Position,
  expected: number
) {
  if (!previous || expected <= 0) return 1
  const travel = travelDistance(previous, current)
  return travel > 2 * expected ? 1 : travel / expected
}

export function jogClipSpeed(
  speeds: number[],
  time: number,
  duration: number,
  travel: number
) {
  // Sample the contact speed halfway through this frame.
  const mid = time + travel / (2 * speeds[0])
  const index = (mid / duration) * speeds.length
  const left = Math.floor(index)
  return MathUtils.lerp(
    speeds[left % speeds.length],
    speeds[(left + 1) % speeds.length],
    index - left
  )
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

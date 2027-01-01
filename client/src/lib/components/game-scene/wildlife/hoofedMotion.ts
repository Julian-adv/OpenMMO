import { MathUtils, type Bone, type Object3D } from 'three'
import { footSwing, leg, placeFoot } from './leg'

export const deerStrides: [number, number] = [1.2, 2.72]
export const boarStrides: [number, number] = [0.86, 1.7]

export const deerLegs = [
  leg(3, 80, 32, 34, 32, 5, 32, -11),
  leg(6, 80, 32, 34, 32, 5, 32, 11),
  leg(9, 82, -37, 57, -30, 5, -38, -12),
  leg(12, 82, -37, 57, -30, 5, -38, 12),
]
export const boarLegs = [
  leg(3, 51, 29, 22, 29, 5, 29, -14),
  leg(6, 51, 29, 22, 29, 5, 29, 14),
  leg(9, 50, -34, 34, -28, 5, -35, -13),
  leg(12, 50, -34, 34, -28, 5, -35, 13),
]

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

const walk = [0, 0.5, 0.75, 0.25]

export function deerWalk(bones: Bone[], phase: number, stag: boolean) {
  const [, head, tail] = bones
  const t = 2 * Math.PI * phase
  bones[0].position.y = 0.01 * Math.sin(2 * t)
  head.rotation.x = 0.05 * Math.sin(2 * t)
  if (stag) {
    head.children[0].rotation.x =
      0.014 * Math.sin(2 * t - 0.3) - head.rotation.x
  }
  tail.rotation.y = 0.24 * Math.sin(t)
  for (const [i, limb] of deerLegs.entries()) {
    const { reach, lift } = footSwing(
      (phase + walk[i]) % 1,
      0.56,
      100 * deerStrides[0]
    )
    const front = limb.z > 0
    const rise = lift * (front ? 7.6 : 10)
    placeFoot(
      bones,
      limb,
      limb.footY + rise,
      limb.footZ + reach,
      rise * (front ? 0.038 : 0.024),
      reach * 0.28,
      0,
      { support: front ? 1 - MathUtils.smoothstep(lift, 0, 0.35) : 0 }
    )
  }
}

export function stagStrike(bones: Bone[], phase: number) {
  const [body, neck, tail] = bones
  const { smoothstep } = MathUtils
  const brace = smoothstep(phase, 0, 0.34) * (1 - smoothstep(phase, 0.57, 1))
  const drive = smoothstep(phase, 0.26, 0.5) * (1 - smoothstep(phase, 0.5, 0.9))
  body.position.z = 0.23 * drive - 0.08 * brace
  body.position.y = -0.065 * brace + 0.025 * drive
  neck.rotation.x = 1.08 * brace - 0.075 * drive
  neck.children[0].rotation.x = 0.74 * brace - 0.12 * drive
  tail.rotation.x = 0.31 * brace
  for (const leg of deerLegs) {
    const front = leg.z > 0
    const step =
      front && leg.x < 0
        ? smoothstep(phase, 0.16, 0.46) * (1 - smoothstep(phase, 0.62, 0.98))
        : 0
    const lift = 4 * step * (1 - step)
    placeFoot(
      bones,
      leg,
      leg.footY + 7 * lift,
      leg.footZ + 21 * step,
      0.25 * lift,
      0,
      0,
      { support: front ? 0.93 * (1 - lift) : 0 }
    )
  }
}

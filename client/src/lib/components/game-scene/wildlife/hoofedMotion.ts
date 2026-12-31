import { MathUtils, type Bone } from 'three'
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

const walk = [0, 0.5, 0.75, 0.25]
const gallop = [0.08, 0, 0.55, 0.47]

export function hoofedStride(
  bones: Bone[],
  phase: number,
  running: boolean,
  kind: 'doe' | 'stag' | 'boar'
) {
  const boar = kind === 'boar'
  const [body, head, tail] = bones
  const t = 2 * Math.PI * phase
  const length = (boar ? boarStrides : deerStrides)[running ? 1 : 0]
  const legs = boar ? boarLegs : deerLegs
  const pitch = running ? 0.06 * Math.cos(t) : 0
  body.rotation.x = pitch
  body.position.z = (-legs[0].y * Math.sin(pitch)) / 100
  body.position.y = running
    ? 0.025 * Math.cos(2 * t + 1.6) - 0.02
    : 0.01 * Math.sin(2 * t)
  head.rotation.x = 0.05 * Math.sin(2 * t) - pitch
  if (kind === 'stag') {
    head.children[0].rotation.x =
      0.014 * Math.sin(2 * t - 0.3) - head.rotation.x
  }
  tail.rotation.x = running ? 0.85 : 0
  tail.rotation.y = 0.24 * Math.sin(t)
  for (const [i, limb] of legs.entries()) {
    const offset = (running ? gallop : walk)[i]
    const { reach, lift } = footSwing(
      (phase + offset) % 1,
      running ? 0.29 : 0.56,
      100 * length
    )
    const front = limb.z > 0
    const rise = lift * (running ? 18 : 10) * (front ? 0.76 : 1)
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

export function boarStrike(bones: Bone[], phase: number) {
  const [body, head] = bones
  const windup = Math.sin(phase * 2 * Math.PI)
  const thrust = Math.sin(phase * Math.PI) ** 8
  body.position.z = 0.22 * thrust - 0.07 * windup
  body.position.y = -0.04 * windup ** 2
  head.rotation.x = 0.36 * windup - 0.42 * thrust
  for (const limb of boarLegs) {
    const step = limb.z > 0 ? thrust : 0
    placeFoot(
      bones,
      limb,
      limb.footY + 8 * step,
      limb.footZ + 25 * step,
      0.2 * step
    )
  }
}

export function boarFall(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const fall = MathUtils.smoothstep(phase, 0.12, 0.9)
  const settle = MathUtils.smoothstep(fall, 0.84, 1)
  const roll = (Math.PI * fall) / 2
  body.rotation.z = roll
  body.position.x = 0.44 * Math.sin(roll)
  const drop = MathUtils.smoothstep(phase, 0.03, 0.8)
  head.rotation.set(0.18 * drop, -0.19 * drop, 0)
  tail.rotation.x = -0.24 * drop
  for (const limb of boarLegs) {
    const fold = limb.x < 0 ? 0.15 : 0.4
    const spread = limb.z > 0 ? 1 : -1
    placeFoot(
      bones,
      limb,
      limb.footY + limb.y * fold * settle,
      limb.footZ + 12 * spread * settle,
      0.45 * settle
    )
  }
  body.position.y =
    0.18 * Math.sin(roll) +
    0.08 * settle -
    0.015 * Math.sin(Math.PI * settle ** 1.8)
}

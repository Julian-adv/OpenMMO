import type { Bone } from 'three'
import { leg, placeFoot } from './leg'

export const wolfLegs = [
  leg(3, 50, 28, 34, 19, 5, 28, -10),
  leg(6, 50, 28, 34, 19, 5, 28, 10),
  leg(9, 52, -34, 33, -23, 5, -34, -10),
  leg(12, 52, -34, 33, -23, 5, -34, 10),
]

export const wolfStrides: [number, number] = [0.9, 1.8]
const walkPhases = [0, 0.5, 0.75, 0.25]
const gallopPhases = [0.1, 0, 0.56, 0.46]
const tau = 2 * Math.PI

function stride(phase: number, length: number, stance: number) {
  const u = phase % 1
  const swing = Math.max(0, (u - stance) / (1 - stance))
  const offset =
    u < stance ? stance / 2 - u : -0.5 * stance * Math.cos(swing * Math.PI)
  return { z: length * offset, lift: Math.sin(swing * Math.PI) ** 2 }
}

export function wolfStride(bones: Bone[], phase: number, running: boolean) {
  const [body, head, tail] = bones
  const t = tau * phase
  body.position.y = running
    ? 0.032 * Math.cos(t) - 0.018
    : 0.009 * Math.sin(2 * t)
  body.rotation.x = running ? 0.085 * Math.sin(t) : 0
  head.rotation.x = 0.06 * Math.sin(t) - body.rotation.x
  tail.rotation.y = 0.16 * Math.sin(t)
  tail.rotation.x = (running ? 0.38 : 0) + 0.04 * Math.cos(t)
  for (let i = 0; i < wolfLegs.length; i++) {
    const limb = wolfLegs[i]
    const { z: step, lift: rise } = running
      ? stride(phase + gallopPhases[i], 100 * wolfStrides[1], 0.31)
      : stride(phase + walkPhases[i], 100 * wolfStrides[0], 0.52)
    const lift = (running ? 21 : 9) * rise
    placeFoot(
      bones,
      limb,
      limb.footY + lift,
      limb.footZ + step,
      lift * 0.035,
      step * 0.25
    )
  }
}

import { MathUtils, type Bone } from 'three'
import { footSwing } from './leg'
import type { Sculpt } from './models'

export const crocodileStride = 1.1
const { smoothstep } = MathUtils

export const crocodileLegs = [38, -44, 38, -44].map((z, i) => ({
  side: i < 2 ? -1 : 1,
  z,
  leg: 3 + i,
  foot: 9 + i,
}))

export function crocodileRig(m: Sculpt, tailRings: number[]) {
  m.joint(0, 27, 63)
  const tailJoints = [m.joint(0, 24, tailRings[0])]
  for (const { side, z } of crocodileLegs) m.joint(side * 22, 19, z)
  const shoulder = m.joint(0, 25, 39)
  const hip = m.joint(0, 24, -44)
  for (const { side, leg } of crocodileLegs) m.joint(side * 17, -16, 0, leg)
  for (let i = 1; i < tailRings.length - 1; i++) {
    const dz = tailRings[i] - tailRings[i - 1]
    tailJoints.push(m.joint(0, 0, dz, tailJoints[i - 1]))
  }

  const jaw = m.joint(0, -6.5, 30, 1)
  const skin = (z: number): [number, number, number] => {
    if (z >= 39) return [1, shoulder, smoothstep(z, 55, 80)]
    if (z >= -3) return [shoulder, 0, smoothstep(z, -3, 39)]
    if (z >= tailRings[0]) return [0, hip, smoothstep(z, -44, -3)]
    const i = tailRings.findIndex((end) => z >= end) - 1
    return [
      tailJoints[i],
      tailJoints[i - 1] ?? hip,
      smoothstep(-z, -tailRings[i], -tailRings[i + 1]),
    ]
  }
  return { skin, jaw }
}

export function crocodileBite(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const jaw = head.children[0]
  const draw = smoothstep(phase, 0, 0.29)
  const strike = smoothstep(phase, 0.29, 0.5)
  const snap = smoothstep(phase, 0.39, 0.5)
  const recover = smoothstep(phase, 0.59, 1)
  const reach = -0.25 * (draw - strike) + strike - recover
  const gape = draw - snap

  jaw.rotation.x = 1.05 * gape
  head.rotation.x = -0.58 * gape + 0.075 * (snap - recover)
  head.position.y += 0.04 * (draw - strike)
  head.position.z += 0.16 * reach
  bones[7].position.z += 0.08 * reach
  body.position.z = 0.07 * reach
  tail.rotation.y = 0.23 * (draw - 2 * strike + recover)
  for (const { foot } of crocodileLegs)
    bones[foot].position.z -= body.position.z
}

export function crocodileRun(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const shoulder = bones[7]
  const hip = bones[8]
  const t = phase * 2 * Math.PI + 0.31
  const bend = Math.cos(t)
  body.position.x = -0.06 * bend
  body.position.y = 0.02 + 0.013 * Math.cos(2 * t)
  shoulder.position.x = hip.position.x = 0.1 * bend
  shoulder.rotation.y = 0.24 * bend
  hip.rotation.y = -0.24 * bend
  head.position.x = 0.135 * bend
  head.rotation.y = -0.075 * bend

  tail.position.x = 0.12 * bend
  tail.position.y -= body.position.y
  let previous = 0
  let i = 0
  tail.traverse((joint) => {
    const yaw = -(0.3 + i * 0.055) * Math.cos(t - i * 0.78)
    joint.rotation.y = yaw - previous
    previous = yaw
    i++
  })

  for (const { side, z, leg, foot } of crocodileLegs) {
    const upper = bones[leg]
    const paw = bones[foot]
    const step = (phase + (side * z < 0 ? 0 : 0.5)) % 1
    const { reach, lift: rise } = footSwing(step, 0.4, crocodileStride)
    const lift = 0.085 * rise
    const spine = z > 0 ? shoulder : hip
    upper.position.x += spine.position.x
    upper.position.z -= side * 0.22 * Math.sin(spine.rotation.y)
    upper.position.y += lift * 0.42
    paw.position
      .set(side * 0.39, 0.03 + lift, z / 100 + reach)
      .sub(body.position)
    const dz = paw.position.z - upper.position.z
    upper.position.z += 0.32 * dz
    upper.rotation.y = -side * Math.atan2(0.68 * dz, 0.17)
    paw.quaternion.copy(upper.quaternion).invert()
    paw.position.sub(upper.position).applyQuaternion(paw.quaternion)
  }
}

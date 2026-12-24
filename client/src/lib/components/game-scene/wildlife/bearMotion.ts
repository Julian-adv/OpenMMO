import { MathUtils, Vector3, type Bone } from 'three'
import { footSwing, leg, placeFoot } from './leg'
import type { Sculpt } from './models'

export const bearUnit = 1.55
export const bearStride = 1.9
const tau = Math.PI * 2
const { smoothstep } = MathUtils

// Torso and leg pivots share the model's centimetre coordinates.
export function bearSpine(m: Sculpt) {
  const hip = m.joint(0, 89, -49)
  const back = m.joint(0, 88, -5)
  const chest = m.joint(0, 88, 40)
  return (z: number): [number, number, number] => {
    if (z < -5) return [back, hip, smoothstep(z, -49, -5)]
    if (z < 40) return [chest, back, smoothstep(z, -5, 40)]
    return [1, chest, smoothstep(z, 33 * bearUnit, 53 * bearUnit)]
  }
}

export const bearLegs = [26, 26, -32, -32].map((z, i) =>
  leg(
    6 + 3 * i,
    51 * bearUnit,
    z * bearUnit,
    31 * bearUnit,
    (z + (z > 0 ? -4 : 4)) * bearUnit,
    6 * bearUnit,
    z * bearUnit,
    (i % 2 ? 1 : -1) * 14.2 * bearUnit
  )
)

export function bearLeg(m: Sculpt, limb: (typeof bearLegs)[number]) {
  const { index, x, y, z, kneeY, kneeZ, footY, footZ } = limb
  m.joint(x, y, z)
  m.joint(x, kneeY, kneeZ)
  m.joint(x, footY, footZ)
  return (height: number): [number, number, number] =>
    height < 24
      ? [index + 2, index + 1, 1 - smoothstep(height, 8, 23)]
      : [index, index + 1, smoothstep(height, kneeY - 13, kneeY + 12)]
}

function walk(bones: Bone[], t: number) {
  for (const [i, { index }] of bearLegs.entries()) {
    const step = t + (i === 0 || i === 3 ? 0 : Math.PI)
    const upper = bones[index]
    upper.rotation.x = 0.32 * Math.sin(step)
    const lift =
      upper.position.y *
      (Math.cos(upper.rotation.x) - 1 + 0.17 * Math.max(0, -Math.cos(step)))
    for (const joint of [bones[index + 1], bones[index + 2]]) {
      joint.position
        .sub(upper.position)
        .applyQuaternion(upper.quaternion)
        .add(upper.position)
      joint.quaternion.copy(upper.quaternion)
      joint.position.y += lift
    }
    if (i < 2) {
      const paw = bones[index + 2]
      paw.rotation.x = Math.min(upper.rotation.x, 0)
      paw.position.y = Math.max(paw.position.y, bearLegs[i].footY / 100)
    }
    upper.position.y += lift
  }
  bones[1].rotation.x = 0.05 * Math.cos(2 * t)
  bones[2].rotation.y = 0.14 * Math.sin(t)
}

export function bearMotion(bones: Bone[], phase: number, running: boolean) {
  const t = phase * tau
  if (!running) return walk(bones, t)
  const [, head, tail, hip, back, chest] = bones
  const gather = 0.5 + 0.5 * Math.cos(t - 0.44 * tau)
  const arch = 0.15 * gather - 0.025
  const bounce = 0.06 * Math.cos(t + 0.5) - 0.035
  const pitch = 0.15 * Math.sin(t)
  const rear = bounce + 0.45 * pitch
  const front = bounce - 0.45 * pitch
  hip.position.y += rear
  hip.position.z += arch * 0.38
  hip.rotation.x = pitch - 2.2 * arch
  back.position.y += bounce + arch
  back.rotation.x = pitch
  chest.position.y += front
  chest.position.z -= arch * 0.38
  chest.rotation.x = pitch + 2.2 * arch

  head.position.y += front - 0.18 * chest.rotation.x
  head.position.z -= arch * 0.38
  head.rotation.x = 0.08 * Math.sin(t - 0.6)
  tail.position.y += rear + 0.17 * hip.rotation.x
  tail.position.z += arch * 0.38
  tail.rotation.x = hip.rotation.x

  for (const [i, limb] of bearLegs.entries()) {
    const fore = i < 2
    const contact = (fore ? 0 : 0.43) + (i % 2) * 0.09
    const u = (phase + 1 - contact) % 1
    const { swing, reach, lift } = footSwing(u, 0.37, 100 * bearStride)
    const roll = lift * (0.42 + 0.55 * Math.cos(Math.PI * swing))
    placeFoot(
      bones,
      limb,
      limb.footY + (fore ? 18 : 21) * lift,
      limb.footZ + reach + (fore ? 14 : -14),
      roll,
      reach * 0.23 + (fore ? 1 : -1) * (4 - 24 * arch),
      100 * (fore ? front : rear)
    )
  }
}

export function bearSwipe(bones: Bone[], phase: number) {
  const [, head, tail, hip, back, chest] = bones
  const hold = 1 - smoothstep(phase, 0.65, 0.99)
  const lift = smoothstep(phase, 0, 0.33) * hold
  const drive = smoothstep(phase, 0.29, 0.53) * hold
  const sweep = smoothstep(phase, 0.33, 0.62) * hold
  const drop = smoothstep(phase, 0.46, 0.66) * hold
  const windup = lift - drive
  const twist = -0.26 * windup + 0.38 * drive
  const rear = smoothstep(phase, 0, 0.31) * (1 - smoothstep(phase, 0.32, 0.6))
  const pitch = 0.92 * rear
  const lean = 0.13 * drive
  const [limb, left, ...hind] = bearLegs
  const shoulder = bones[limb.index]
  const pivot = hip.position.clone()
  const axis = new Vector3(1, 0, 0)

  hip.position.x += 0.04 * lift
  hip.position.y -= 0.05 * rear
  hip.position.z -= 0.14 * rear
  hip.rotation.x = -pitch
  hip.rotation.y = 0.2 * twist
  for (const joint of [tail, back, chest, head, shoulder]) {
    joint.position.sub(pivot).applyAxisAngle(axis, -pitch).add(hip.position)
  }
  tail.rotation.x = -pitch
  tail.position.x -= 0.08 * twist
  back.position.x += 0.04 * lift
  back.position.z += 0.45 * lean
  back.rotation.x = -pitch
  back.rotation.y = 0.5 * twist
  chest.position.x += 0.06 * lift
  chest.position.y -= 0.04 * drop
  chest.position.z += lean
  chest.rotation.set(-pitch + 0.1 * drive, twist, -0.24 * windup)
  head.position.x += 0.1 * lift
  head.position.y += 0.05 * drive
  head.position.z += lean + 0.13 * rear
  head.rotation.set(0.12 * rear + 0.18 * drive, -0.17 * lift, 0)

  for (const leg of hind) {
    placeFoot(
      bones,
      leg,
      leg.footY,
      leg.footZ,
      0,
      -14 * rear,
      -5 * rear - 3 * lift
    )
  }

  const rise = shoulder.position.y * 100 - left.y
  const slide = shoulder.position.z * 100 - left.z
  placeFoot(
    bones,
    left,
    left.footY + rise + 23 * rear,
    left.footZ + slide + 28 * rear,
    0.54 * rear,
    slide + 45 * lean - 9 * rear,
    rise - 4 * drop
  )
  const elbow = bones[limb.index + 1]
  const paw = bones[limb.index + 2]
  const yaw = -1.12 * lift + 1.73 * sweep
  const raise = 1.01 * lift + 0.27 * drive - 0.56 * drop
  const extend = 2.5 * lift - 0.86 * drive - 0.57 * drop
  shoulder.position.x += 0.01 * drive
  shoulder.position.y += 0.1 * windup + 0.09 * drive - 0.1 * drop
  shoulder.position.z += lean + 0.15 * drive
  shoulder.rotation.set(-raise, yaw, 0, 'YXZ')
  elbow.rotation.set(-extend, yaw + 0.4 * sweep, 0, 'YXZ')
  paw.rotation.set(
    -0.81 * windup + 0.17 * drive + 0.21 * drop,
    0.52 * windup + yaw + 0.55 * sweep,
    0.7 * lift,
    'YXZ'
  )
  elbow.position
    .set(0, limb.kneeY - limb.y, limb.kneeZ - limb.z)
    .multiplyScalar(0.01)
    .applyQuaternion(shoulder.quaternion)
    .add(shoulder.position)
  paw.position
    .set(0, limb.footY - limb.kneeY, limb.footZ - limb.kneeZ)
    .multiplyScalar(0.01)
    .applyQuaternion(elbow.quaternion)
    .add(elbow.position)
}

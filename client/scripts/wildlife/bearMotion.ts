import { MathUtils, Vector3, type Bone } from 'three'
import { pulse } from '../../src/lib/components/game-scene/wildlife/motion'
import { foldLeg, footSwing, leg, placeFoot } from './leg'
import type { Sculpt } from './models'

const bearUnit = 1.55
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

export const bearLegJoints = new Set(
  bearLegs.flatMap(({ index }) => [index, index + 1, index + 2])
)

export function bearLeg(m: Sculpt, limb: (typeof bearLegs)[number]) {
  const { index, x, y, z, kneeY, kneeZ, footY, footZ } = limb
  m.joint(x, y, z)
  m.joint(x, kneeY, kneeZ)
  m.joint(x, footY, footZ)
  const torso = z > 0 ? 5 : 3
  return (height: number): [number, number, number] => {
    if (height > 65) return [index, torso, 1 - smoothstep(height, 65, 101)]
    if (height < 24)
      return [index + 2, index + 1, 1 - smoothstep(height, 8, 23)]
    return [index, index + 1, smoothstep(height, kneeY - 13, kneeY + 12)]
  }
}

export function bearIdle(bones: Bone[], phase: number) {
  const [, head, , , back, chest] = bones
  const t = phase * tau
  const breath = Math.sin(2 * t)
  const sniff = pulse(phase, 0.24, 0.38, 0.58)
  const turn = pulse(phase, 0.5, 0.7, 0.97)
  back.position.y += 0.007 * breath
  chest.position.y += 0.014 * breath
  head.position.y += 0.009 * breath - 0.035 * sniff
  head.rotation.x =
    0.06 + 0.2 * sniff + 0.029 * Math.sin(9 * t) * sniff - 0.075 * turn
  head.rotation.y = 0.13 * sniff - 0.22 * turn
  head.children[0].scale.y = 1 - 0.93 * pulse(phase, 0.51, 0.525, 0.55)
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

export function bearDeath(bones: Bone[], phase: number) {
  const [, head, tail, hip, back, chest] = bones
  const ease = (start: number, end: number) => smoothstep(phase, start, end)
  const rearUp = ease(0, 0.17)
  const recoil = rearUp - ease(0.36, 0.59)
  const sag = pulse(phase, 0.2, 0.4, 0.54)
  const stepBack = 24
  const forward = 14
  const fall = ease(0.39, 0.61)
  const buckle = ease(0.46, 0.61)
  const sink = ease(0.5, 0.71)
  const shoulders = ease(0.51, 0.77)
  const haunches = ease(0.56, 0.83)
  const settle = ease(0.77, 0.94)
  const tilt = -0.62 * recoil
  const pitch = tilt + 0.32 * (buckle - sink)
  const advance = forward * fall - stepBack * ease(0.025, 0.2)
  const slide = 0.06 * buckle + advance / 100
  const shift = new Vector3(0, -0.09 * recoil, slide)
  const axis = new Vector3(1, 0, 0)
  const rise = (joint: Bone) =>
    joint.position
      .clone()
      .sub(hip.position)
      .applyAxisAngle(axis, tilt)
      .add(hip.position)
      .sub(joint.position)
      .add(shift)

  const rebound = pulse(phase, 0.61, 0.66, 0.74)
  const front = rise(chest)
  front.x -= 0.09 * buckle + 0.35 * shoulders
  front.y += 0.035 * rebound - 0.36 * buckle - 0.11 * shoulders
  const rear = shift.clone()
  rear.x -= 0.06 * sink + 0.31 * haunches
  rear.y -= 0.34 * sink + 0.2 * haunches
  chest.rotation.set(pitch, 0, 1.56 * shoulders - 0.14 * settle, 'ZXY')
  hip.rotation.set(pitch, 0, 1.45 * haunches - 0.11 * settle, 'ZXY')
  back.position.addScaledVector(front, 0.5).addScaledVector(rear, 0.5)
  back.position.y += 0.05 * (buckle - sink) - 0.025 * settle
  back.quaternion.slerpQuaternions(hip.quaternion, chest.quaternion, 0.5)
  tail.position
    .sub(hip.position)
    .applyQuaternion(hip.quaternion)
    .add(hip.position)
    .add(rear)
  tail.quaternion.copy(hip.quaternion)

  const eyes = head.children[0]
  const close = ease(0.26, 0.53)
  eyes.scale.y = 1 - 0.91 * close
  eyes.position.z -= 0.012 * close

  const toss = pulse(phase, 0, 0.08, 0.33)
  const drop = ease(0.48, 0.64)
  const flop = ease(0.61, 0.79)
  const bounce = pulse(phase, 0.79, 0.84, 0.95)
  head.position.add(rise(head))
  head.position.x -= 0.12 * drop + 0.38 * flop
  head.position.y += 0.04 * toss - 0.4 * drop - 0.25 * flop + 0.04 * bounce
  head.position.z += 0.04 * drop
  head.rotation.set(
    tilt - 0.36 * toss + 0.14 * sag + 0.51 * drop - 0.25 * flop - 0.04 * bounce,
    -0.2 * recoil - 0.18 * drop + 0.43 * flop,
    1.21 * ease(0.51, 0.81),
    'YXZ'
  )

  for (const [i, limb] of bearLegs.entries()) {
    const fore = i < 2
    const underneath = limb.x < 0
    const trunk = fore ? chest : hip
    const roll = fore ? shoulders : haunches
    const anchor = bones[limb.index].position.clone().sub(trunk.position)
    anchor.x *= 1 - (fore ? 0.04 : 0.34) * roll
    anchor
      .applyQuaternion(trunk.quaternion)
      .add(trunk.position)
      .add(fore ? front : rear)

    let x = limb.x + (underneath ? 36 : -3.5) * roll
    let y = limb.footY + 3.7 * roll + 2.5 * Math.sin(Math.PI * roll)
    let z = limb.footZ
    let pawPitch: number
    if (fore) {
      const hang = underneath ? recoil : rearUp - fall
      x += (underneath ? -12 : 8) * hang
      if (underneath) y += 6 * (buckle - shoulders)
      y += (underneath ? 62 : 54) * hang - 4 * sag
      z += (underneath ? 52 : 21) * ease(0.47, 0.62)
      z += (underneath ? 12 : -6) * hang + advance
      pawPitch = 0.52 * hang + 0.16 * sag - 0.12 * roll
    } else {
      const plant = underneath ? ease(0.04, 0.15) : ease(0.15, 0.26)
      const reach = forward - (underneath ? 33 : 6)
      y += 10 * Math.sin(Math.PI * plant)
      z += reach * ease(0.53, 0.73) - stepBack * plant
      pawPitch = -0.52 * roll
    }
    foldLeg(bones, limb, anchor, x, y, z, pawPitch)
  }
  chest.position.add(front)
  hip.position.add(rear)
}

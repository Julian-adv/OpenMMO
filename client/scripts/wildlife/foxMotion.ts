import { MathUtils, type Bone } from 'three'
import { pulse } from '../../src/lib/components/game-scene/wildlife/motion'
import { foldLeg, leg } from './leg'
import { foxUnit } from './mammalCoat'

function foxLeg(index: number, side: number, front: boolean, reach: number) {
  const z = front ? 26 : -32
  const limb = leg(
    index,
    51 * foxUnit,
    z * foxUnit,
    34 * foxUnit,
    (z + (front ? -3 : 5)) * foxUnit,
    5 * foxUnit,
    z * foxUnit,
    side * 9.1 * foxUnit
  )
  return { ...limb, front, reach }
}

export const foxLegs = [
  foxLeg(3, -1, true, 14),
  foxLeg(6, 1, true, 2),
  foxLeg(9, -1, false, -15),
  foxLeg(12, 1, false, 7),
]

export const foxDeathDuration = 1.6

export function foxDeath(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const trunk = bones[15]
  const t = phase * foxDeathDuration
  const ease = (start: number, end: number) =>
    MathUtils.smoothstep(t, start, end)
  const recoil = ease(0, 0.2)
  const rear = recoil - ease(0.27, 0.51)
  const toss = pulse(t, 0, 0.18, 0.46)
  const buckle = ease(0.33, 0.53) ** 1.6
  const brace = pulse(t, 0.53, 0.61, 0.73)
  const sink = ease(0.54, 0.86) ** 1.6
  const roll = ease(0.47, 0.87) ** 1.8
  const bounce = pulse(t, 0.87, 0.98, 1.18)
  const drift = -0.126 * recoil + 0.16 * ease(0.28, 0.57)
  const pitch = -0.72 * rear + 0.37 * (buckle - sink) - 0.14 * brace
  const height = trunk.position.y
  trunk.position.set(
    -0.035 * recoil - 0.128 * roll,
    height +
      0.093 * rear -
      0.108 * buckle +
      0.032 * brace -
      0.14 * sink +
      0.036 * bounce,
    drift
  )
  trunk.rotation.set(
    pitch,
    -0.16 * rear,
    0.1 * buckle + 1.49 * roll - 0.4 * bounce - 0.08 * ease(0.88, 1.23),
    'YXZ'
  )
  const attach = (joint: Bone) => {
    joint.position.y -= height
    joint.position.applyQuaternion(trunk.quaternion).add(trunk.position)
  }

  const drop = ease(0.68, 0.93) ** 2
  const nod = pulse(t, 0.93, 1.04, 1.23)
  attach(head)
  head.position.y +=
    0.053 * nod -
    0.023 * drop +
    0.048 * pulse(t, 0.69, 0.84, 0.93) -
    0.065 * bounce
  head.rotation.set(
    -0.9 * toss + 0.34 * buckle - 0.19 * brace - 0.215 * drop - 0.2 * nod,
    -0.58 * recoil + 0.79 * drop,
    0.34 * toss + 1.52 * ease(0.55, 0.93) - 0.25 * nod,
    'YXZ'
  )
  const [eyes, leftEar, rightEar] = head.children
  const close = ease(0.18, 0.39)
  eyes.scale.y = 1 - 0.95 * close
  eyes.position.z -= 0.003 * close ** 3
  leftEar.rotation.x = -1.09 * recoil + 0.22 * drop
  rightEar.rotation.x = -0.95 * recoil + 0.23 * drop - 0.17 * nod

  const flick = pulse(t, 0.05, 0.39, 0.79)
  const sweep = ease(0.39, 0.94)
  const relax = ease(0.93, 1.35)
  attach(tail)
  tail.rotation.set(
    1.44 * flick + 0.95 * sink - 0.535 * relax,
    0.52 * flick - 0.14 * sweep,
    0.86 * roll,
    'YXZ'
  )
  tail.children[0].rotation.set(
    -0.61 * pulse(t, 0.08, 0.27, 0.53) +
      0.65 * pulse(t, 0.4, 0.94, 1.25) -
      0.66 * ease(1.11, 1.48),
    -0.58 * ease(0.87, 1.48),
    0
  )

  const frontKick = pulse(t, 0.87, 1.02, 1.24)
  const hindKick = pulse(t, 0.82, 0.96, 1.22)
  for (const limb of foxLegs) {
    const { index, front, reach } = limb
    const under = limb.x < 0
    const thigh = bones[index]
    const knee = bones[index + 1]
    const paw = bones[index + 2]
    attach(thigh)
    if (!under) {
      thigh.position.y += (front ? 0.024 : 0.014) * roll
      thigh.position.x += 0.013 * roll
    }
    const lift = front
      ? ease(0.02, under ? 0.2 : 0.26) - ease(0.28, under ? 0.49 : 0.55)
      : 0
    const release = front ? ease(0.47, 0.84) : ease(0.58, 0.95)
    const kick = under ? 0 : front ? frontKick : hindKick
    const extend = front ? (under ? 18 : 12) * (ease(0.29, 0.51) - release) : 0
    const sweepLift = front ? 0 : (under ? 5 : 8) * pulse(t, 0.59, 0.73, 0.88)
    const kneeOffset = knee.position.clone()
    const pawOffset = paw.position.clone()
    foldLeg(
      bones,
      limb,
      thigh.position.clone(),
      limb.x +
        (under ? 14 : 5.2) * release +
        (under ? -5 : 3) * lift +
        3 * kick,
      limb.footY +
        (under ? 36 : 26) * lift +
        (under ? 0 : 0.75) * release +
        sweepLift +
        11 * kick,
      limb.footZ +
        reach * release +
        extend +
        (under ? 6 : -5) * lift +
        (front ? 13 : -15) * kick,
      1.25 * lift + (front ? 0.24 : -0.22) * (release + kick)
    )
    // Convert the IK rotations to parent space.
    paw.position.copy(pawOffset)
    knee.position.copy(kneeOffset)
    paw.quaternion.premultiply(knee.quaternion.clone().invert())
    knee.quaternion.premultiply(thigh.quaternion.clone().invert())
  }

  const yaw = -0.55 * roll + 0.1 * ease(0.88, 1.25)
  body.rotation.y = yaw
  body.position.x = -0.16 * Math.sin(yaw)
  body.position.z = 0.16 * (1 - Math.cos(yaw))
}

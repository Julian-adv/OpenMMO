import { MathUtils, type Bone } from 'three'
import { foldLeg, leg, placeFoot } from './leg'

export const wolfLegs = [
  leg(6, 50, 28, 34, 19, 5, 28, -10),
  leg(9, 50, 28, 34, 19, 5, 28, 10),
  leg(12, 52, -34, 33, -23, 5, -34, -10),
  leg(15, 52, -34, 33, -23, 5, -34, 10),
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

const { clamp, inverseLerp, smoothstep } = MathUtils
const motionSeconds = 1.2
const peakHold = 0.2
const peak = 0.15
const release = 0.18
const peakTime = peak * motionSeconds
const releaseTime = release * motionSeconds + peakHold
export const wolfDeathDuration = motionSeconds + peakHold

export function wolfDeath(bones: Bone[], progress: number) {
  const [, head, tail, chest, hip] = bones
  const time = progress * wolfDeathDuration
  const held = clamp(inverseLerp(peakTime, releaseTime, time), 0, 1)
  const phase = (time - held * peakHold) / motionSeconds
  const ease = (start: number, end: number) => smoothstep(phase, start, end)
  const recoil = ease(0, peak)
  const rear = recoil - ease(release, 0.45)
  const toss = ease(0, 0.11) - ease(0.13, 0.35)
  const buckle = ease(0.22, 0.49) ** 2
  const sink = ease(0.32, 0.63) ** 2
  const shoulders = ease(0.32, 0.65)
  const haunches = ease(0.39, 0.71)
  const bounce = ease(0.49, 0.54) - ease(0.54, 0.64)
  const drift = -0.14 * recoil + 0.08 * ease(0.19, 0.55)
  const pitch = -0.42 * rear + 0.34 * (buckle - sink)

  chest.position.x -= 0.05 * recoil + 0.18 * shoulders
  chest.position.y +=
    0.19 * rear - 0.34 * buckle - 0.05 * shoulders + 0.038 * bounce
  chest.position.z += drift - 0.025 * rear
  chest.rotation.set(pitch, -0.09 * rear, 1.3 * shoulders)
  hip.position.x -= 0.17 * haunches
  hip.position.y -= 0.065 * recoil + 0.33 * sink
  hip.position.z += drift + 0.04 * rear
  hip.rotation.set(pitch, 0, 1.22 * haunches)

  const drop = ease(0.25, 0.58) ** 2
  const settle = ease(0.58, 0.74)
  const nod = ease(0.58, 0.63) - settle
  head.position.x -= 0.08 * recoil + 0.25 * shoulders
  head.position.y += 0.25 * rear - 0.52 * drop - 0.031 * settle + 0.045 * nod
  head.position.z += drift - 0.1 * rear
  head.rotation.set(
    -0.38 * toss + 0.32 * drop - 0.17 * settle - 0.09 * nod,
    -0.32 * recoil + 0.46 * drop,
    1.28 * ease(0.37, 0.69),
    'YXZ'
  )
  const close = ease(0.18, 0.37)
  head.children[0].scale.y = 1 - 0.94 * close
  head.children[0].position.z -= 0.009 * close ** 3

  const sweep = ease(0.25, 0.68)
  const relax = ease(0.66, 0.96)
  tail.children[0].rotation.x = -0.47 * relax
  tail.position.x = hip.position.x - 0.05 * haunches
  tail.position.y += hip.position.y - 0.58 - 0.05 * haunches
  tail.position.z += drift
  tail.rotation.set(
    0.28 * (ease(0.06, 0.23) - sweep) + 0.56 * sink,
    0.43 * sweep - 0.21 * relax,
    0.45 * haunches,
    'YXZ'
  )

  for (const limb of wolfLegs) {
    const front = limb.z > 0
    const underneath = limb.x < 0
    const trunk = front ? chest : hip
    const roll = front ? shoulders : haunches
    const anchor = bones[limb.index].position.clone().setZ(0)
    anchor.y -= 0.58
    anchor.x *= 1 - 0.1 * roll
    anchor.applyQuaternion(trunk.quaternion).add(trunk.position)

    const lift = front ? recoil - ease(0.2, underneath ? 0.4 : 0.44) : 0
    const x = limb.x + (underneath ? 20 : 13) * roll
    const y =
      limb.footY +
      (underneath ? 26 : 32) * lift +
      (underneath ? 2 : 1) * roll +
      1.2 * Math.sin(Math.PI * roll)
    let z = limb.footZ
    if (front) {
      z += (underneath ? 29 : 1) * ease(release, 0.47)
      z -= (underneath ? 2 : 13) * lift
    } else {
      z -= (underneath ? 31 : 5) * ease(0.39, 0.66)
    }
    foldLeg(bones, limb, anchor, x, y, z, 0.48 * lift - 0.24 * roll)
  }
}

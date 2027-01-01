import { MathUtils, type Bone } from 'three'
import { foldLeg, footSwing, leg, placeFoot } from './leg'

const { clamp, inverseLerp, smoothstep } = MathUtils

function wolfLeg(front: boolean, side: number, index: number) {
  const stagger = side * (front ? 2.2 : -4)
  const rest = front
    ? leg(index, 56, 34, 39, 26, 5, 27, side * 8.6)
    : leg(index, 58, -34, 38, -26, 5, -38, side * 9.5)
  rest.z += stagger
  rest.kneeZ += stagger
  rest.footZ += stagger
  const ankleY = front ? 13 : 19
  const ankleZ = (front ? 25.5 : -41) + stagger
  const dy = rest.kneeY - ankleY
  const dz = rest.kneeZ - ankleZ
  const shin = Math.atan2(dz, dy)
  const pastern = Math.atan2(ankleZ - rest.footZ, ankleY - rest.footY)
  return {
    ...rest,
    stagger,
    ankleY,
    ankleZ,
    shin,
    flex: pastern - shin,
    shinLength: Math.hypot(dy, dz),
    pasternLength: Math.hypot(ankleY - rest.footY, ankleZ - rest.footZ),
  }
}

export const wolfLegs = [
  wolfLeg(true, -1, 6),
  wolfLeg(true, 1, 9),
  wolfLeg(false, -1, 12),
  wolfLeg(false, 1, 15),
]

export const wolfStrides: [number, number] = [0.9, 2.04]
const walkTouchdown = [0, 0.5, 0.25, 0.75]
const runTouchdown = [0, 7 / 32, 19 / 32, 15 / 32]
const tau = 2 * Math.PI

export function wolfIdle(bones: Bone[], phase: number) {
  const [, head, tail, chest] = bones
  const t = tau * phase
  const breath = Math.sin(2 * t)
  const sniff = Math.max(0, Math.sin(t)) ** 4
  chest.position.y += 0.006 * breath
  head.position.y += 0.005 * breath
  head.rotation.x = 0.13 * sniff + 0.025 * Math.sin(t * 4)
  head.rotation.y = 0.34 * Math.sin(t * 2) * Math.sin(t)
  tail.rotation.y = 0.09 * Math.sin(t * 2)
  tail.children[0].rotation.y = 0.08 * Math.sin(t * 2 - 0.7)
}

function stepWolf(
  bones: Bone[],
  limb: (typeof wolfLegs)[number],
  step: number,
  running: boolean
) {
  const front = limb.z > 0
  const stance = running ? (front ? 8 : 9) / 32 : 0.56
  const length = 100 * wolfStrides[running ? 1 : 0]
  const { reach, lift, swing } = footSwing(step, stance, length)
  let height: number
  let flex: number
  let pitch = 0
  let offset = 0
  if (front) {
    const leading = running && limb.x > 0
    const fold =
      smoothstep(swing, 0, 0.32) *
      (1 - smoothstep(swing, leading ? 0.57 : 0.38, leading ? 0.91 : 0.8))
    flex = limb.flex + fold * (running ? 1.71 : 0.85)
    height = lift * (running ? 8 + 13 * swing : 7) + 3.3 * fold
    if (running) {
      height += 6 * Math.sqrt(lift) * smoothstep(swing, 0.5, 0.8)
      const delay = leading
        ? smoothstep(swing, 0.3, 0.68) * (1 - smoothstep(swing, 0.68, 1))
        : 0
      offset = 11 + 10 * lift - 30 * delay
    }
  } else {
    const recovery = lift * (1.42 - 0.88 * swing)
    height = recovery * (running ? 20 : 8)
    pitch = lift * (running ? 1.15 : 0.56) * (1.55 - swing)
    flex =
      limb.flex +
      (running ? 0.42 : 0.12) * Math.cos(tau * (step - stance)) -
      recovery * (running ? 0.67 : 0.38)
    if (running) offset = -6 - 11 * lift
  }
  // Solve to the paw, then split the lower segment at the wrist or hock.
  const along = limb.shinLength + limb.pasternLength * Math.cos(flex)
  const across = limb.pasternLength * Math.sin(flex)
  placeFoot(
    bones,
    { ...limb, lower: Math.hypot(along, across) },
    limb.footY + height,
    limb.footZ - limb.stagger + reach + offset,
    pitch,
    reach * (front ? 0.18 : 0.14) - limb.stagger,
    front ? -6 * lift : 0,
    { cushion: 7, support: front ? 0.65 * (1 - smoothstep(lift, 0, 0.45)) : 0 }
  )
  const shin = bones[limb.index + 1]
  shin.rotation.x += limb.shinAngle - Math.atan2(across, along) - limb.shin
  shin.children[0].rotation.x = flex - limb.flex
  if (front) {
    const paw = bones[limb.index + 2]
    const wrist = shin.rotation.x + shin.children[0].rotation.x
    const follow =
      smoothstep(swing, 0, running ? 0.36 : 0.43) *
      (1 - smoothstep(swing, 0.7, 1))
    paw.rotation.x = MathUtils.lerp(
      paw.rotation.x,
      wrist + (running ? 0.95 : 0.59),
      follow
    )
    const shoulder = bones[3].children[limb.x < 0 ? 0 : 1]
    shoulder.position.z +=
      0.5 *
      (shin.position.z - limb.kneeZ / 100 - 0.125 * Math.sin(shin.rotation.x))
    shoulder.position.y +=
      0.2 * (shin.position.y - limb.kneeY / 100) + lift * 0.045
    shoulder.rotation.x = 0.23 * shin.rotation.x
    shoulder.position.x += Math.sign(limb.x) * lift * 0.01
  }
}

export function wolfStride(bones: Bone[], phase: number, running: boolean) {
  const [body, head, tail, chest, hip] = bones
  const t = tau * (phase - (running ? 1.5 / 32 : 0))
  if (running) {
    const pitch = 0.088 * Math.cos(t - 1)
    const gather = Math.cos(t - 2.55)
    body.rotation.x = pitch
    body.position.z = -0.58 * Math.sin(pitch)
    body.position.y = -0.027 + 0.041 * Math.cos(t + 0.65)
    chest.position.z -= 0.026 * gather
    hip.position.z += 0.03 * gather
    chest.rotation.x = 0.09 * gather
    hip.rotation.x = -0.12 * gather
    head.position.y -= 0.064
    head.position.z -= 0.024 * gather
    head.rotation.x = 0.105 - pitch + 0.036 * Math.sin(t)
    head.children[1].rotation.x = 0.15 + 0.026 * Math.cos(t)
    tail.position.z += 0.03 * gather
    tail.rotation.x = 0.66 - pitch + 0.095 * Math.sin(t)
    tail.children[0].rotation.x = 0.09 * Math.sin(t - 0.95)
    tail.rotation.y = 0.06 * Math.sin(t)
  } else {
    body.position.y = 0.009 * Math.sin(2 * t)
    head.rotation.x = 0.045 * Math.sin(2 * t)
    tail.rotation.y = 0.14 * Math.sin(t)
    tail.rotation.x = 0.04 * Math.cos(t)
  }
  const touchdown = running ? runTouchdown : walkTouchdown
  for (const [i, limb] of wolfLegs.entries())
    stepWolf(bones, limb, (phase + 1 - touchdown[i]) % 1, running)
}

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
  chest.children[0].position.x +=
    0.041 * shoulders + 0.04 * (ease(0.36, 0.49) - ease(0.49, 0.63))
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
  head.position.y += 0.25 * rear - 0.492 * drop + 0.004 * settle + 0.045 * nod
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
  tail.position.y += hip.position.y - 0.58 - 0.03 * haunches
  tail.position.z += drift
  tail.rotation.set(
    0.28 * (ease(0.06, 0.23) - sweep) + 0.76 * sink,
    0.43 * sweep - 0.21 * relax,
    0.45 * haunches,
    'YXZ'
  )

  for (const limb of wolfLegs) {
    const front = limb.z > 0
    const underneath = limb.x < 0
    const trunk = front ? chest : hip
    const roll = front ? shoulders : haunches
    const anchor = bones[limb.index].position.clone()
    anchor.z -= front ? 0.28 : -0.34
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

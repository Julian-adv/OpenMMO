import { MathUtils, type Bone } from 'three'
import { shortestWrappedDeltaX } from '../../../terrain/world-wrap'
import type { Position } from '../../../utils/movementUtils'
import {
  boarLegs,
  boarStrides,
  flinchNeck,
  hoofedHitDuration,
  pulse,
} from './hoofedMotion'
import { footSwing, placeFoot, tiltLeg } from './leg'

const { smoothstep } = MathUtils
const walk = [0, 0.5, 0.78, 0.28]
const gallop = [0.095, 0, 0.54, 0.45]

function lean(body: Bone, pitch: number, drop: number, forward = 0) {
  body.rotation.x = pitch
  body.position.y = 0.51 * (1 - Math.cos(pitch)) - drop
  body.position.z = forward - 0.51 * Math.sin(pitch)
}

export function boarIdle(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const t = phase * 2 * Math.PI
  const root = smoothstep(phase, 0.05, 0.23) - smoothstep(phase, 0.62, 0.75)
  const nudge = pulse(phase, 0.27, 0.31, 0.38) + pulse(phase, 0.48, 0.52, 0.6)
  const listen = pulse(phase, 0.68, 0.8, 1)
  body.position.y = 0.006 * Math.sin(t * 3) - 0.018 * root
  head.rotation.set(
    0.63 * root - 0.09 * nudge - 0.1 * listen + 0.014 * Math.sin(t * 6),
    0.19 * root * Math.sin(t * 2) - 0.22 * listen,
    0.07 * nudge
  )
  tail.rotation.z = 0.34 * Math.sin(t * 8) * pulse(phase, 0.34, 0.51, 0.68)
  for (const leg of boarLegs)
    placeFoot(bones, leg, leg.footY, leg.footZ, 0, 0, 0, {
      support: leg.z > 0 ? 1 : 0,
    })
}

export function boarRunRate(
  previous: Position | undefined,
  current: Position,
  expected: number
) {
  if (!previous || expected <= 0) return 1
  const travel = Math.hypot(
    shortestWrappedDeltaX(previous.x, current.x),
    current.z - previous.z
  )
  return travel > 2 * expected ? 1 : travel / expected
}

export function boarStride(bones: Bone[], phase: number, running: boolean) {
  const [body, head, tail] = bones
  const t = phase * 2 * Math.PI
  const beat = Math.cos(2 * t - 1.35)
  const pitch = running ? 0.09 * Math.cos(t - 0.65) : 0.02 * beat
  lean(body, pitch, running ? 0.019 + 0.026 * beat : 0.008 + 0.01 * beat)
  head.rotation.x = running
    ? 0.065 + 0.056 * Math.cos(t - 1.25) - pitch
    : 0.31 + 0.048 * Math.cos(2 * t - 1.9) - pitch
  head.rotation.y = (running ? 0.022 : 0.064) * Math.sin(t)
  tail.rotation.x = running ? 1.24 + 0.18 * Math.sin(t - 1) : 0.14 + 0.07 * beat
  tail.rotation.z = 0.16 * Math.sin(t - 0.35)
  for (const [i, leg] of boarLegs.entries()) {
    const front = leg.z > 0
    const step = (phase + (running ? gallop : walk)[i]) % 1
    const { reach, lift, swing } = footSwing(
      step,
      running ? 0.28 : 0.61,
      boarStrides[running ? 1 : 0] * 100
    )
    const travel = reach + (running ? (front ? 6.5 : -6.5) : 0)
    const rise = lift * (running ? 13 : 6)
    const fold = lift * (1 + 0.5 * Math.cos(Math.PI * swing))
    placeFoot(
      bones,
      leg,
      leg.footY + rise,
      leg.footZ + travel,
      fold * (front ? 0.62 : 0.39),
      travel * 0.32,
      0,
      { support: front ? 1 - smoothstep(lift, 0, 0.32) : 0, cushion: 2 }
    )
  }
}

export function boarStrike(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const brace = pulse(phase, 0, 0.26, 0.49)
  const drive = pulse(phase, 0.26, 0.5, 0.96)
  const recover = pulse(phase, 0.53, 0.68, 1)
  lean(
    body,
    0.09 * brace - 0.08 * drive,
    0.05 * brace + 0.035 * recover,
    0.23 * drive - 0.065 * brace
  )
  head.rotation.set(
    0.35 * brace - 0.32 * drive + 0.14 * recover,
    -0.14 * drive,
    0.12 * drive
  )
  tail.rotation.x = 0.8 * drive
  for (const leg of boarLegs) {
    const front = leg.z > 0
    const lead = leg.x < 0
    const step = !front
      ? 0
      : lead
        ? smoothstep(phase, 0.2, 0.47) - smoothstep(phase, 0.7, 0.99)
        : smoothstep(phase, 0.34, 0.61) - smoothstep(phase, 0.63, 0.89)
    const lift = 4 * step * (1 - step)
    placeFoot(
      bones,
      leg,
      leg.footY + 8 * lift,
      leg.footZ + (lead ? 26 : 14) * step,
      0.42 * lift,
      0,
      0,
      { support: front ? 0.85 * (1 - lift) : 0 }
    )
  }
}

export function boarHit(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const t = phase * hoofedHitDuration
  const recoil = pulse(t, 0, 0.08, 0.29)
  const brace = pulse(t, 0.045, 0.16, hoofedHitDuration)
  lean(body, 0.06 * brace - 0.065 * recoil, 0.047 * brace, -0.075 * recoil)
  flinchNeck(head, t)
  head.rotation.y = -0.2 * recoil
  tail.rotation.x = 0.55 * brace
  for (const leg of boarLegs) {
    const lift = leg.z > 0 && leg.x < 0 ? pulse(t, 0.035, 0.13, 0.26) : 0
    placeFoot(
      bones,
      leg,
      leg.footY + 7 * lift,
      leg.footZ - 5 * lift,
      0.46 * lift
    )
  }
}

export const boarFallDuration = 1.6
export const boarKneeImpact = 0.5
export const boarSideImpact = 0.9

export function boarFall(bones: Bone[], phase: number) {
  const [body, head, tail] = bones
  const t = phase * boarFallDuration
  const ease = (start: number, end: number) => smoothstep(t, start, end)
  const toss = pulse(t, 0, 0.12, 0.4)
  const rear = pulse(t, 0.015, 0.225, boarKneeImpact)
  const buckle = ease(0.28, boarKneeImpact) ** 1.7
  const brace = pulse(t, boarKneeImpact, 0.58, 0.71)
  const sink = ease(0.49, 0.78) ** 1.6
  const tip = ease(0.48, boarSideImpact) ** 2
  const rebound = pulse(t, boarSideImpact, 1.01, 1.17)
  const settle = ease(boarSideImpact, 1.36)
  const drop = 0.149 * buckle + 0.059 * sink - 0.045 * brace
  const drift = 0.19 * ease(0.32, 0.6) + 0.055 * tip
  lean(body, 0.29 * (buckle - sink) - 0.105 * brace, drop, drift)

  // Pivot about the hind hooves before the forelegs give way.
  const angle = 0.54 * rear
  body.rotation.x -= angle
  body.position.y += 0.35 * Math.sin(angle) + 0.05 * (1 - Math.cos(angle))
  body.position.z += 0.05 * Math.sin(angle) - 0.35 * (1 - Math.cos(angle))

  for (const leg of boarLegs) {
    const front = leg.z > 0
    const under = leg.x < 0
    const reach = front ? pulse(t, 0.04, under ? 0.2 : 0.27, boarKneeImpact) : 0
    const slide = front ? (under ? 24 : 11) * buckle : 7 * buckle - 5 * sink
    const release = ease(0.69, under ? boarSideImpact : 1.25)
    const kick = under
      ? 0
      : front
        ? pulse(t, boarSideImpact, 1.05, 1.26)
        : pulse(t, 0.82, 0.98, 1.29)
    placeFoot(
      bones,
      leg,
      leg.footY +
        (under ? 46 : 37) * reach -
        9 * release +
        (front ? 10 : -6) * kick,
      leg.footZ +
        (under ? 14 : 26) * reach +
        slide +
        (front ? (under ? 22 : 14) : under ? -8 : 19) * release -
        (front ? 19 : 27) * kick,
      1.15 * reach + (front ? 0.43 : -0.27) * (release + kick)
    )
    tiltLeg(
      bones,
      leg,
      under ? -0.19 * release ** 2 : -0.77 * ease(0.74, 1.38) + 0.43 * kick
    )
  }

  head.rotation.set(
    -0.56 * toss - 0.21 * buckle + 0.38 * sink + 0.27 * rebound,
    -0.35 * toss - 0.108 * tip + 0.16 * rebound - 0.072 * settle,
    0.36 * toss + 0.075 * tip - 0.24 * rebound
  )
  tail.rotation.x = 1.46 * pulse(t, 0.03, 0.24, 0.82) - 0.26 * sink
  tail.rotation.z = -0.7 * pulse(t, 0.81, 0.97, 1.35)

  // Swing the hindquarters around the planted shoulder.
  const roll = 0.085 * buckle + 1.5 * tip - 0.31 * rebound - 0.045 * settle
  const yaw = 0.58 * tip - 0.07 * settle
  body.rotation.set(body.rotation.x, yaw, roll, 'YZX')
  const offset = (drop + 0.12) * Math.sin(roll)
  body.position.x = offset * Math.cos(yaw) - 0.29 * Math.sin(yaw)
  body.position.z += 0.29 * (1 - Math.cos(yaw)) - offset * Math.sin(yaw)
  body.position.y =
    body.position.y * Math.cos(roll) +
    0.18 * Math.sin(roll) +
    0.08 * tip ** 3 +
    0.029 * rebound
}

import { MathUtils, type Bone, type Object3D } from 'three'
import { deerLegs } from './hoofedMotion'
import { placeFoot, tiltLeg } from './leg'

export const deerHitDuration = 0.4

function pulse(t: number, start: number, peak: number, end: number) {
  return (
    MathUtils.smoothstep(t, start, peak) - MathUtils.smoothstep(t, peak, end)
  )
}

export function flinchNeck(neck: Object3D, t: number) {
  const jolt = pulse(t, 0, 0.075, 0.22)
  const recover = pulse(t, 0.09, 0.2, deerHitDuration)
  neck.rotation.x = -0.31 * jolt + 0.19 * recover
  neck.rotation.z = 0.23 * jolt - 0.055 * recover
}

export function deerHit(bones: Bone[], phase: number) {
  const [body, neck, tail] = bones
  const t = phase * deerHitDuration
  const recoil = pulse(t, 0, 0.075, 0.29)
  const brace = pulse(t, 0.015, 0.13, deerHitDuration)
  const pitch = 0.085 * brace - 0.05 * recoil
  body.rotation.x = pitch
  body.position.z = -0.81 * Math.sin(pitch) - 0.09 * recoil
  body.position.y = -0.072 * brace - 0.018 * recoil
  flinchNeck(neck, t)
  const toss = pulse(t, 0.04, 0.115, 0.32)
  neck.children[0].rotation.set(0.21 * toss, -0.24 * toss, -0.1 * toss)
  tail.rotation.x = 0.54 * pulse(t, 0.035, 0.14, 0.38)
  for (const leg of deerLegs) {
    const lift = leg.z > 0 && leg.x < 0 ? pulse(t, 0.015, 0.11, 0.245) : 0
    placeFoot(
      bones,
      leg,
      leg.footY + 10 * lift,
      leg.footZ - 6 * lift,
      0.55 * lift,
      0,
      0,
      { support: leg.z > 0 && leg.x > 0 ? 0.65 : 0 }
    )
  }
}

export const deerFallDuration = 1.5

export function deerFall(bones: Bone[], phase: number, stag: boolean) {
  const [body, neck, tail] = bones
  const head = neck.children[0]
  const t = phase * deerFallDuration
  const ease = (start: number, end: number) =>
    MathUtils.smoothstep(t, start, end)
  const recoil = pulse(t, 0, 0.12, 0.36)
  const buckle = ease(0.14, 0.56) ** 1.6
  const sink = ease(0.34, 0.8) ** 1.7
  const tip = ease(0.4, 1.04) ** 1.4
  const settle = ease(1.04, 1.33)
  const bounce = pulse(t, 0.56, 0.63, 0.76)
  const impact = pulse(t, 1.03, 1.1, 1.24)
  const roll = 0.09 * buckle + 1.49 * tip - 0.064 * impact - 0.04 * settle
  const pitch = 0.38 * (buckle - sink) - 0.05 * recoil - 0.045 * bounce
  const drift = -0.04 * recoil + 0.13 * ease(0.2, 0.72)
  const drop = 0.028 * recoil + 0.31 * buckle + 0.15 * sink - 0.022 * bounce

  // Plant the hooves in the pitch plane before rolling onto the shoulder.
  body.rotation.x = pitch
  body.position.z = drift - 0.81 * Math.sin(pitch)
  body.position.y = 0.81 * (1 - Math.cos(pitch)) - drop
  for (const leg of deerLegs) {
    const front = leg.z > 0
    const underneath = leg.x < 0
    const lift = front && underneath ? pulse(t, 0.12, 0.32, 0.55) : 0
    const slide = front ? (underneath ? 9 : 26) * buckle : -11 * sink
    const release = underneath ? ease(0.745, 1.035) : ease(0.75, 1.18)
    const reach = front ? (underneath ? 40 : -6) : underneath ? -24 : 13
    const twitch = underneath
      ? 0
      : front
        ? pulse(t, 1.06, 1.14, 1.29)
        : pulse(t, 1.09, 1.17, 1.35)
    placeFoot(
      bones,
      leg,
      leg.footY +
        12 * lift -
        (underneath ? 26 : 17) * release +
        (front ? 6 : -5) * twitch,
      leg.footZ + slide + reach * release - (front ? 8 : 10) * twitch,
      0.95 * lift +
        (front ? 0.48 : -0.31) * release +
        (front ? 0.33 : -0.19) * twitch
    )

    if (!underneath) {
      const relax = ease(front ? 0.84 : 0.89, front ? 1.23 : 1.32)
      tiltLeg(bones, leg, -0.49 * relax + 0.12 * twitch)
    }
  }

  const stretch = ease(0.14, 0.54)
  const headDrop = ease(0.54, 1.08)
  const nod = pulse(t, 1.055, 1.13, 1.31)
  neck.rotation.set(
    -0.31 * recoil +
      0.54 * stretch +
      0.07 * bounce +
      0.27 * headDrop +
      0.095 * nod,
    -0.14 * headDrop - 0.03 * settle,
    0.24 * recoil +
      0.1 * stretch +
      0.115 * headDrop -
      0.06 * nod +
      0.035 * settle,
    'ZXY'
  )
  head.rotation.set(
    0.22 * recoil - 0.32 * stretch - 0.2 * headDrop - 0.055 * nod,
    -0.19 * recoil + 0.02 * headDrop,
    (stag ? -0.61 : -0.85) * headDrop
  )
  tail.rotation.x = 0.24 * recoil - 0.29 * ease(0.36, 1.25)

  body.rotation.set(pitch, 0, roll, 'ZXY')
  const y = body.position.y
  body.position.x = (drop + 0.045) * Math.sin(roll) - 0.09 * tip
  body.position.y =
    y * Math.cos(roll) +
    0.15 * Math.sin(roll) +
    0.05 * tip -
    0.008 * ease(0.8, 0.95) -
    0.016 * impact
}

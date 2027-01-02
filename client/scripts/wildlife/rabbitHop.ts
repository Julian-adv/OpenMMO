import { MathUtils, type Bone } from 'three'
import { leg, placeFoot } from './leg'

export const rabbitStride = 0.6
const strideCm = 100 * rabbitStride

// Rest positions in cm. Each left/right pair moves together in the YZ plane.
export const foreleg = leg(3, 16, 9, 10, 3, 2, 10)
export const hindleg = leg(6, 17, -11, 10, -2.5, 2.4, -12)
export const toeOffset = 9

// Bake a second pivot so the toes don't swing underground during crossfades.
export function placeToes(bones: Bone[]) {
  const paw = bones[hindleg.index + 2]
  const toes = bones[hindleg.index + 3]
  toes.quaternion.copy(paw.quaternion)
  toes.position.copy(paw.position)
  toes.translateZ(toeOffset / 100)
}

function ramp(t: number) {
  if (t <= 0) return 0
  return t < 0.16 ? (t * t) / 0.32 : t - 0.08
}

export function rabbitHop(bones: Bone[], phase: number) {
  const body = bones[0]
  const push = MathUtils.smoothstep(phase, 0.12, 0.28)
  const air = MathUtils.smoothstep(phase, 0.28, 0.78)
  const land = MathUtils.smoothstep(phase, 0.78, 0.94)
  const lift = MathUtils.smoothstep(phase, 0.13, 0.39)
  const reach = MathUtils.smoothstep(phase, 0.43, 0.78)
  const kick = MathUtils.smoothstep(phase, 0.28, 0.46)
  const fold = MathUtils.smoothstep(phase, 0.48, 0.83)
  const settle = MathUtils.smoothstep(phase, 0.73, 0.91)
  const crouch =
    MathUtils.smoothstep(phase, 0, 0.12) -
    push +
    land -
    MathUtils.smoothstep(phase, 0.94, 1)
  const flight = MathUtils.clamp((phase - 0.28) / 0.5, 0, 1)
  const arc = 38 * flight * (1 - flight)
  const height = 5 * (push - land) + arc - 2 * crouch
  const pitch = -0.26 * push + 0.52 * air - 0.26 * land
  body.rotation.x = pitch
  body.position.set(
    0,
    (height + 16 * (1 - Math.cos(pitch))) / 100,
    -0.16 * Math.sin(pitch)
  )

  // Accelerate from rest, coast in flight, then brake over the planted forepaws.
  const travel = (strideCm * (ramp(phase - 0.12) - ramp(phase - 0.78))) / 0.66
  const frontLift = lift - reach
  placeFoot(
    bones,
    foreleg,
    foreleg.footY + arc + 9 * frontLift,
    foreleg.footZ -
      travel * (1 - lift) +
      1.5 * frontLift +
      Math.min(8, strideCm - travel) * reach,
    1.2 * frontLift
  )
  const roll = 2.48 * (kick - MathUtils.smoothstep(phase, 0.54, 0.89))
  // Keep the tip of the long hind paw above ground as the ankle rolls.
  const toeClearance =
    6 * Math.sin(roll) + Math.hypot(2.4 * Math.cos(roll), 9 * Math.sin(roll))
  const hockY = toeClearance + 7 * kick * (1 - settle)
  placeFoot(
    bones,
    hindleg,
    hockY,
    hindleg.footZ -
      travel * (1 - kick) -
      17 * (kick - fold) +
      (60 - travel) * settle,
    roll
  )
  placeToes(bones)
  body.position.z += (travel / strideCm - phase) * rabbitStride
}

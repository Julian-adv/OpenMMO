import { MathUtils, type Bone } from 'three'
import { deerLegs, deerStrides } from './hoofedMotion'
import { footSwing, placeFoot } from './leg'

export const deerHock = { y: 31, z: -43 }
const touchdown = [29 / 32, 0, 6 / 32, 9 / 32]
const hind = deerLegs[2]
const shin = Math.hypot(hind.kneeY - deerHock.y, hind.kneeZ - deerHock.z)
const cannon = Math.hypot(deerHock.y - hind.footY, deerHock.z - hind.footZ)
const shinAngle = Math.atan2(hind.kneeZ - deerHock.z, hind.kneeY - deerHock.y)
const cannonAngle = Math.atan2(deerHock.z - hind.footZ, deerHock.y - hind.footY)

function hindStep(
  bones: Bone[],
  leg: typeof hind,
  reach: number,
  lift: number,
  flex: number
) {
  // Solve knee to hoof as one segment, then unfold it at the hock.
  const along = shin + cannon * Math.cos(flex)
  const across = cannon * Math.sin(flex)
  const lower = Math.hypot(along, across)
  placeFoot(
    bones,
    { ...leg, lower },
    leg.footY + lift * 24,
    leg.footZ + reach - 9,
    lift * 1.05,
    reach * 0.2,
    0,
    { cushion: 8 }
  )
  const knee = bones[leg.index + 1]
  knee.rotation.x += leg.shinAngle + Math.atan2(across, along) - shinAngle
  knee.children[0].rotation.x = shinAngle - cannonAngle - flex
}

export function deerRun(bones: Bone[], phase: number, stag: boolean) {
  const [body, neck, tail] = bones
  const t = 2 * Math.PI * phase
  const pitch = (stag ? 0.082 : 0.1) * Math.cos(t - 0.38)
  const arc = Math.cos(t - 2 * Math.PI * 0.73)
  body.rotation.x = pitch
  body.position.z = -0.81 * Math.sin(pitch)
  body.position.y =
    -0.012 + (stag ? 0.068 : 0.072) * arc + 0.81 * (1 - Math.cos(pitch))
  const stretch = stag
    ? 0.18 + 0.17 * Math.cos(t - 4.27)
    : 0.225 + 0.18 * Math.cos(t - 4.27)
  neck.rotation.x = stretch - pitch
  // Counter the neck pitch so the rack stays level through the bound.
  const nod = stag ? 0.018 * Math.sin(t - 0.32) : 0.04 * Math.sin(t)
  neck.children[0].rotation.x = nod - stretch
  tail.rotation.x = stag
    ? 0.32 + 0.12 * Math.sin(t - 0.4)
    : 0.65 + 0.18 * Math.sin(t - 0.4)
  tail.rotation.y = 0.08 * Math.sin(t)

  for (const [i, leg] of deerLegs.entries()) {
    const step = (phase + 1 - touchdown[i]) % 1
    const { reach, lift, swing } = footSwing(step, 0.25, deerStrides[1] * 100)
    if (leg.z > 0) {
      placeFoot(
        bones,
        leg,
        leg.footY + lift * (23 + 14 * swing),
        leg.footZ + reach + 9,
        lift * 1.24,
        reach * 0.26,
        0,
        { support: 1 - MathUtils.smoothstep(lift, 0, 0.51), cushion: 10 }
      )
    } else {
      const flex =
        0.58 +
        0.22 * Math.cos(2 * Math.PI * (step - 0.05)) +
        lift * (0.7 + 0.6 * swing)
      hindStep(bones, leg, reach, lift * (1.46 - 0.92 * swing), flex)
    }
  }
}

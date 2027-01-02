import { MathUtils, Quaternion, Vector3, type Bone } from 'three'

const zAxis = new Vector3(0, 0, 1)

export function leg(
  index: number,
  y: number,
  z: number,
  kneeY: number,
  kneeZ: number,
  footY: number,
  footZ: number,
  x = 0
) {
  return {
    index,
    x,
    y,
    z,
    kneeY,
    kneeZ,
    footY,
    footZ,
    upper: Math.hypot(kneeY - y, kneeZ - z),
    lower: Math.hypot(footY - kneeY, footZ - kneeZ),
    thighAngle: Math.atan2(z - kneeZ, y - kneeY),
    shinAngle: Math.atan2(kneeZ - footZ, kneeY - footY),
  }
}

export function footSwing(step: number, stance: number, stride: number) {
  const swing = Math.max(0, (step - stance) / (1 - stance))
  const reach = stride * (stance / 2 - step + MathUtils.smoothstep(swing, 0, 1))
  return { swing, reach, lift: Math.sin(Math.PI * swing) ** 2 }
}

export function bentLowerLeg(shin: number, pastern: number, flex: number) {
  if (flex === 0) return { length: shin + pastern, angle: 0 }
  const along = shin + pastern * Math.cos(flex)
  const across = pastern * Math.sin(flex)
  return { length: Math.hypot(along, across), angle: Math.atan2(across, along) }
}

export function placeFoot(
  bones: Bone[],
  rest: ReturnType<typeof leg>,
  targetY: number,
  targetZ: number,
  pitch: number,
  slide = 0,
  rise = 0,
  { support = 0, cushion = 0 } = {}
) {
  const body = bones[0]
  const c = Math.cos(body.rotation.x)
  const s = Math.sin(body.rotation.x)
  const dy = targetY - body.position.y * 100
  const dz = targetZ - body.position.z * 100
  const footY = c * dy + s * dz
  const footZ = c * dz - s * dy
  const { index, upper, lower } = rest
  const z = rest.z + slide
  const reach = upper + lower - (rest.thighAngle === 0 ? 0 : 0.15)
  const extendedY =
    footY + Math.sqrt(Math.max(0, reach * reach - (footZ - z) ** 2))
  const limit = rest.y + rise
  // Round the extension limit so the knee straightens gradually.
  const slack = Math.max(0, cushion - Math.abs(limit - extendedY))
  const y = MathUtils.lerp(
    Math.min(limit, extendedY) -
      (cushion ? (slack * slack) / (4 * cushion) : 0),
    extendedY,
    support
  )
  bones[index].position.set(rest.x / 100, y / 100, z / 100)
  const distance = Math.hypot(footY - y, footZ - z)
  const bend = Math.acos(
    MathUtils.clamp(
      (upper * upper + distance * distance - lower * lower) /
        (2 * upper * distance),
      -1,
      1
    )
  )
  const angle =
    Math.atan2(z - footZ, y - footY) + (rest.thighAngle > 0 ? bend : -bend)
  const kneeY = y - upper * Math.cos(angle)
  const kneeZ = z - upper * Math.sin(angle)
  bones[index].rotation.x = angle - rest.thighAngle
  const shin = bones[index + 1]
  shin.position.set(rest.x / 100, kneeY / 100, kneeZ / 100)
  shin.rotation.x = Math.atan2(kneeZ - footZ, kneeY - footY) - rest.shinAngle
  const paw = bones[index + 2]
  paw.position.set(rest.x / 100, footY / 100, footZ / 100)
  paw.rotation.x = pitch - body.rotation.x
}

// Solve in the leg's bend plane, then tilt it toward the paw.
export function foldLeg(
  bones: Bone[],
  limb: ReturnType<typeof leg>,
  anchor: Vector3,
  x: number,
  y: number,
  z: number,
  pitch: number
) {
  const dx = x - anchor.x * 100
  const dy = anchor.y * 100 - y
  placeFoot(
    bones,
    limb,
    limb.y - Math.hypot(dx, dy),
    limb.z + z - anchor.z * 100,
    pitch
  )
  tiltLeg(bones, limb, Math.atan2(dx, dy), anchor)
}

export function tiltLeg(
  bones: Bone[],
  limb: ReturnType<typeof leg>,
  angle: number,
  anchor = bones[limb.index].position
) {
  const roll = new Quaternion().setFromAxisAngle(zAxis, angle)
  const upper = bones[limb.index]
  for (const joint of [bones[limb.index + 1], bones[limb.index + 2]]) {
    joint.position.sub(upper.position).applyQuaternion(roll).add(anchor)
    joint.quaternion.premultiply(roll)
  }
  upper.position.copy(anchor)
  upper.quaternion.premultiply(roll)
}

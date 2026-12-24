import { MathUtils, type Bone } from 'three'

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

export function placeFoot(
  bones: Bone[],
  rest: ReturnType<typeof leg>,
  targetY: number,
  targetZ: number,
  pitch: number,
  slide = 0,
  rise = 0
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
  const reach = upper + lower - 0.15
  const y = Math.min(
    rest.y + rise,
    footY + Math.sqrt(Math.max(0, reach * reach - (footZ - z) ** 2))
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
    Math.atan2(z - footZ, y - footY) + Math.sign(rest.thighAngle) * bend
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

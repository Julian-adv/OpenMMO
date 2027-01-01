import { MathUtils, Vector3, type BufferGeometry } from 'three'
import { bearLegs, bearLeg, bearLegJoints, bearSpine } from './bearMotion'
import type { Sculpt } from './models'

const fur = 0x604333
const shadow = 0x34241f
const muzzle = 0x8c6b50
const lip = 0x241a19
const nose = 0x211c1b

function paws(m: Sculpt, limb: (typeof bearLegs)[number]) {
  const { index, x, footZ } = limb
  const front = footZ > 0
  const paw = index + 2
  const toes = [-2, -1, 0, 1, 2].map((i) => ({
    x: x + 4.35 * i,
    z: footZ + (front ? 19 : 17) - i * i * 1.1,
  }))
  for (const toe of toes)
    m.loft(
      [
        [toe.z - 6, 5.1, 2.4, 3.6],
        [toe.z, 5, 2.8, 4.1],
        [toe.z + 2, 4.5, 1.9, 3.2],
        [toe.z + 2.8, 4.3, 0, 0],
      ],
      shadow,
      shadow,
      paw,
      toe.x,
      false,
      6
    )
  const start = m.vertexCount
  for (const toe of toes) {
    const length = front ? 7 : 4.5
    const z = toe.z
    m.loft(
      [
        [z, 5.5, 1.4, 1.6, 0x483626],
        [z + 2, 5.2, 1.25, 1.4, 0x7e6651],
        [z + length * 0.8, 3.6, 0.72, 0.94],
        [z + length, 1.6, 0, 0],
      ],
      0xaa9374,
      0x695441,
      paw,
      toe.x,
      false,
      6
    )
  }
  m.bare(start, 'horn')
}

function legs(m: Sculpt) {
  for (const limb of bearLegs) {
    const { x, z, kneeZ } = limb
    const front = z > 0
    m.loft(
      [
        [0, z + 3, 0, 0, shadow],
        [0.8, z + 3, 10, 14, shadow],
        [5, z + 3, 11.7, 16, shadow],
        [10, z + 1, 11, 14, shadow],
        [16, z - 1, 10, 11, shadow],
        [24, z - (front ? 2 : 5), 10.6, 12, shadow],
        [34, z - 4, 12, 14, 0x402a21],
        [44, kneeZ - (front ? 0 : 6), 13, 17, 0x493023],
        [56, kneeZ, 15, front ? 20 : 23, 0x513526],
        [68, z, 16, front ? 22 : 24, 0x593e2c],
        [81, z, 16, 22],
        [93, z, 13, 19],
        [104, z, 10, 13],
        [110, z, 0, 0],
      ],
      fur,
      fur,
      bearLeg(m, limb),
      x,
      true,
      16
    )
    paws(m, limb)
  }
}

function face(m: Sculpt, head: number) {
  const eyes = m.joint(
    0,
    102 - m.pivots[head][1],
    112 - m.pivots[head][2],
    head
  )
  for (const side of [-1, 1]) {
    m.loft(
      [
        [82, 116, 0, 0],
        [84, 117, 5.7, 6.6],
        [87, 118, 6.1, 7.7],
        [90, 117, 5.5, 6.8, 0x815e40],
        [91, 117, 4.1, 5.5, shadow],
        [89, 116, 3.5, 4.5, 0x261b19],
        [88, 116, 0, 0, lip],
      ],
      fur,
      shadow,
      head,
      [17, 18, 18.5, 18.7, 18.5, 18, 18].map((x) => x * side)
    )
  }
  m.loft(
    [
      [106, 83, 9, 7, shadow],
      [114, 79, 9.5, 6, shadow],
      [123, 79, 8.9, 6.1, 0x473124],
      [129, 79, 7.5, 5.8, 0x563e2d],
      [132, 79, 5.3, 4.5, 0x634938],
      [134, 80, 0, 0],
    ],
    fur,
    shadow,
    head
  )
  const start = m.vertexCount
  m.loft(
    [
      [110, 79, 8.2, 1],
      [117, 79.6, 9.25, 1.6],
      [125, 80.25, 8.95, 1.7],
      [131, 80, 7, 1],
      [133, 80.5, 4, 0.8],
      [134, 80.5, 0, 0],
    ],
    lip,
    lip,
    head
  )
  m.loft(
    [
      [130, 92, 5, 3],
      [133, 91.8, 7.1, 4.6],
      [136, 91.3, 7.6, 5.1, nose, 5.3],
      [137, 91.8, 7.4, 4.15, nose, 5.4],
      [138, 92, 6.7, 3.4, nose, 5.1],
      [139, 92, 5.3, 2.8, nose, 4.5],
      [139.45, 92, 3.5, 2.6, nose, 4.2],
      [139.75, 91.5, 2, 1.9, nose, 3.2],
      [139.85, 91, 0, 0],
    ],
    nose,
    0x120f10,
    head,
    0,
    false,
    24
  )
  m.bare(start, 'horn')
  const eyeStart = m.vertexCount
  for (const side of [-1, 1]) {
    m.oval(eyes, 0x201717, side * 8.65, 102, 110.4, 2.3, 1.45, 2.17, 12, 6)
    m.oval(eyes, 0x80512d, side * 9.25, 102, 111.6, 1.02, 0.98, 0.92, 10, 5)
    m.oval(eyes, 0x0f0c0b, side * 9.5, 102, 111.88, 0.72, 0.78, 0.7, 8, 5)
  }
  m.bare(eyeStart, 'wet')
}

export function bear(m: Sculpt) {
  const head = m.joint(0, 96, 61)
  const tail = m.joint(0, 93, -65)
  m.loft(
    [
      [-81, 84, 0, 0],
      [-78, 85, 15, 21],
      [-72, 86, 24, 31],
      [-64, 87, 30, 36],
      [-53, 88, 34, 39],
      [-41, 88, 35, 39, fur, 42],
      [-29, 86, 34, 38, fur, 43],
      [-14, 84, 33, 38, fur, 44],
      [0, 84, 34, 41, fur, 46],
      [12, 85, 36, 46, 0x6c4d38, 48],
      [24, 87, 38, 52, 0x72523c, 48],
      [35, 89, 39, 54, 0x7c5a41, 48],
      [45, 90, 38, 51, 0x755139, 47],
      [55, 91, 35, 44, 0x694a36, 43],
      [66, 93, 31, 35, 0x64432f, 36],
      [74, 95, 28, 29, 0x60402e, 32],
      [82, 97, 26, 26, 0x64452e, 29],
      [90, 98, 24.5, 24, fur, 27],
      [97, 98, 22, 22, 0x765238, 24],
      [103, 98, 18.5, 20, 0x765238, 22],
      [106, 98, 16.3, 18.6, 0x77563a, 22],
      [108, 98, 14.5, 16.2, 0x6b4a33, 21],
      [109.5, 97, 12.9, 14.7, 0x60412e, 20],
      [111, 96, 11.4, 13, 0x694931, 17],
      [112, 95, 10.4, 12, 0x755237, 16],
      [113, 94, 9.8, 11.5, 0x805d40, 15],
      [116, 92, 10.9, 10, 0x836346, 14],
      [122, 90.5, 11.2, 8.5, muzzle, 13],
      [129, 89, 10.4, 8, muzzle, 11.8],
      [133, 88.5, 8.6, 6.5, 0x8e684a, 11.2],
      [136, 88.5, 6.1, 5.4, 0x614839, 9.8],
      [137, 88.5, 0, 0, lip],
    ],
    fur,
    shadow,
    bearSpine(m),
    0,
    false,
    32
  )
  m.coatEnd = m.vertexCount
  m.oval(tail, fur, 0, 86, -76, 7, 8, 7)
  legs(m)
  face(m, head)
}

export function shapeBear(geometry: BufferGeometry, coatEnd: number) {
  const { smoothstep } = MathUtils
  const { position, color } = geometry.attributes
  for (let i = 0; i < position.count; i++) {
    const x = Math.abs(position.getX(i)) * 100
    const y = position.getY(i) * 100
    const z = position.getZ(i) * 100
    if (z < 96) continue
    let depth = z
    if (i < coatEnd) {
      const brow = Math.hypot((x - 9) / 7, (y - 106 - 0.28 * (x - 9)) / 4.4)
      const socket = Math.hypot((x - 9) / 5, (y - 102) / 3.2)
      depth +=
        3.15 * (1 - smoothstep(brow, 0, 1.2)) -
        0.6 * (1 - smoothstep(socket, 0, 1))
      const jowl = smoothstep(z, 111, 120) * (1 - smoothstep(y, 80, 89))
      position.setX(i, position.getX(i) * (1 + 0.195 * jowl))
    } else if (z > 137) {
      const nostril = Math.hypot(
        (x - 4.8) / 2.5,
        (y - 92 - 0.35 * (x - 4.8)) / 1.8
      )
      const indent = 1 - smoothstep(nostril, 0.42, 1.12)
      depth -= 1.4 * indent
      const shade = 1 - 0.98 * indent
      color.setXYZ(
        i,
        color.getX(i) * shade,
        color.getY(i) * shade,
        color.getZ(i) * shade
      )
    }
    position.setZ(i, (depth - 3.6 * smoothstep(z, 113, 134)) / 100)
  }
  geometry.computeVertexNormals()
  const { normal, skinIndex } = geometry.attributes
  const direction = new Vector3()
  const flank = new Vector3()
  for (let i = coatEnd; i < position.count; i++) {
    if (!bearLegJoints.has(skinIndex.getX(i))) continue
    const y = position.getY(i)
    const blend = smoothstep(y, 0.38, 0.78)
    if (!blend) continue
    flank
      .set(position.getX(i), (y - 0.86) * 0.7, position.getZ(i) * 0.12)
      .normalize()
    direction
      .fromBufferAttribute(normal, i)
      .lerp(flank, blend * 0.92)
      .normalize()
    normal.setXYZ(i, direction.x, direction.y, direction.z)
  }
}

import { MathUtils, Vector3, type BufferGeometry } from 'three'
import type { Ring, Sculpt } from './models'
import { deerHock } from './deerRun'
import { boarLegs, deerLegs } from './hoofedMotion'

const ink = 0x251c1c
const cream = 0xffe8bc
const { smoothstep } = MathUtils

function foreleg(boar: boolean, z: number, dark: number): Ring[] {
  return boar
    ? [
        [3, z, 3.6, 4, dark],
        [7, z, 4, 4.6, dark],
        [12, z, 3.9, 4.6, dark],
        [17, z, 4.2, 5, dark],
        [22, z, 4.7, 5.7, dark],
        [26, z, 5.3, 6.5],
        [31, z, 6.4, 8],
        [37, z, 8, 10.4],
        [44, z, 9.7, 13],
        [53, z, 10.5, 15],
        [63, z, 8, 11],
        [70, z, 0, 0],
      ]
    : [
        [3, z, 2.5, 3, dark],
        [8, z, 2.9, 3.5, dark],
        [12, z, 2.6, 3, dark],
        [19, z, 2.45, 2.9, dark],
        [27, z, 2.5, 3, dark],
        [31, z, 2.8, 3.35, dark],
        [34, z, 3, 3.65, dark],
        [39, z, 3.05, 3.7],
        [45, z, 3.3, 4.2],
        [52, z, 4.1, 5.5],
        [59, z, 5.4, 7.5],
        [65, z, 6.6, 9.5],
        [73, z, 7.4, 11.2],
        [82, z, 7.7, 12],
        [91, z, 5, 9],
        [97, z, 0, 0],
      ]
}

function hindleg(boar: boolean, dark: number): Ring[] {
  return !boar
    ? [
        [3, -38, 2.7, 3, dark],
        [9, -41, 3.3, 4, dark],
        [14, -41, 2.6, 3, dark],
        [26, -43, 2.8, 3.6, dark],
        [31, -43, 3.4, 4.7, dark],
        [35, -42, 3.7, 5.4],
        [40, -39, 4.2, 6.2],
        [48, -35, 5.3, 8.6],
        [57, -32, 6.6, 11],
        [64, -33, 7.6, 14],
        [73, -37, 8.2, 16],
        [83, -38, 7.5, 14],
        [93, -38, 5, 10],
        [98, -38, 0, 0],
      ]
    : [
        [3, -35, 3.6, 4.2, dark],
        [8, -38, 4.2, 5.1, dark],
        [14, -39, 3.8, 4.8, dark],
        [18, -39, 4.4, 5.6, dark],
        [22, -37, 5.2, 6.8, dark],
        [28, -33, 6.8, 9.3],
        [34, -31, 8.1, 12],
        [41, -33, 9.6, 14.5],
        [51, -35, 10, 15.5],
        [60, -35, 7, 12],
        [67, -35, 0, 0],
      ]
}

function legs(m: Sculpt, fur: number, boar: boolean) {
  const dark = boar ? 0x493b32 : 0x805537
  const toe = boar ? 2.3 : 1.65
  const limbs = boar ? boarLegs : deerLegs
  for (const { x, y, z, kneeY, kneeZ, footY, footZ } of limbs) {
    m.joint(x, y, z)
    m.joint(x, kneeY, kneeZ)
    m.joint(x, footY, footZ)
  }
  for (const { x, y, z, kneeY, kneeZ, footZ, index } of limbs) {
    const front = z > 0
    const blend = y - (boar ? 7 : front ? 14 : 22)
    const hoof = index + 2
    const hock =
      !boar && !front
        ? m.joint(0, deerHock.y - kneeY, deerHock.z - kneeZ, index + 1)
        : index + 1
    const rings = front ? foreleg(boar, z, dark) : hindleg(boar, dark)
    m.loft(
      rings,
      fur,
      fur,
      (h) => {
        if (h > blend)
          return [index, 0, 1 - smoothstep(h, blend, boar ? y + 13 : y + 6)]
        if (h <= 12) return [hoof, hock, 1 - smoothstep(h, 5, 12)]
        if (!boar && !front && h <= 40)
          return [hock, index + 1, 1 - smoothstep(h, 26, 38)]
        return [index, index + 1, smoothstep(h, kneeY - 8, kneeY + 8)]
      },
      x,
      true
    )
    const toes = m.vertexCount
    for (const side of [-1, 1]) {
      m.loft(
        [
          [0, footZ + 2, 0, 0],
          [0.2, footZ + 2, toe, 5.6],
          [2.5, footZ + 2, toe + 0.12, 5.6],
          [5, footZ, toe, 3.6, dark],
          [6, footZ, 0, 0, dark],
        ],
        ink,
        ink,
        hoof,
        x + side * toe,
        true,
        10
      )
    }
    if (!boar) m.bare(toes, 'horn')
  }
}

function antler(m: Sculpt, head: number, side: number) {
  const start = m.vertexCount
  const base = 0x674431
  const bone = 0xc39560
  function branch(points: [x: number, y: number, z: number, radius: number][]) {
    m.loft(
      points.map(([, y, z, r]) => [
        y,
        z,
        r,
        r,
        r < 1.5 ? cream : r < 2.5 ? bone : base,
      ]),
      bone,
      bone,
      head,
      points.map(([x]) => side * x),
      true,
      10
    )
  }
  branch([
    [5, 146, 65, 3.4],
    [7, 153, 65, 3.8],
    [12, 161, 62, 3],
    [21, 170, 54, 2.8],
    [28, 178, 44, 2.5],
    [31, 186, 34, 2],
    [32, 193, 30, 1.3],
    [31, 200, 28, 0],
  ])
  branch([
    [10, 157, 63, 2.6],
    [13, 163, 69, 2],
    [14, 170, 73, 1.2],
    [13, 176, 74, 0],
  ])
  branch([
    [19, 168, 55, 2.6],
    [22, 175, 57, 2],
    [24, 184, 59, 1.3],
    [23, 192, 58, 0],
  ])
  branch([
    [27, 177, 45, 2.4],
    [34, 184, 46, 1.9],
    [37, 191, 47, 1.2],
    [38, 198, 46, 0],
  ])
  branch([
    [30, 184, 36, 1.9],
    [36, 189, 31, 1.5],
    [40, 195, 28, 0],
  ])
  m.bare(start, 'horn')
}

export function deer(m: Sculpt, stag: boolean) {
  const fur = stag ? 0x996340 : 0xb88153
  const back = stag ? 0x734b36 : 0x956039
  const mane = stag ? 0x905d3e : fur
  const neck = m.joint(0, 91, 35)
  const tail = m.joint(0, 96, -53)
  m.loft(
    [
      [-60, 84, 0, 0, 0xe0b17f],
      [-59, 84, 6, 8, 0xe0b786],
      [-56.5, 84.5, 10.5, 13.5, stag ? 0xb88254 : 0xca9767],
      [-52, 85, 14.6, 18.2],
      [-46, 85, 17.5, 21],
      [-40, 85, 19, 22],
      [-27, 85, 18, 20],
      [-16, 85, 16, 18],
      [-4, 82, 17, 21],
      [14, 81, 19, 24],
      [28, 82, 19, 26],
      [38, 85, 16, 25],
      [46, 88, 12, 19],
      [51, 91, 0, 0],
    ],
    fur,
    cream,
    0,
    0,
    false,
    28
  )
  m.loft(
    [
      [73, 35, 0, 0],
      [83, 34, 15, 16, fur],
      [94, 36, 16, 19, fur],
      [105, 40, stag ? 15 : 12, stag ? 19 : 15, fur],
      [119, 48, stag ? 12 : 10, stag ? 15 : 12],
      [132, 54, 9, 11],
      [141, 59, 8, 9],
      [146, 60, 0, 0],
    ],
    mane,
    stag ? 0xb88459 : cream,
    neck,
    0,
    true,
    24,
    [80, 111]
  )
  legs(m, fur, false)
  const head = m.joint(0, 46, 25, neck)
  m.loft(
    [
      [48, 137, 0, 0],
      [54, 138, 8, 10],
      [61, 138, 10.5, 13],
      [68, 137, 10.2, 11.4],
      [73, 136, 8.4, 9],
      [78, 133, 6.8, 7.8],
      [86, 130, 5.9, 6.2, back],
      [90, 129, 5, 4.6, back],
      [92, 128, 0, 0],
    ],
    fur,
    cream,
    head,
    0,
    false,
    24
  )
  const nose = m.vertexCount
  m.oval(head, ink, 0, 129.8, 90, 5, 3.7, 3.3, 16)
  m.oval(head, 0x4e2d21, 0, 126.2, 86, 4.95, 0.48, 4.9)
  m.bare(nose, 'wet')
  m.loft(
    [
      [77, -62.5, 0, 0, 0xedcca1],
      [79, -62.4, 1.7, 1.3, 0xd3a06e],
      [82, -62, 3.4, 2.4],
      [86, -61.5, 4.5, 3, back],
      [90, -60, 4.8, 3.2, stag ? 0x855435 : 0xa76c40],
      [94, -57.65, 4.6, 3.1],
      [97, -54.7, 4.2, 2.7],
      [100, -50, 3.5, 2],
      [102, -46, 0, 0],
    ],
    fur,
    0xedcca1,
    (h) => [tail, 0, 1 - smoothstep(h, 94, 100)],
    0,
    true
  )
  for (const s of [-1, 1]) {
    m.loft(
      [
        [141, 58, 3, 3],
        [147, 56, 6.5, 4.2],
        [153, 54, 7.5, 3.9],
        [158, 53, 4, 2, back],
        [163, 53, 0, 0, ink],
      ],
      back,
      cream,
      head,
      [6, 11, 15, 19, 23].map((x) => x * s),
      true
    )
    if (stag) antler(m, head, s)
  }
}

export function boar(m: Sculpt) {
  const hide = 0x716355
  const mane = 0x51463d
  const snout = 0x71584b
  const head = m.joint(0, 57, 40)
  const tail = m.joint(0, 64, -51)
  m.loft(
    [
      [-57, 51, 0, 0],
      [-54, 51, 10, 14],
      [-44, 51, 18, 21],
      [-32, 51, 22, 25, hide, 20],
      [-15, 51, 23, 27, hide, 21],
      [0, 52, 25, 31, hide, 24],
      [10, 54, 26, 33, hide, 26],
      [20, 55, 26, 34, hide, 27],
      [28, 56, 25, 32, hide, 27],
      [38, 56, 23, 27, mane, 29],
      [48, 54, 20, 23, mane, 24],
      [55, 53, 18, 19],
      [63, 50, 16, 17],
      [70, 46, 13, 14],
      [76, 42, 10, 11.5],
      [87, 38, 8.4, 9, 0x846d59],
      [93, 38, 8, 8, snout],
      [95, 38, 0, 0, snout],
    ],
    hide,
    0x412f29,
    head,
    0,
    false,
    32,
    [35, 58]
  )
  m.coatEnd = m.vertexCount
  m.loft(
    [
      [34, -63, 0, 0, ink],
      [39, -62, 3, 3, ink],
      [44, -61, 1.8, 2, ink],
      [54, -61, 1.4, 1.6],
      [61, -57, 2, 2],
      [65, -50, 3, 3],
    ],
    hide,
    hide,
    tail,
    0,
    true,
    10
  )
  m.oval(head, 0x493837, 0, 38.5, 94, 8.2, 7, 2.6, 16)
  m.oval(head, ink, 0, 33, 84, 8.1, 0.64, 8)
  for (const side of [-1, 1]) {
    m.loft(
      [
        [62, 52, 4, 4],
        [68, 51, 7.8, 6],
        [76, 52, 6.7, 5.3],
        [80, 53, 4, 3],
        [84, 55, 0, 0, ink],
      ],
      mane,
      0x775346,
      head,
      [10, 14, 17, 19, 21].map((x) => x * side),
      true
    )
    m.oval(head, ink, side * 3.6, 39, 96, 1.55, 2.6, 0.75)
    m.loft(
      [
        [31, 76, 2, 2.3, 0xa87950],
        [34, 78, 3, 3.1, 0xd5aa76],
        [37, 79, 2.6, 2.9],
        [41, 79, 1.8, 2.1],
        [45, 77, 1, 1.2],
        [48, 75, 0, 0],
      ],
      cream,
      cream,
      head,
      [7, 10, 12, 13, 13, 12].map((x) => x * side),
      true,
      12
    )
  }
  legs(m, hide, true)
}

export function blendShoulders(
  geometry: BufferGeometry,
  kind: 'doe' | 'stag' | 'boar'
) {
  const boar = kind === 'boar'
  const { position, normal, skinIndex } = geometry.attributes
  const direction = new Vector3()
  const flank = new Vector3()
  for (let i = 0; i < position.count; i++) {
    const joint = skinIndex.getX(i)
    const neck = kind === 'stag' && joint === 1
    if (!neck && (joint < 3 || joint >= 15)) continue
    const y = position.getY(i)
    const weight = neck
      ? 1 - smoothstep(y, 1.03, 1.26)
      : boar
        ? smoothstep(y, 0.24, 0.49)
        : smoothstep(y, 0.53, 0.78)
    if (!weight) continue
    const x = position.getX(i)
    const z = position.getZ(i)
    if (neck) flank.set(x, (y - 0.84) * 0.55, (z - 0.29) * 0.62)
    else flank.set(x, (y - (boar ? 0.53 : 0.84)) * 0.68, z * 0.16)
    flank.normalize()
    direction
      .fromBufferAttribute(normal, i)
      .lerp(flank, weight * 0.85)
      .normalize()
    normal.setXYZ(i, direction.x, direction.y, direction.z)
  }
}

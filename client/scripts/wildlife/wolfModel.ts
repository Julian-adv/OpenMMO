import { MathUtils } from 'three'
import type { Ring, Sculpt } from './models'
import { joinShoulder, torsoSections } from './shoulder'
import { wolfLegs } from './wolfMotion'

const fur = 0xffffff
const dark = 0x241e1b
const { smoothstep } = MathUtils

const torsoSides = torsoSections.wolf
const legSides = torsoSides / 2 + 4

function pawRings(z: number): Ring[] {
  return [
    [0, z + 2.8, 0, 0],
    [0.12, z + 2.8, 3.1, 3.5],
    [0.6, z + 2.8, 4, 4.5],
    [1.5, z + 2.7, 4.45, 5.05],
    [2.5, z + 2.5, 4.4, 5.15],
    [3.6, z + 1.95, 4.1, 4.95],
    [4.5, z + 1.35, 3.65, 4.45],
    [5.6, z + 0.45, 3.3, 3.95],
    [7, z - 0.1, 3, 3.45],
    [8.5, z - 0.5, 2.9, 3.25],
  ]
}

// Half outline of the two central toes and the shorter outer pair.
const toeEdge = [
  [0, 0.81],
  [0.16, 1],
  [0.37, 0.96],
  [0.5, 0.62],
  [0.65, 0.77],
  [0.89, 0.53],
  [1, 0],
]

function shapePaw(m: Sculpt, start: number, rings: Ring[], widthScale: number) {
  for (const [row, [height, center, width, depth]] of rings.entries()) {
    if (height === 0) continue
    const toes = 1 - smoothstep(height, 3.4, 6)
    for (let i = 0; i < legSides; i++) {
      const k = 3 * (start + row * legSides + i)
      const column = ((i + (3 * legSides) / 4) % legSides) - legSides / 2
      const across = Math.abs(column)
      const edge = toeEdge[across]
      const a = (i * 2 * Math.PI) / legSides
      const arch = ((across - 6) * Math.PI) / 8
      const x = edge ? edge[0] : Math.cos(arch)
      const z = edge ? edge[1] : -Math.sin(arch)
      const cos = Math.cos(a)
      const lateral = MathUtils.lerp(cos, Math.sign(column) * x, toes)
      const forward = MathUtils.lerp(-Math.sin(a), z, toes)
      m.positions[k] += ((widthScale * lateral - cos) * width) / 100
      m.positions[k + 2] = (center + depth * forward) / 100
      const heel = smoothstep(-forward, 0.35, 1)
      const groove = across === 0 || across === 3
      m.positions[k + 1] +=
        (0.014 * heel + 0.003 * smoothstep(Math.abs(lateral), 0.5, 1)) *
        (1 - smoothstep(height, 0.6, 4))
      if (groove)
        m.positions[k + 1] -= 0.007 * toes * smoothstep(height, 0.6, 2)
    }
  }
}

function claws(
  m: Sculpt,
  joint: number,
  x: number,
  z: number,
  widthScale: number
) {
  const start = m.vertexCount
  for (const toe of [-3.2, -1.12, 1.12, 3.2]) {
    const tip = z + (Math.abs(toe) > 2 ? 5.91 : 7.45)
    m.loft(
      [
        [tip - 1.6, 1.95, 0.46, 0.6],
        [tip - 0.3, 1.72, 0.38, 0.43],
        [tip + 0.5, 1.32, 0.265, 0.31],
        [tip + 0.88, 0.84, 0, 0],
      ],
      0x5c5347,
      dark,
      joint,
      x + toe * widthScale,
      false,
      8
    )
  }
  m.bare(start, 'horn')
}

export function wolf(m: Sculpt) {
  const neck = m.joint(0, 68, 42)
  const tail = m.joint(0, 63, -43)
  const chest = m.joint(0, 58, 28)
  const hip = m.joint(0, 58, -34)
  const tip = m.joint(0, -40, -29, tail)
  const torso: Ring[] = [
    [-92, 12.5, 0, 0],
    [-90, 12.8, 2.7, 2.6],
    [-86, 13.8, 5.1, 5.4],
    [-81, 16, 6.6, 7.2],
    [-75, 20, 7.6, 10.4],
    [-69, 27.6, 8.3, 13],
    [-63, 37.4, 8.7, 14.8],
    [-58, 47, 8.4, 14.7],
    [-54, 54, 8.6, 13],
    [-51, 59, 9.2, 12],
    [-48, 60, 10.8, 13],
    [-43, 59, 13.5, 16],
    [-34, 59, 15.3, 18.4],
    [-24, 60, 14.2, 17],
    [-16, 61, 13.7, 15.6],
    [-8, 60, 14.8, 16.8],
    [1, 58.5, 16.1, 19],
    [12, 58, 17.3, 21.2],
    [21, 58.5, 17.6, 22.8],
    [29, 60, 17.8, 23.6],
    [36, 62.5, 18.4, 24.5],
    [41, 66, 18.6, 23.5],
    [46, 70, 18.8, 21.6],
    [51, 74, 17.6, 19.4],
    [56, 76.5, 16.6, 17.5],
    [61, 77.5, 15.4, 16],
    [65, 77.5, 13.6, 14.8],
    [68, 77.5, 11.8, 12.8],
    [70, 77, 10.5, 11],
    [73, 76, 8.5, 9, fur, 6.5],
    [76, 75, 7.2, 6.8, fur, 4],
    [82, 74.7, 6.4, 5.8, fur, 3.4],
    [86, 74.2, 5.7, 5.6, fur, 3.5],
    [88, 74, 4.6, 4.4, fur, 3.1],
    [89, 74, 0, 0],
  ]
  m.loft(
    torso,
    fur,
    fur,
    (z) => {
      if (z < -72) return [tail, tip, smoothstep(z, -88, -72)]
      if (z < -42) return [hip, tail, smoothstep(z, -72, -42)]
      if (z < 32) return [chest, hip, smoothstep(z, -34, 28)]
      return [neck, chest, smoothstep(z, 32, 56)]
    },
    0,
    false,
    torsoSides
  )
  m.coatEnd = m.vertexCount
  for (let i = 0; i < m.coatEnd; i++) {
    const y = m.positions[3 * i + 1] * 100
    const z = m.positions[3 * i + 2] * 100
    const cheek = smoothstep(z, 44, 58) * (1 - smoothstep(z, 61, 70))
    const ruff = cheek * (1 - smoothstep(Math.abs(y - 72), 0, 13))
    m.positions[3 * i] *= 1 + 0.19 * ruff
    m.positions[3 * i + 1] -= 0.021 * ruff
  }
  for (const leg of wolfLegs) {
    const { x, y, z, kneeY, kneeZ, footY, footZ } = leg
    m.joint(x, y, z)
    m.joint(x, kneeY, kneeZ)
    m.joint(x, footY, footZ)
  }
  const eyes = m.joint(0, 12.3, 29, neck)
  const jaw = m.joint(0, 3, 26, neck)
  const shoulderRow = torso.findIndex(([z]) => z === 29)
  for (const leg of wolfLegs) {
    const { x, z, kneeY, kneeZ, footZ, index, ankleY, ankleZ } = leg
    const front = z > 0
    const ankle = m.joint(0, ankleY - kneeY, ankleZ - kneeZ, index + 1)
    const limb: Ring[] = front
      ? [
          [10, 26, 2.95, 3.2],
          [11.7, 25.5, 3.2, 3.55],
          [13, 25.5, 3.37, 3.75],
          [14.4, 25.6, 3.32, 3.72],
          [16, 25.7, 3.4, 3.9],
          [21, 26, 3.3, 4],
          [25, 26.4, 3.8, 4.6],
        ]
      : [
          [12, -39.6, 3.1, 3.5],
          [17, -40.9, 3.3, 4],
          [19, -41, 3.6, 4.7],
          [22, -39.5, 3.8, 5.4],
          [28, -35.5, 4.8, 7.4],
          [34, -31, 6.3, 9.4],
          [38, -29.7, 7, 11.2],
          [43, -31, 7.9, 13],
          [49, -33, 8.6, 14.6],
          [56, -34, 8.4, 14.5],
          [62, -34, 7, 12.5],
          [69, -34, 4, 9],
          [73, -34, 0, 0],
        ]
    for (const ring of limb)
      ring[1] += leg.stagger * (1 - smoothstep(ring[0], 40, 65))
    const paw = pawRings(footZ)
    const pawStart = m.vertexCount
    m.loft(
      [...paw, ...limb],
      fur,
      fur,
      (height) => {
        if (height > 46) return [index, hip, 1 - smoothstep(height, 46, 64)]
        if (height < 10)
          return [index + 2, ankle, 1 - smoothstep(height, 1.5, 7.5)]
        if (height < ankleY + 5)
          return [
            ankle,
            index + 1,
            1 - smoothstep(height, ankleY - 3, ankleY + 5),
          ]
        return [index, index + 1, smoothstep(height, kneeY - 6, kneeY + 6)]
      },
      x,
      true,
      legSides
    )
    const widthScale = front ? 1 : 0.9
    shapePaw(m, pawStart, paw, widthScale)
    if (front) {
      const shoulder = m.joint(x, kneeY - 58, kneeZ - 28, chest)
      joinShoulder(m, leg, chest, shoulder, shoulderRow, 'wolf')
    }
    claws(m, index + 2, x, footZ, widthScale)
  }
  m.eyes('wolf', eyes)
  m.loft(
    [
      [65, 70, 0, 0],
      [70, 69, 6, 3.5],
      [75, 69, 6.1, 2.5, fur, 3],
      [81, 69.5, 5.5, 2],
      [85, 69.8, 4.3, 1.8],
      [87, 70, 0, 0],
    ],
    fur,
    fur,
    jaw
  )
  const muzzle = m.vertexCount
  m.oval(neck, 0x201e21, 0, 75.8, 87.8, 4.7, 3.25, 2.9, 20)
  for (const side of [-1, 1])
    m.oval(neck, 0x090708, 2.5 * side, 76, 90, 1.3, 0.94, 0.52, 10, 5)
  m.oval(neck, dark, 0, 71.25, 80, 6.55, 0.62, 7.7, 16)
  m.oval(jaw, dark, 0, 71, 79, 5.9, 1, 7.8, 16)
  m.oval(jaw, 0x914d50, 0, 71.8, 79, 3.5, 0.8, 6)
  m.bare(muzzle, 'wet')

  for (const side of [-1, 1]) {
    const start = m.vertexCount
    m.loft(
      [
        [83, 59, 4.2, 4.5],
        [89, 59, 6.3, 4.5],
        [92, 59.4, 6.1, 3.6],
        [95, 59.7, 5.3, 2.8],
        [98, 60, 4.1, 2.2],
        [101, 60.3, 2.6, 1.6],
        [102.5, 60.4, 1.5, 1],
        [103.2, 60.3, 0, 0],
      ],
      fur,
      fur,
      neck,
      [8, 8.8, 9.3, 10, 10.8, 11.6, 11.9, 12].map((x) => x * side),
      true,
      24
    )
    for (let i = start; i < m.vertexCount; i++) {
      const a = (((i - start) % 24) * Math.PI) / 12
      const h = m.positions[3 * i + 1] * 100
      const cup =
        smoothstep(-Math.sin(a), 0.4, 1) *
        smoothstep(h, 87, 94) *
        (1 - smoothstep(h, 97, 103))
      m.positions[3 * i + 2] -=
        0.045 * cup + 0.014 * side * Math.cos(a) * (1 - smoothstep(h, 95, 103))
    }
  }
}

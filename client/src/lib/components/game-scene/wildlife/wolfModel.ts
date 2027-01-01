import * as THREE from 'three'
import type { Sculpt } from './models'
import { wolfLegs } from './wolfMotion'

const fur = 0xffffff
const dark = 0x241e1b
const { smoothstep } = THREE.MathUtils

export function wolf(m: Sculpt) {
  const neck = m.joint(0, 68, 42)
  const tail = m.joint(0, 63, -43)
  const chest = m.joint(0, 58, 28)
  const hip = m.joint(0, 58, -34)
  const tip = m.joint(0, -39, -41, tail)
  m.loft(
    [
      [-110, 21, 0, 0],
      [-104, 20, 5, 5],
      [-94, 20, 8, 8],
      [-84, 24, 10, 11],
      [-74, 33, 11, 15],
      [-64, 45, 10, 16],
      [-58, 53, 8.6, 13],
      [-54, 58.5, 8, 10.5],
      [-52, 60.5, 8.4, 9.8],
      [-50, 60, 9.5, 11.4, fur, 12],
      [-47, 59, 11.5, 14, fur, 15],
      [-42, 58, 14, 17],
      [-34, 58, 16, 19],
      [-23, 58, 15, 18],
      [-15, 58, 14, 17],
      [-4, 56, 15, 19],
      [10, 55, 17, 22],
      [23, 56, 18, 25],
      [30, 58, 18, 25],
      [37, 63, 17, 23],
      [42, 69, 16, 20],
      [48, 74, 15.5, 17],
      [54, 78, 14.5, 14.5],
      [60, 79, 13, 14],
      [66, 78, 12, 13],
      [70, 77, 10.5, 11],
      [73, 76, 8.5, 9],
      [76, 75, 7, 7],
      [82, 74, 6, 6],
      [87, 74, 5, 5],
      [89, 74, 0, 0],
    ],
    fur,
    fur,
    (z) => {
      if (z < -72) return [tail, tip, smoothstep(z, -99, -72)]
      if (z < -42) return [hip, tail, smoothstep(z, -72, -42)]
      if (z < 32) return [chest, hip, smoothstep(z, -34, 28)]
      return [neck, chest, smoothstep(z, 32, 56)]
    },
    0,
    false,
    32
  )
  m.coatEnd = m.vertexCount
  for (const leg of wolfLegs) {
    const { x, y, z, kneeY, kneeZ, footY, footZ, index } = leg
    m.joint(x, y, z)
    m.joint(x, kneeY, kneeZ)
    m.joint(x, footY, footZ)
    const front = z > 0
    m.loft(
      [
        [0, z + 3, 0, 0],
        [0.6, z + 3, 4.8, 7.5],
        [3, z + 3, 5.5, 8.5],
        [6, z + 2, 5, 7],
        [9, z, 3.9, 4.6],
        [14, front ? 27 : -38, 3.4, 4.4],
        [19, front ? 26 : -36, 3.7, 5.5],
        [26, front ? 23 : -30, 4.6, 7],
        [kneeY, kneeZ, front ? 5 : 6, front ? 7 : 8],
        [kneeY + 5, kneeZ + (front ? 3 : -3), front ? 6 : 7, front ? 9 : 11],
        [45, z, 8, 13],
        [54, z, 8, 13],
        [63, z, 5.5, 9],
        [68, z, 0, 0],
      ],
      fur,
      fur,
      (height) => {
        if (height > 45)
          return [index, front ? chest : hip, 1 - smoothstep(height, 45, 63)]
        if (height < 14)
          return [index + 2, index + 1, 1 - smoothstep(height, 5, 14)]
        return [index, index + 1, smoothstep(height, kneeY - 7, kneeY + 6)]
      },
      x,
      true,
      20
    )
  }
  const muzzle = m.vertexCount
  const eyes = m.joint(0, 12.3, 29, neck)
  m.oval(neck, 0x201e21, 0, 76, 87, 5.2, 3.7, 3.3, 16)
  m.oval(neck, dark, 0, 71.5, 80, 6.4, 0.65, 7.5, 16)
  m.bare(muzzle, 'wet')
  for (const side of [-1, 1]) {
    m.loft(
      [
        [83, 57, 4, 4],
        [90, 57, 6.4, 4.5],
        [94, 56, 5.5, 3.5],
        [101, 54, 3, 2],
        [105, 53, 0, 0, dark],
      ],
      0x403e3c,
      0x71564b,
      neck,
      side * 8.6,
      true,
      20
    )
    const eyeStart = m.vertexCount
    m.oval(eyes, dark, side * 6.45, 80.3, 70.23, 3.4, 2.4, 3.25, 16, 12)
    m.oval(eyes, 0xd6892b, side * 7.38, 80.3, 71.05, 2.46, 1.84, 2.26, 16, 12)
    m.oval(eyes, dark, side * 8.32, 80.3, 71.68, 1.28, 1.2, 1.5, 14, 10)
    m.oval(eyes, 0xfff2de, side * 9.1, 80.9, 72.52, 0.25, 0.25, 0.25, 6)
    m.bare(eyeStart, 'wet')
  }
}

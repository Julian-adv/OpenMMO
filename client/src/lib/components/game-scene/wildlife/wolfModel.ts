import * as THREE from 'three'
import { createRng } from '../../../utils/simplex-noise'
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
      [-52, 58, 0, 0],
      [-49, 58, 9, 12],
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
    (z) =>
      z < 32
        ? [chest, hip, smoothstep(z, -34, 28)]
        : [neck, chest, smoothstep(z, 32, 56)],
    0,
    false,
    32
  )
  m.loft(
    [
      [-110, 21, 0, 0],
      [-104, 20, 5, 5],
      [-94, 20, 8, 8],
      [-84, 24, 10, 11],
      [-74, 33, 11, 15],
      [-64, 45, 10, 16],
      [-55, 56, 9, 13],
      [-45, 62, 7, 8],
      [-37, 64, 0, 0],
    ],
    fur,
    fur,
    (z) => [tail, tip, smoothstep(z, -99, -72)],
    0,
    false,
    20
  )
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
  m.coatEnd = m.vertexCount
  const eyes = m.joint(0, 12.3, 29, neck)
  m.oval(neck, 0x201e21, 0, 76, 87, 5.2, 3.7, 3.3, 16)
  m.oval(neck, dark, 0, 71.5, 80, 6.4, 0.65, 7.5, 16)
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
    m.oval(eyes, dark, side * 6.45, 80.3, 70.23, 3.4, 2.4, 3.25, 16, 12)
    m.oval(eyes, 0xd6892b, side * 7.38, 80.3, 71.05, 2.46, 1.84, 2.26, 16, 12)
    m.oval(eyes, dark, side * 8.32, 80.3, 71.68, 1.28, 1.2, 1.5, 14, 10)
    m.oval(eyes, 0xfff2de, side * 9.1, 80.9, 72.52, 0.25, 0.25, 0.25, 6)
  }
}

// Project both flanks in the bind pose. Widen the projection over the spine.
export function wolfCoat(geometry: THREE.BufferGeometry, coatEnd: number) {
  const position = geometry.getAttribute('position')
  const uv = new Float32Array(position.count * 2)
  for (let i = 0; i < coatEnd; i++) {
    const x = Math.abs(position.getX(i)) * 100
    const y = position.getY(i) * 100
    const z = position.getZ(i) * 100
    const throat = smoothstep(z, 26, 43) * (1 - smoothstep(z, 49, 64))
    uv[i * 2] = (z + 128 - 0.55 * x * throat) / 256
    uv[i * 2 + 1] = (y + 8 - x * 0.45 * smoothstep(y, 35, 78)) / 128
  }
  geometry.setAttribute('uv', new THREE.BufferAttribute(uv, 2))
  const width = 512
  const height = 256
  const pixels = new Uint8Array(width * height * 4)
  const rng = createRng(8947)
  const noise = new Float32Array(width * height)
  for (let i = 0; i < noise.length; i++) noise[i] = rng() - 0.5
  for (let row = 0; row < height; row++)
    for (let col = 0; col < width; col++) {
      const index = row * width + col
      if (col < 24 || row < 9) {
        pixels.fill(255, index * 4, index * 4 + 4)
        continue
      }
      const z = col / 2 - 128
      const y = row / 2 - 8
      let grain = 0
      const vertical = (y < 33 && z > -45) || (z > 25 && z < 50 && y < 66)
      for (let k = 0; k < 9; k++) {
        const offset = Math.round(k * 0.42)
        grain +=
          noise[index - (vertical ? k * width + offset : offset * width + k)]
      }
      grain *= 0.34
      const hair =
        y +
        grain * 4 +
        1.6 * Math.sin(z * 0.25 + y * 0.17) +
        2 * Math.sin(z * 0.086 + y * 0.05)
      const mantle =
        56 + 13 * smoothstep(z, 18, 46) + 12 * smoothstep(z, 48, 72)
      let shade = smoothstep(hair - mantle, -19, 16)
      if (z < -43) {
        const line = 19 + 43 * smoothstep(z, -100, -44)
        shade = THREE.MathUtils.lerp(
          shade,
          0.26 +
            0.58 * smoothstep(hair - line, -10, 11) +
            0.6 * (1 - smoothstep(z, -105, -86)),
          1 - smoothstep(z, -54, -43)
        )
      }
      shade -= 0.18 * smoothstep(z, 25, 42) * (1 - smoothstep(hair, 60, 72))
      if (z > 48) {
        const mask = Math.hypot((z - 69) / 9, (y - 76 - 0.12 * (z - 69)) / 3.5)
        shade += 0.62 * (1 - smoothstep(mask, 0.28, 1.2))
        shade += 0.31 * smoothstep(z, 71, 81) * smoothstep(hair, 71, 78)
        shade -= 0.22 * (1 - smoothstep(Math.hypot(z - 68, y - 80), 0, 4.2))
      }
      const light =
        191 - 144 * Math.min(shade, 1) + grain * 46 + noise[index] * 18
      const warm = 1 - Math.min(shade, 1)
      pixels[index * 4] = Math.min(255, Math.max(18, light + warm * 12))
      pixels[index * 4 + 1] = Math.min(255, Math.max(18, light + warm * 4))
      pixels[index * 4 + 2] = Math.min(255, Math.max(18, light + 5 - warm * 17))
      pixels[index * 4 + 3] = 255
    }
  const map = new THREE.DataTexture(pixels, width, height)
  map.colorSpace = THREE.SRGBColorSpace
  map.generateMipmaps = true
  map.minFilter = THREE.LinearMipmapLinearFilter
  map.magFilter = THREE.LinearFilter
  map.needsUpdate = true
  return map
}

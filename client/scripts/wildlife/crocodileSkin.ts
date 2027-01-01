import { MathUtils, type BufferGeometry } from 'three'
import { crocodileLegs } from './crocodileMotion'
import type { Sculpt } from './models'
import { createNoise2D } from '../../src/lib/utils/simplex-noise'
import { coatSize as width, surfaceMaps } from './surfaceMaps'

const height = 256
const { smoothstep, lerp } = MathUtils

export function crocodileSkin(geometry: BufferGeometry, m: Sculpt) {
  const { position, skinIndex, uv } = geometry.attributes
  const legBones = new Set(
    crocodileLegs.flatMap(({ leg, foot }) => [leg, foot])
  )
  for (let i = 0; i < position.count; i++) {
    const z = position.getZ(i) * 100
    const y = position.getY(i) * 100
    const taper =
      0.22 +
      0.78 * smoothstep(z, -205, -44) * (1 - 0.46 * smoothstep(z, 43, 130))
    const leg = legBones.has(skinIndex.getX(i))
    const u = leg ? (z + 72) / 140 : (z + 224) / 380
    const v =
      i < m.coatEnd
        ? 0.5 + (m.flank[i] - 0.5) * 0.92 * taper
        : (y * 4.4 + 15) / height
    uv.setXY(i, u, v)
  }

  const noise = createNoise2D(7721)
  const albedo = new Uint8ClampedArray(width * height * 4)
  const relief = new Float32Array(width * height)
  const roughness = new Uint8ClampedArray(width * height * 2)
  for (let i = 0; i < relief.length; i++) {
    const u = i % width
    const v = Math.floor(i / width)
    const patch = noise(u / 36, v / 39)
    const grain = noise(u / 2.4, v / 2.4)
    const dorsal = smoothstep(v, 140, 215)
    const belly = 1 - smoothstep(v, 48, 108)
    const face = smoothstep(u, 369, 445)
    const row = (v + 2.1 * noise(u / 18, v / 22) + 0.3 * grain) / 11
    const col =
      (u + 1.9 * noise(u / 29, v / 15) + 0.3 * grain) / 12 +
      0.46 * (Math.floor(row) & 1) * (1 - dorsal)
    const x = Math.abs(col - Math.floor(col) - 0.5) * 2
    const y = Math.abs(row - Math.floor(row) - 0.5) * 2
    const edge = Math.sqrt(Math.sqrt(x * x * x * x + y * y * y * y))
    const plate = 1 - smoothstep(edge, 0.66, 1.07)
    const keel = dorsal * plate * (1 - x) * (1 - face)
    const moss = 0.5 + 0.5 * patch
    const band =
      smoothstep(Math.sin(u * 0.17 + patch + v * 0.03), 0.2, 0.95) *
      (1 - smoothstep(u, 112, 255))
    const socket = Math.hypot(
      (u - 426.2) / 3.25,
      (v - 164.8 - 2.1 * (u - 426.2)) / 6.4
    )
    const shade =
      lerp(142, 196, plate) +
      21 * keel +
      21 * patch +
      8 * grain -
      12 * dorsal -
      34 * band -
      98 * (1 - smoothstep(socket, 0.72, 1.72))
    albedo[i * 4] = shade + 9 * moss
    albedo[i * 4 + 1] = shade
    albedo[i * 4 + 2] = shade - 17 * moss
    albedo[i * 4 + 3] = 255
    relief[i] = plate * (1 - 0.42 * belly) + 1.4 * keel + 0.13 * grain
    roughness[2 * i + 1] = 201 - 49 * plate - 19 * keel + 16 * patch
  }
  return surfaceMaps(albedo, relief, roughness, 0.5)
}

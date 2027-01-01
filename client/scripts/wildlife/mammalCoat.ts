import { MathUtils, type BufferGeometry } from 'three'
import { createNoise2D } from '../../src/lib/utils/simplex-noise'
import type { Sculpt } from './models'
import { coatSize, furStrands, surfaceMaps } from './surfaceMaps'

const { smoothstep, lerp } = MathUtils
const height = 256
export const foxUnit = 0.61
const profiles = {
  rabbit: { seed: 183, length: 8, relief: 0.19, contrast: 23 },
  fox: { seed: 1528, length: 14, relief: 0.27, contrast: 27 },
  wolf: { seed: 8947, length: 13, relief: 0.22, contrast: 39 },
}

export function mammalCoat(
  geometry: BufferGeometry,
  kind: keyof typeof profiles,
  m: Sculpt
) {
  const { position, uv } = geometry.attributes
  const unit = kind === 'fox' ? foxUnit : 1
  const rabbit = kind === 'rabbit'
  for (let i = 0; i < position.count; i++) {
    const y = (position.getY(i) * 100) / unit
    const z = (position.getZ(i) * 100) / unit
    let u = rabbit ? 2.65 * z : z
    let v = rabbit ? 2.14 * y : y
    if (rabbit && i < m.coatEnd) {
      v = lerp(6 + 60 * m.flank[i], v, smoothstep(z, 4, 17))
    } else if (i < m.coatEnd) {
      const breadth =
        kind === 'fox'
          ? lerp(38, 66, smoothstep(z, -60, -34))
          : lerp(34, 66, smoothstep(z, -74, -38))
      const body = 55 + (m.flank[i] - 0.5) * breadth
      const face = smoothstep(z, 28, 60)
      if (kind === 'wolf') {
        const x = Math.abs(position.getX(i)) * 100
        u -= 0.55 * x * face * (1 - smoothstep(z, 49, 64))
        v -= 0.45 * x
      }
      v = lerp(body, v, face)
      const shoulder = smoothstep(z, -5, 12) * (1 - smoothstep(z, 41, 52))
      v = lerp(v, y, shoulder * (1 - smoothstep(y, 54, 72)))
    } else if (kind === 'fox' && y >= 85) {
      u = 96 + 30 * m.flank[i]
    } else if (kind === 'wolf' && y >= 83) {
      u = 98 + 25 * m.flank[i]
    }
    uv.setXY(i, (u + 128) / 256, (v + 8) / 128)
  }
  const { seed, length, relief, contrast } = profiles[kind]
  const noise = createNoise2D(seed)
  const hair = furStrands(height, seed, rabbit ? 9100 : 5100, (u, v) => {
    const z = u / 2 - 128
    const y = v / 2 - 8
    const leg = (1 - smoothstep(y, 29, 50)) * smoothstep(z, -56, -40)
    const ruff = smoothstep(z, 15, 35) * (1 - smoothstep(z, 40, 58))
    const tail = 1 - smoothstep(z, -51, -38)
    const face = smoothstep(z, 42, 65)
    const ear = smoothstep(y, 77, 97) * face
    const wave = noise(u / 32, v / 34)
    const slope = lerp(0.8, 0.12, smoothstep(y, 36, 80))
    const angle =
      lerp(lerp(slope, 1.5, Math.max(leg, ruff, ear)), 0.04, tail) + 0.32 * wave
    const span =
      length * (1 + 0.36 * tail + 0.29 * ruff - 0.44 * face - 0.35 * leg)
    return [angle, span, rabbit ? 0.12 : 0.32]
  })
  const albedo = new Uint8ClampedArray(hair.length * 4)
  const roughness = new Uint8ClampedArray(hair.length * 2)
  for (let i = 0; i < hair.length; i++) {
    const u = i % coatSize
    const v = Math.floor(i / coatSize)
    const z = u / 2 - 128
    const y = v / 2 - 8
    const patch = noise(u / 42, v / 27)
    const strand = hair[i] * (1 - 0.48 * smoothstep(z, 42, 74))
    const ridge = y + strand * 4 + patch * 4
    const mantle = 56 + 13 * smoothstep(z, 18, 46) + 12 * smoothstep(z, 48, 72)
    const back = smoothstep(ridge - mantle, -19, 16)
    const grain = contrast * strand + 12 * patch
    let tone = 185 + grain
    let warmth = 0
    if (kind === 'wolf') {
      let shade = back
      if (z < -42) {
        shade = lerp(
          shade,
          0.26 +
            0.58 * smoothstep(ridge - 55, -10, 11) +
            0.62 * (1 - smoothstep(z, -90, -76)),
          1 - smoothstep(z, -74, -42)
        )
      }
      shade -= 0.18 * smoothstep(z, 25, 42) * (1 - smoothstep(ridge, 60, 72))
      if (z > 94) {
        const rim = Math.hypot((z - 98) / 8, (y - 95) / 6.8) + 0.08 * patch
        shade =
          0.71 -
          0.7 * smoothstep(rim, 0, 0.68) +
          0.86 * smoothstep(rim, 0.71, 1.04)
        shade -= 0.21 * smoothstep(z, 109, 120)
      } else if (z > 48) {
        const mask = Math.hypot((z - 69) / 9, (y - 76 - 0.12 * (z - 69)) / 3.5)
        const cheek = Math.hypot((z - 64) / 15, (y - 67) / 8)
        shade -= 0.22 * (1 - smoothstep(cheek, 0.36, 1))
        shade += 0.76 * (1 - smoothstep(mask, 0.28, 1.2))
        const crease = Math.hypot(
          (z - 71.6) / 2.4,
          (y - 76.45 - 0.2 * (z - 71.6)) / 0.65
        )
        shade += 0.26 * (1 - smoothstep(crease, 0.45, 1.2))
        shade += 0.53 * smoothstep(z, 71, 76) * smoothstep(y + patch, 72, 78)
        shade += 0.21 * smoothstep(y, 77, 84)
        shade -= 0.34 * (1 - smoothstep(Math.hypot(z - 68, y - 80), 0.5, 4.8))
      } else {
        const saddle = smoothstep(z, -48, -27) * (1 - smoothstep(z, 26, 48))
        shade +=
          saddle * smoothstep(y, 48, 68) * (0.14 * noise(u / 9, v / 7) - 0.12)
        shade += 0.21 * smoothstep(y, 65, 76) * saddle
      }
      warmth = 1 - Math.min(shade, 1)
      tone = 42 + 158 * warmth + grain
    } else if (rabbit) {
      tone += 9 - 27 * back + 8 * noise(u / 9, v / 9)
      const socket = Math.hypot((z - 59.6) / 4.3, (y - 59.3) / 3.2)
      tone += 24 * (1 - smoothstep(socket, 1.3, 2.2))
      tone -= 109 * (1 - smoothstep(socket, 0.86, 1.4))
    } else {
      tone += 5 - 22 * back + 11 * (1 - smoothstep(z, -86, -56))
      if (z > 92) {
        const hollow = Math.hypot((z - 96) / 7, (y - 100) / 6.7) + 0.08 * patch
        tone -= 91 * (1 - smoothstep(hollow, 0.25, 1.15))
        tone += 28 * smoothstep(hollow, 0.82, 1.28)
      }
      const dx = z - 67
      const dy = y - 84 + 0.32 * dx
      const socket = Math.hypot(dx / 2.6, dy / 1.75)
      tone -= 100 * (1 - smoothstep(socket, 0.68, 1.68))
      tone +=
        26 * (1 - smoothstep(Math.hypot(dx / 4, (dy - 3.3) / 1.6), 0, 1.3))
    }
    albedo[4 * i] = Math.max(16, tone + 12 * warmth)
    albedo[4 * i + 1] = Math.max(16, tone + 4 * warmth)
    albedo[4 * i + 2] = Math.max(
      16,
      tone + (kind === 'wolf' ? 5 - 17 * warmth : 0)
    )
    albedo[4 * i + 3] = 255
    hair[i] = strand
    roughness[2 * i + 1] = 221 - 21 * strand - 9 * patch
  }
  return surfaceMaps(
    albedo,
    hair,
    roughness,
    relief,
    kind === 'wolf' ? 255 : 188
  )
}

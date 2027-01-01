import { MathUtils, type BufferGeometry } from 'three'
import { createNoise2D } from '../../src/lib/utils/simplex-noise'
import { bearLegJoints } from './bearMotion'
import type { Sculpt } from './models'
import { coatSize, furStrands, surfaceMaps } from './surfaceMaps'

const { smoothstep, lerp } = MathUtils
const height = 256
const seed = 534

export function bearCoat(geometry: BufferGeometry, m: Sculpt) {
  const { position, uv, skinIndex } = geometry.attributes
  for (let i = 0; i < position.count; i++) {
    const x = Math.abs(position.getX(i)) * 100
    const y = position.getY(i) * 100
    const z = position.getZ(i) * 100
    const face = smoothstep(z, 60, 98)
    let u = z < 60 ? 28 + (z + 81) * 1.65 : 261 + 3 * (z - 60 - 0.6 * x * face)
    let v: number
    if (i < m.coatEnd) {
      v = lerp(38 + 170 * m.flank[i], 22 + 2.8 * (y - 60), face)
    } else if (bearLegJoints.has(skinIndex.getX(i))) {
      const blend = smoothstep(y, 38, 76)
      u -= (x - 22) * 0.9 * (1 - blend)
      v = 8 + y * 1.36
    } else v = y * 1.78 + 10
    uv.setXY(i, u / coatSize, v / height)
  }

  const noise = createNoise2D(seed)
  const hair = furStrands(height, seed, 8000, (u, v) => {
    const face = smoothstep(u, 328, 422)
    const ruff = smoothstep(u, 212, 275) * (1 - face)
    const wave = noise(u / 21, v / 29)
    const slope = 1.57 - 1.44 * smoothstep(v, 88, 214)
    const angle = lerp(slope + 0.4 * ruff, (144 - v) * 0.012, face)
    return [angle + wave * 0.31, 14 + 8 * ruff - 9 * face, 0.56]
  })
  const albedo = new Uint8ClampedArray(hair.length * 4)
  const roughness = new Uint8ClampedArray(hair.length * 2)
  for (let i = 0; i < hair.length; i++) {
    const u = i % coatSize
    const v = Math.floor(i / coatSize)
    const patch = noise(u / 31, v / 27)
    const curl = noise(u / 6, v / 14)
    const ridge = v + 5 * patch + 3 * curl
    const guard = smoothstep(ridge, 75, 190)
    const snout = smoothstep(u, 397, 434)
    const strand = hair[i] * (1 - 0.67 * snout)
    const light = 27 * guard + 14 * patch + 9 * curl
    let tone = 151 + light + 38 * strand
    if (u > 321) {
      const dx = u - 400
      const dy = v - 140 + 0.34 * dx
      const mask = Math.hypot(dx / 31, dy / 13)
      const socket = Math.hypot(dx / 11, dy / 6)
      tone += 21 * smoothstep(v, 132, 168)
      tone += 30 * (1 - smoothstep(Math.hypot(dx / 22, (dy - 14) / 7), 0, 1.4))
      tone -= 63 * (1 - smoothstep(mask, 0.35, 1.45))
      tone -= 80 * (1 - smoothstep(socket, 0.44, 1.2))
      tone += 21 * snout - 45 * smoothstep(u, 453, 490)
    }
    const tips = 31 * Math.max(0, strand) * guard
    albedo[4 * i] = tone + tips
    albedo[4 * i + 1] = tone + 1.3 * tips
    albedo[4 * i + 2] = tone + 1.55 * tips
    albedo[4 * i + 3] = 255
    hair[i] = strand + 0.1 * curl
    roughness[2 * i + 1] = 222 - 22 * strand - 10 * patch
  }
  return surfaceMaps(albedo, hair, roughness, 0.21)
}

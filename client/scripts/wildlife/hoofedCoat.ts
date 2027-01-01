import * as THREE from 'three'
import { createNoise2D } from '../../src/lib/utils/simplex-noise'
import { coatSize as size, furStrands, surfaceMaps } from './surfaceMaps'

const { smoothstep, lerp } = THREE.MathUtils
let cachedDeerCoat: ReturnType<typeof surfaceMaps> | undefined

// Reserve the middle of each axis for the face.
function projection(lo: number, start: number, end: number, hi: number) {
  const project = (v: number) =>
    v < start
      ? 4 + (276 * (v - lo)) / (start - lo)
      : v < end
        ? 280 + (188 * (v - start)) / (end - start)
        : 468 + (40 * (v - end)) / (hi - end)
  const unproject = (p: number) =>
    p < 280
      ? lerp(lo, start, (p - 4) / 276)
      : p < 468
        ? lerp(start, end, (p - 280) / 188)
        : lerp(end, hi, (p - 468) / 40)
  return { project, unproject }
}

export function eye(x: number, y: number, grain: number, boar: boolean) {
  const h = y + x * 0.19
  const lid =
    Math.hypot(x * 0.56, h * (h > 0 ? 1.48 : 1.24)) + 0.24 * Math.abs(x)
  const iris = Math.hypot(x, y)
  const pupil = Math.hypot(x * 0.78, y * (boar ? 1 : 1.55))
  const glint = Math.hypot(x - 0.24, y - 0.18)
  const socket = smoothstep(lid, 1, 2.5)
  const brow = Math.exp(-3 * (h - 1.12) ** 2 - 0.48 * x * x)
  const edge = boar ? 0.6 : 0.94
  const skin = lerp(edge, 1, socket) + 0.37 * brow + grain
  const rim = 0.14 + 0.16 * smoothstep(-h, 0.3, 1)
  const amber =
    (boar ? 0.68 : 0.47) *
    smoothstep(pupil, 0.5, 0.68) *
    (1 - smoothstep(iris, 0.72, 0.92))
  const light = 1 - smoothstep(glint, 0.12, 0.26)
  const lens = 0.075 + amber + 1.5 * light + 0.11 * smoothstep(y, 0, 0.7)
  return lerp(
    lerp(lens, rim, smoothstep(lid, 0.84, 0.95)),
    skin,
    smoothstep(lid, 1.04, 1.24)
  )
}

export function deerCoat(geometry: THREE.BufferGeometry, flank: number[]) {
  const along = projection(-70, 54, 86, 100)
  const up = projection(-3, 121, 152, 205)
  const { position, skinIndex, uv } = geometry.attributes
  for (let i = 0; i < position.count; i++) {
    const joint = skinIndex.getX(i)
    const x = position.getX(i) * 100
    let y = position.getY(i) * 100
    let z = position.getZ(i) * 100
    if (joint === 0) y = 53 + 59 * flank[i]
    if (z < -28) {
      // Wrap around the rump and project the tail from behind.
      if (joint === 0) z += Math.abs(x) * 0.55 * smoothstep(-z, 28, 60)
      if (joint === 2) z = -51.5 + x * 1.8
    }
    uv.setXY(i, along.project(z) / size, up.project(y) / size)
  }
  if (cachedDeerCoat) return cachedDeerCoat
  const pixels = new Uint8ClampedArray(size * size * 4)
  const noise = createNoise2D(4253)
  const roughness = new Uint8ClampedArray(size * size * 2)
  const hair = furStrands(size, 4253, 14200, (u, v) => {
    const z = along.unproject(u)
    const y = up.unproject(v)
    const neck = smoothstep(z, 26, 40) * (1 - smoothstep(z, 52, 63))
    const rump = 1 - smoothstep(z, -48, -31)
    const leg = 1 - smoothstep(y, 58, 79)
    const face = smoothstep(z, 46, 66)
    const angle =
      lerp(0.45, 1.48, Math.max(leg, neck, rump)) + noise(u / 28, v / 28) * 0.24
    return [angle, 10 + neck * 5 - leg * 4 - face * 3, 0.17]
  })
  const linear = new THREE.Color()
  const srgb = Uint8ClampedArray.from(
    { length: 256 },
    (_, i) => 255 * linear.setRGB(i / 255, 0, 0).convertLinearToSRGB().r
  )
  const depths = Array.from({ length: size }, (_, col) =>
    along.unproject(col + 0.5)
  )
  for (let row = 0; row < size; row++) {
    const y = up.unproject(row + 0.5)
    const h = (y - 138.7) / 1.98
    for (let col = 0; col < size; col++) {
      const z = depths[col]
      const i = row * size + col
      const x = (z - 71.5) / 2.16
      const socket = smoothstep(x * x + h * h, 1, 5)
      const strand = hair[i] * socket * (1 - 0.45 * smoothstep(z, 50, 68))
      const grain = strand * 0.12 + noise(col / 28, row / 20) * 0.05
      const eyeArea = Math.abs(x) < 4 && Math.abs(h) < 4
      const tone = eyeArea ? eye(x, h, grain, false) : 0.95 + grain
      const light = srgb[Math.min(255, Math.round(tone * tone * 127.5))]
      hair[i] = strand
      roughness[2 * i + 1] = lerp(75, 221 - strand * 24, socket)
      pixels[i * 4] = light
      pixels[i * 4 + 1] = light
      pixels[i * 4 + 2] = light
      pixels[i * 4 + 3] = 255
    }
  }
  cachedDeerCoat = surfaceMaps(pixels, hair, roughness, 0.26)
  return cachedDeerCoat
}

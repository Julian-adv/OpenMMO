import * as THREE from 'three'
import { createRng } from '../../../utils/simplex-noise'

const { smoothstep, lerp } = THREE.MathUtils
const size = 512
const coats = new Map<boolean, THREE.DataTexture>()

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

function eye(x: number, y: number, grain: number, boar: boolean) {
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

export function hoofedCoat(geometry: THREE.BufferGeometry, boar: boolean) {
  const along = boar
    ? projection(-68, 48, 87, 100)
    : projection(-70, 54, 86, 100)
  const up = boar ? projection(-3, 28, 76, 102) : projection(-3, 121, 152, 205)
  // Mid-gray preserves the coat color and leaves room for the eye highlight.
  const colors = geometry.getAttribute('color')
  const pos = geometry.getAttribute('position')
  const joints = geometry.getAttribute('skinIndex')
  const uv = new Float32Array(pos.count * 2)
  for (let i = 0; i < pos.count; i++) {
    colors.setXYZ(i, colors.getX(i) * 2, colors.getY(i) * 2, colors.getZ(i) * 2)
    let z = pos.getZ(i) * 100
    if (!boar && z < -28) {
      const joint = joints.getX(i)
      const x = pos.getX(i) * 100
      // Wrap around the rump and project the tail from behind.
      if (joint === 0) z += Math.abs(x) * 0.55 * smoothstep(-z, 28, 60)
      if (joint === 2) z = -57 + x * 1.8
    }
    uv[2 * i] = along.project(z) / size
    uv[2 * i + 1] = up.project(pos.getY(i) * 100) / size
  }
  geometry.setAttribute('uv', new THREE.BufferAttribute(uv, 2))
  const cached = coats.get(boar)
  if (cached) return cached
  const pixels = new Uint8ClampedArray(size * size * 4)
  const rng = createRng(4253)
  const noise = new Float32Array(size * size)
  for (let i = 0; i < noise.length; i++) noise[i] = rng() - 0.5
  const depths = Array.from({ length: size }, (_, col) =>
    along.unproject(col + 0.5)
  )
  for (let row = 0; row < size; row++) {
    const y = up.unproject(row + 0.5)
    const h = (y - (boar ? 56 : 138.7)) / (boar ? 1.55 : 1.98)
    for (let col = 0; col < size; col++) {
      const z = depths[col]
      const i = row * size + col
      const vertical =
        y < (boar ? 34 : 65) || (z > 30 && z < 57) || (!boar && z < -40)
      const step = vertical ? size : 1
      const cross = vertical ? 1 : size
      let hair = 0
      for (let k = 0; k < 6; k++)
        hair += noise[(i + k * step + Math.floor(k / 2) * cross) % noise.length]
      const grain = (hair + noise[i]) * (boar ? 0.074 : 0.044)
      const x = (z - (boar ? 64 : 71.5)) / (boar ? 1.78 : 2.16)
      let tone = 0.95 + grain
      if (boar) tone -= 0.22 * smoothstep(y + 18 * grain, 71, 90)
      if (Math.abs(x) < 4 && Math.abs(h) < 4) tone = eye(x, h, grain, boar)
      const light = tone * tone * 127.5
      pixels[i * 4] = light
      pixels[i * 4 + 1] = light
      pixels[i * 4 + 2] = light
      pixels[i * 4 + 3] = 255
    }
  }
  const map = new THREE.DataTexture(new Uint8Array(pixels.buffer), size, size)
  map.generateMipmaps = true
  map.minFilter = THREE.LinearMipmapLinearFilter
  map.magFilter = THREE.LinearFilter
  map.needsUpdate = true
  coats.set(boar, map)
  return map
}

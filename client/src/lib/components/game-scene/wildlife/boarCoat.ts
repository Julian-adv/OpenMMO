import * as THREE from 'three'
import { createNoise2D, createRng } from '../../../utils/simplex-noise'
import { coatSize as size, coatTexture, eye } from './hoofedCoat'
import { boarSides } from './hoofedModel'

const { smoothstep, lerp } = THREE.MathUtils
const split = 302 // Torso below, limbs and ears above.
const pixelsPerCm = 3.2

export function boarCoat(geometry: THREE.BufferGeometry, bodyEnd: number) {
  const { position, color, skinIndex } = geometry.attributes
  const uv = new Float32Array(position.count * 2)
  for (let i = 0; i < position.count; i++) {
    const y = position.getY(i) * 100
    const z = position.getZ(i) * 100
    const joint = skinIndex.getX(i)
    let u = (z + 62) * pixelsPerCm
    let v = split + 10 + y * 2.69
    if (i < bodyEnd) {
      // Unwrap each half of the torso from belly to spine.
      const turn = (i % boarSides) / boarSides
      const wrap = 292 - 284 * Math.abs(((turn + 0.25) % 1) * 2 - 1)
      const rump = smoothstep(-z, 29, 57)
      u += 125 * Math.abs(position.getX(i)) * rump
      v = lerp(
        wrap,
        150 + (y - 51) * 4.8,
        Math.max(smoothstep(z, 42, 62), rump)
      )
      color.setXYZ(i, 1, 1, 1)
    } else if (joint === 2) {
      u = 20 + position.getX(i) * 440
    } else if (joint === 1 && y > 58) {
      u = 367 + Math.abs(position.getX(i)) * 265
      v = 400 + (y - 60) * 4
    } else if (joint === 1) {
      // Keep ivory and nose smooth.
      u = 480
      v = 350
    } else {
      const light = 1 + (z < 0 ? 0.48 : 0.24) * smoothstep(y, 26, 58)
      color.setXYZ(
        i,
        light * color.getX(i),
        light * color.getY(i),
        light * color.getZ(i)
      )
    }
    uv[2 * i] = u / size
    uv[2 * i + 1] = v / size
  }
  geometry.setAttribute('uv', new THREE.BufferAttribute(uv, 2))
  return bristleMaps()
}

function bristles() {
  const rng = createRng(5137)
  const flow = createNoise2D(845)
  const strands = new Float32Array(size * size)
  for (let i = 0; i < 9100; i++) {
    const x = rng() * size
    const y = rng() * size
    const leg = y >= split
    const face = smoothstep(x, 340, 415)
    const mane = smoothstep(y, 155, 285)
    const swirl = flow(x / 55, y / 54)
    const angle = leg
      ? 1.53 - 0.48 * smoothstep(y, 364, 465) + 0.22 * swirl
      : (1.1 -
          0.99 * mane +
          0.26 * swirl +
          0.48 * (1 - smoothstep(x, 35, 135))) *
        (1 - 0.62 * face)
    const length =
      (leg ? 15 : lerp(15 + 10 * mane, 9, face)) * (0.55 + rng() * 0.65)
    const tuft = (rng() - 0.5) * 0.52
    for (let j = 0; j < 8; j++) {
      const a = angle + (rng() - 0.5) * 0.31
      const dx = -Math.cos(a)
      const dy = -Math.sin(a)
      const offset = (rng() - 0.5) * 6
      const start = rng() * 6
      const shade = tuft + rng() - 0.5 + (j === 0 && !leg && x < 375 ? 0.38 : 0)
      for (let k = 0; k < length; k++) {
        const t = k / length
        const bend = offset * (1 - t * 0.6) + t * t * 1.7
        const u = Math.floor(x + dx * (k + start) - dy * bend)
        const v = Math.floor(y + dy * (k + start) + dx * bend)
        if (u < 0 || u >= size || v < 0 || v >= size) continue
        if (leg ? v < split : v >= split) continue
        strands[v * size + u] += shade * (1 - t * t)
      }
    }
  }
  return strands
}

function bristleMaps() {
  const hair = bristles()
  const noise = createNoise2D(240)
  const albedo = new Uint8ClampedArray(size * size * 4)
  const roughness = new Uint8ClampedArray(size * size * 2)
  for (let i = 0; i < hair.length; i++) {
    const u = i % size
    const v = Math.floor(i / size)
    const z = u / pixelsPerCm - 62
    const grain = hair[i]
    const patch = noise(u / 46, v / 39)
    let fiber: number, matte: number
    let r: number, g: number, b: number
    if (v >= split) {
      const bare = u > 450 || v < split + 30
      fiber = bare ? 0 : 0.9
      matte = bare ? 0.48 : 0.84
      r = g = b = bare ? 255 : 218 + 44 * grain + 14 * patch
    } else {
      const face = smoothstep(z, 44, 64)
      const ridge = v + 8 * grain + 11 * patch
      const mane = smoothstep(ridge, 184, 258) * (1 - face)
      const bib = 1 - smoothstep(ridge, 35, 116)
      const shoulder = 1 - smoothstep(Math.abs(z - 35 + 3 * grain), 4, 26)
      const cheek =
        face * (1 - smoothstep(z, 66, 85)) * (1 - smoothstep(v, 118, 200))
      const nose = smoothstep(z, 74, 92)
      const x = (z - 64) / 1.78
      const h = (v - 174) / 7.4
      const socket = smoothstep(x * x + h * h, 1, 5)
      fiber = (1 - nose) * socket * (1 - 0.42 * face)
      const tone =
        106 -
        49 * mane -
        29 * bib -
        26 * shoulder +
        38 * cheek -
        17 * nose +
        fiber * (patch * 12 + grain * (26 + 7 * mane))
      const light =
        Math.abs(x) < 4 && Math.abs(h) < 4 ? eye(x, h, grain * 0.07, true) : 1
      const warm = 1 - 0.65 * mane - 0.34 * nose
      r = tone * light
      g = (tone - 15 * warm) * light
      b = (tone - 29 * warm) * light
      matte = lerp(0.28, 0.87 - 0.24 * nose, socket)
    }
    albedo[4 * i] = r
    albedo[4 * i + 1] = g
    albedo[4 * i + 2] = b
    albedo[4 * i + 3] = 255
    roughness[2 * i + 1] = 255 * (matte - fiber * grain * 0.077)
    hair[i] = fiber * grain
  }

  const map = coatTexture(albedo)
  map.colorSpace = THREE.SRGBColorSpace
  return {
    map,
    normalMap: bristleNormals(hair),
    roughnessMap: coatTexture(roughness, THREE.RGFormat),
  }
}

function bristleNormals(hair: Float32Array) {
  const normal = new Uint8ClampedArray(size * size * 4)
  for (let i = 0; i < hair.length; i++) {
    const u = i % size
    const dx =
      u === 0 || u === size - 1 ? 0 : 0.37 * (hair[i - 1] - hair[i + 1])
    const dy = 0.37 * ((hair[i - size] ?? 0) - (hair[i + size] ?? 0))
    const scale = 127 / Math.sqrt(1 + dx * dx + dy * dy)
    normal[4 * i] = 128 + dx * scale
    normal[4 * i + 1] = 128 + dy * scale
    normal[4 * i + 2] = 128 + scale
    normal[4 * i + 3] = 255
  }
  return coatTexture(normal)
}

import * as THREE from 'three'
import { createRng } from '../../../utils/simplex-noise'

export const coatSize = 512

function texture(
  data: Uint8ClampedArray,
  height: number,
  format: THREE.PixelFormat = THREE.RGBAFormat
) {
  const map = new THREE.DataTexture(
    new Uint8Array(data.buffer),
    coatSize,
    height,
    format
  )
  map.generateMipmaps = true
  map.minFilter = THREE.LinearMipmapLinearFilter
  map.magFilter = THREE.LinearFilter
  map.needsUpdate = true
  return map
}

export function surfaceMaps(
  albedo: Uint8ClampedArray,
  relief: Float32Array,
  roughness: Uint8ClampedArray,
  strength: number,
  neutral = 188
) {
  const width = coatSize
  const height = relief.length / width
  if (neutral) bareSwatches(albedo, relief, roughness, neutral)
  const normal = new Uint8ClampedArray(relief.length * 4)
  for (let i = 0; i < relief.length; i++) {
    const u = i % width
    const dx =
      u === 0 || u === width - 1
        ? 0
        : strength * (relief[i - 1] - relief[i + 1])
    const dy = strength * ((relief[i - width] ?? 0) - (relief[i + width] ?? 0))
    const scale = 127 / Math.sqrt(1 + dx * dx + dy * dy)
    normal[4 * i] = 128 + dx * scale
    normal[4 * i + 1] = 128 + dy * scale
    normal[4 * i + 2] = 128 + scale
    normal[4 * i + 3] = 255
  }
  const map = texture(albedo, height)
  map.colorSpace = THREE.SRGBColorSpace
  return {
    map,
    normalMap: texture(normal, height),
    roughnessMap: texture(roughness, height, THREE.RGFormat),
  }
}

// The left margin contains neutral swatches for eyes, noses and horn.
function bareSwatches(
  albedo: Uint8ClampedArray,
  relief: Float32Array,
  roughness: Uint8ClampedArray,
  neutral: number
) {
  const height = relief.length / coatSize
  for (let v = 0; v < height; v++) {
    for (let u = 0; u < 20; u++) {
      const i = v * coatSize + u
      albedo[4 * i] = albedo[4 * i + 1] = albedo[4 * i + 2] = neutral
      relief[i] = 0
      roughness[2 * i + 1] = v < height / 2 ? 76 : 166
    }
  }
}

export function furStrands(
  height: number,
  seed: number,
  tufts: number,
  flow: (
    x: number,
    y: number
  ) => [angle: number, length: number, highlight: number],
  split = height
) {
  const rng = createRng(seed)
  const strands = new Float32Array(coatSize * height)
  for (let i = 0; i < tufts; i++) {
    const x = rng() * coatSize
    const y = rng() * height
    const minV = y < split ? 0 : split
    const maxV = y < split ? split : height
    const [angle, span, highlight] = flow(x, y)
    const length = span * (0.55 + rng() * 0.65)
    const tuft = (rng() - 0.5) * 0.52
    for (let j = 0; j < 8; j++) {
      const a = angle + (rng() - 0.5) * 0.31
      const dx = -Math.cos(a)
      const dy = -Math.sin(a)
      const offset = (rng() - 0.5) * 6
      const start = rng() * 6
      const shade = tuft + rng() - 0.5 + (j === 0 ? highlight : 0)
      for (let k = 0; k < length; k++) {
        const t = k / length
        const bend = offset * (1 - t * 0.6) + t * t * 1.7
        const u = Math.floor(x + dx * (k + start) - dy * bend)
        const v = Math.floor(y + dy * (k + start) + dx * bend)
        if (u < 0 || u >= coatSize || v < minV || v >= maxV) continue
        strands[v * coatSize + u] += shade * (1 - t * t)
      }
    }
  }
  return strands
}

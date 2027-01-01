import sharp from 'sharp'
import type { BufferGeometry, DataTexture, MeshStandardMaterial } from 'three'

const tile = 8

function coverage(geometries: BufferGeometry[], width: number, height: number) {
  const cols = width / tile
  const rows = height / tile
  const used = new Uint8Array(cols * rows)
  for (const g of geometries) {
    const indices = g.index!.array
    const uv = g.attributes.uv
    for (let i = 0; i < indices.length; i += 3) {
      let left = cols,
        top = rows,
        right = 0,
        bottom = 0
      for (let j = i; j < i + 3; j++) {
        const x = Math.floor(uv.getX(indices[j]) * cols)
        const y = Math.floor(uv.getY(indices[j]) * rows)
        left = Math.min(left, x)
        right = Math.max(right, x)
        top = Math.min(top, y)
        bottom = Math.max(bottom, y)
      }
      // Leave a tile around each UV triangle for filtering.
      for (
        let y = Math.max(0, top - 1);
        y <= Math.min(rows - 1, bottom + 1);
        y++
      )
        used.fill(
          1,
          y * cols + Math.max(0, left - 1),
          y * cols + Math.min(cols, right + 2)
        )
    }
  }
  return used
}

export async function encodeTextures(
  geometries: BufferGeometry[],
  material: MeshStandardMaterial
) {
  const base = (material.map as DataTexture).image
  const normal = (material.normalMap as DataTexture).image
  const roughness = (material.roughnessMap as DataTexture).image
  const { width, height } = base
  const used = coverage(geometries, width, height)
  const rgb = new Uint8Array(width * height * 3)
  const normals = new Uint8ClampedArray(rgb.length)
  const matte = new Uint8Array(width * height)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x
      const active =
        used[Math.floor(y / tile) * (width / tile) + Math.floor(x / tile)]
      for (let c = 0; c < 3; c++) {
        rgb[3 * i + c] = base.data![4 * i + c]
        // Quantize around the neutral normal to keep eyes and tusks smooth.
        const v = normal.data![4 * i + c]
        normals[3 * i + c] = active
          ? 128 + 12 * Math.round((v - 128) / 12)
          : c === 2
            ? 255
            : 128
      }
      matte[i] = roughness.data![2 * i + 1]
    }
  }

  // Keep the tile average for distant mip levels, discard unused fur detail.
  for (let t = 0; t < used.length; t++) {
    if (used[t]) continue
    const start =
      Math.floor(t / (width / tile)) * tile * width +
      (t % (width / tile)) * tile
    for (let c = 0; c < 3; c++) {
      let sum = 0
      for (let y = 0; y < tile; y++)
        for (let x = 0; x < tile; x++)
          sum += rgb[3 * (start + y * width + x) + c]
      const avg = Math.round(sum / (tile * tile))
      for (let y = 0; y < tile; y++)
        for (let x = 0; x < tile; x++)
          rgb[3 * (start + y * width + x) + c] = avg
    }
  }

  const raw = { width, height, channels: 3 as const }
  return Promise.all([
    sharp(rgb, { raw }).webp({ quality: 92 }).toBuffer(),
    sharp(normals, { raw }).webp({ lossless: true }).toBuffer(),
    sharp(matte, { raw: { width, height, channels: 1 } })
      .resize(width / 2, height / 2)
      .webp({ quality: 90 })
      .toBuffer(),
  ])
}

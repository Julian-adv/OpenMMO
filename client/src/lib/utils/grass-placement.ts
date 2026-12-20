import { TERRAIN_TILE_SIZE } from '../components/game-scene/terrain-utils'
import { TILE_DIM, sampleHeight } from '../managers/terrain-height-types'
import { createRng } from './simplex-noise'
import { wrapTileX } from '../terrain/world-wrap'
import { FLOATS_PER_INSTANCE } from './vegetation-instances'

export const HEADER_BYTES = 12 // 3 × u32

export const TYPE_SCALE: [number, number][] = [
  [0.4, 0.3],
  [0.5, 1],
  [0.42, 0.18],
]

export interface GrassPlacementData {
  shortCount: number
  tallCount: number
  flowerCount: number
  /** Interleaved f32: [x, y, z, rotation, scale] × shortCount, then × tallCount, then × flowerCount */
  buffer: ArrayBuffer
}

export function tileSeed(tileX: number, tileZ: number): number {
  return ((tileX * 73856093) ^ (tileZ * 19349663)) | 0
}

export function expandGrass(
  density: Uint8Array,
  tileX: number,
  tileZ: number,
  heightmap: Uint16Array | null,
  cleared?: Uint8Array
): GrassPlacementData {
  if (cleared) {
    density = density.slice()
    for (let cell = 0; cell < TILE_DIM * TILE_DIM; cell++) {
      if ((cleared[cell >> 3] & (1 << (cell & 7))) !== 0)
        density.fill(0, cell * 3, cell * 3 + 3)
    }
  }
  const total = density.reduce((sum, count) => sum + count, 0)
  const output = new ArrayBuffer(HEADER_BYTES + total * FLOATS_PER_INSTANCE * 4)
  const header = new Uint32Array(output, 0, 3)
  const placements = new Float32Array(output, HEADER_BYTES)
  let offset = 0
  const originX = tileX * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const originZ = tileZ * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const seed = tileSeed(wrapTileX(tileX), tileZ)
  for (let type = 0; type < 3; type++) {
    const start = offset
    const [scaleMin, scaleRange] = TYPE_SCALE[type]
    for (let cell = 0; cell < TILE_DIM * TILE_DIM; cell++) {
      const count = density[cell * 3 + type]
      if (count === 0) continue
      const rand = createRng(
        seed ^ Math.imul(cell + 1, 0x45d9f3b) ^ Math.imul(type + 1, 0x119de1f3)
      )
      const columns = Math.ceil(Math.sqrt(count))
      const rows = Math.ceil(count / columns)
      for (let i = 0; i < count; i++) {
        // Keep Float32 world coordinates inside their source cell.
        const localX =
          (cell % TILE_DIM) + 0.02 + 0.96 * (((i % columns) + rand()) / columns)
        const localZ =
          Math.floor(cell / TILE_DIM) +
          0.02 +
          0.96 * ((Math.floor(i / columns) + rand()) / rows)
        const rotation = rand() * Math.PI * 2
        const scale = scaleMin + rand() * scaleRange
        const y = heightmap ? sampleHeight(heightmap, localX, localZ) : 0
        if (heightmap && y < 0.05) continue
        placements[offset++] = originX + localX
        placements[offset++] = y
        placements[offset++] = originZ + localZ
        placements[offset++] = rotation
        placements[offset++] = scale
      }
    }
    header[type] = (offset - start) / FLOATS_PER_INSTANCE
  }
  return {
    shortCount: header[0],
    tallCount: header[1],
    flowerCount: header[2],
    buffer:
      offset === placements.length
        ? output
        : output.slice(0, HEADER_BYTES + offset * 4),
  }
}

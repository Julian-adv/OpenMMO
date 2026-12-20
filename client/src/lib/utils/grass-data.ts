import {
  filterVegetationInstances,
  FLOATS_PER_INSTANCE,
} from './vegetation-instances'

// V4 stores [short, tall, flower] counts per 1m cell; placements exist only in memory.

import {
  SHORT_GRASS_R_MIN,
  SHORT_GRASS_R_MAX,
  TALL_GRASS_R_MIN,
  TALL_GRASS_R_MAX,
} from '../shaders/grass-material'
import { getTreeInstanceData, type TreePlacementData } from './tree-data'
import { TERRAIN_TILE_SIZE } from '../components/game-scene/terrain-utils'
import { TILE_DIM, sampleHeight } from '../managers/terrain-height-types'
import { createRng } from './simplex-noise'
import {
  expandGrass,
  HEADER_BYTES,
  tileSeed,
  TYPE_SCALE,
  type GrassPlacementData,
} from './grass-placement'
import type { TerrainHeightManager } from '../managers/terrainHeightManager'
import { getCurrentPreset } from '../stores/graphicsSettings'
import {
  BYTES_PER_CELL,
  VEGMETA_OFFSET,
  writeGrass,
} from '../terrain/splat-encoding'
import {
  buildGrassMask,
  scatterGrassCircles,
} from '../terrain/terrain-splat-gen'

export type { GrassPlacementData } from './grass-placement'

const CHANNELS = 4
const V4_MAGIC = 0x47523034
const V4_HEADER_BYTES = 4
const V4_FILE_BYTES = V4_HEADER_BYTES + TILE_DIM * TILE_DIM * 3

const V3_MAGIC = 0x47523033 // "GR03"
const V3_HEADER_BYTES = 16 // magic + 3 × u32
const V3_BYTES_PER_INSTANCE = 6 // u16 localX, u16 localZ, u8 rotation, u8 scale

const [
  [SHORT_SCALE_MIN, SHORT_SCALE_RANGE],
  [TALL_SCALE_MIN, TALL_SCALE_RANGE],
  [FLOWER_SCALE_MIN, FLOWER_SCALE_RANGE],
] = TYPE_SCALE

interface VegParams {
  rMin: number
  rMax: number
  scaleMin: number
  scaleRange: number
  bladesPerAxis: number
}

const SHORT_BLADES_PER_AXIS = 8
const TALL_BLADES_PER_AXIS = 6
const BOUNDARY_BLEND_RATIO = 0.3

const SHORT_PARAMS: VegParams = {
  rMin: SHORT_GRASS_R_MIN,
  rMax: SHORT_GRASS_R_MAX,
  scaleMin: SHORT_SCALE_MIN,
  scaleRange: SHORT_SCALE_RANGE,
  bladesPerAxis: SHORT_BLADES_PER_AXIS,
}

const TALL_PARAMS: VegParams = {
  rMin: TALL_GRASS_R_MIN,
  rMax: TALL_GRASS_R_MAX,
  scaleMin: TALL_SCALE_MIN,
  scaleRange: TALL_SCALE_RANGE,
  bladesPerAxis: TALL_BLADES_PER_AXIS,
}

const NEIGHBOR_OFFSETS: [number, number][] = [
  [0, -1],
  [0, 1],
  [-1, 0],
  [1, 0],
]

/** Check if a cell borders a cell of the other grass type. */
function isBoundaryCell(
  splatData: Uint8Array,
  cx: number,
  cz: number,
  otherRMin: number,
  otherRMax: number
): boolean {
  for (const [dx, dz] of NEIGHBOR_OFFSETS) {
    const nx = cx + dx
    const nz = cz + dz
    if (nx < 0 || nx >= TILE_DIM || nz < 0 || nz >= TILE_DIM) continue
    const r = splatData[(nz * TILE_DIM + nx) * CHANNELS + 3]
    if (r >= otherRMin && r <= otherRMax) return true
  }
  return false
}

function concatFloat32(a: Float32Array, b: Float32Array): Float32Array {
  if (b.length === 0) return a
  if (a.length === 0) return b
  const out = new Float32Array(a.length + b.length)
  out.set(a, 0)
  out.set(b, a.length)
  return out
}

function computeInstances(
  params: VegParams,
  otherParams: VegParams,
  tileX: number,
  tileZ: number,
  splatData: Uint8Array,
  heightmap: Uint16Array
): { own: Float32Array; converted: Float32Array } {
  const tileMinX = tileX * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const tileMinZ = tileZ * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const bpa = params.bladesPerAxis
  const step = 1.0 / bpa
  const densityRange = params.rMax - params.rMin
  const rand = createRng(tileSeed(tileX, tileZ) ^ params.rMin)

  const ownInstances: number[] = []
  const convertedInstances: number[] = []

  for (let cz = 0; cz < TILE_DIM; cz++) {
    for (let cx = 0; cx < TILE_DIM; cx++) {
      const rVal = splatData[(cz * TILE_DIM + cx) * CHANNELS + 3]
      if (rVal < params.rMin || rVal > params.rMax) continue
      const density = densityRange > 0 ? (rVal - params.rMin) / densityRange : 1
      const boundary = isBoundaryCell(
        splatData,
        cx,
        cz,
        otherParams.rMin,
        otherParams.rMax
      )

      for (let dz = 0; dz < bpa; dz++) {
        for (let dx = 0; dx < bpa; dx++) {
          const localX = cx + dx * step + rand() * step
          const localZ = cz + dz * step + rand() * step
          if (rand() >= density) continue
          const worldY = sampleHeight(heightmap, localX, localZ)
          if (worldY < 0.05) continue

          const rotation = rand() * Math.PI * 2
          const isConverted = boundary && rand() < BOUNDARY_BLEND_RATIO
          const scale = isConverted
            ? otherParams.scaleMin + rand() * otherParams.scaleRange
            : params.scaleMin + rand() * params.scaleRange

          const target = isConverted ? convertedInstances : ownInstances
          target.push(
            tileMinX + localX,
            worldY,
            tileMinZ + localZ,
            rotation,
            scale
          )
        }
      }
    }
  }

  return {
    own: new Float32Array(ownInstances),
    converted: new Float32Array(convertedInstances),
  }
}

/**
 * Scatter flowers within short grass cells.
 * Lower grass density (lower R value) → higher flower probability.
 * R=230 (sparsest) → ~50%, R=239 (densest) → ~1%
 */
function computeFlowerInstances(
  tileX: number,
  tileZ: number,
  splatData: Uint8Array,
  heightmap: Uint16Array
): Float32Array {
  const tileMinX = tileX * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const tileMinZ = tileZ * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const rand = createRng(tileSeed(tileX, tileZ) ^ 0xf10e)
  const densityRange = SHORT_GRASS_R_MAX - SHORT_GRASS_R_MIN

  const instances: number[] = []

  for (let cz = 0; cz < TILE_DIM; cz++) {
    for (let cx = 0; cx < TILE_DIM; cx++) {
      const rVal = splatData[(cz * TILE_DIM + cx) * CHANNELS + 3]
      if (rVal < SHORT_GRASS_R_MIN || rVal > SHORT_GRASS_R_MAX) continue

      // Flower probability: high when grass is sparse, low when dense.
      // t=0 (low vegMeta, sparse) → 80%, t=1 (high, dense) → 10%
      const t = (rVal - SHORT_GRASS_R_MIN) / densityRange
      const flowerProb = 0.4 * Math.pow(0.125, t) // 0.40 → 0.05

      // One flower chance per cell
      const localX = cx + 0.5 + (rand() - 0.5) * 0.8
      const localZ = cz + 0.5 + (rand() - 0.5) * 0.8
      if (rand() >= flowerProb) continue

      const worldY = sampleHeight(heightmap, localX, localZ)
      if (worldY < 0.05) continue

      const rotation = rand() * Math.PI * 2
      const scale = FLOWER_SCALE_MIN + rand() * FLOWER_SCALE_RANGE

      instances.push(
        tileMinX + localX,
        worldY,
        tileMinZ + localZ,
        rotation,
        scale
      )
    }
  }

  return new Float32Array(instances)
}

function packGrassBuffer(
  shortData: Float32Array,
  tallData: Float32Array,
  flowerData: Float32Array
): GrassPlacementData {
  const shortCount = shortData.length / FLOATS_PER_INSTANCE
  const tallCount = tallData.length / FLOATS_PER_INSTANCE
  const flowerCount = flowerData.length / FLOATS_PER_INSTANCE

  const totalBytes =
    HEADER_BYTES + (shortData.length + tallData.length + flowerData.length) * 4
  const buffer = new ArrayBuffer(totalBytes)
  const header = new Uint32Array(buffer, 0, 3)
  header[0] = shortCount
  header[1] = tallCount
  header[2] = flowerCount

  const body = new Float32Array(buffer, HEADER_BYTES)
  body.set(shortData, 0)
  body.set(tallData, shortData.length)
  body.set(flowerData, shortData.length + tallData.length)

  return { shortCount, tallCount, flowerCount, buffer }
}

/**
 * Compute grass placement data for a single tile.
 * Requires heightmap and splatmap data to be already loaded in the manager.
 */
export function computeGrassPlacement(
  tileX: number,
  tileZ: number,
  splatData: Uint8Array,
  hMgr: TerrainHeightManager
): GrassPlacementData {
  const heightmap = hMgr.getHeightmap(tileX, tileZ)
  if (!heightmap) {
    return packGrassBuffer(
      new Float32Array(0),
      new Float32Array(0),
      new Float32Array(0)
    )
  }

  const shortResult = computeInstances(
    SHORT_PARAMS,
    TALL_PARAMS,
    tileX,
    tileZ,
    splatData,
    heightmap
  )
  const tallResult = computeInstances(
    TALL_PARAMS,
    SHORT_PARAMS,
    tileX,
    tileZ,
    splatData,
    heightmap
  )
  const shortInstances = concatFloat32(shortResult.own, tallResult.converted)
  const tallInstances = concatFloat32(tallResult.own, shortResult.converted)
  const flowerInstances = computeFlowerInstances(
    tileX,
    tileZ,
    splatData,
    heightmap
  )

  return packGrassBuffer(shortInstances, tallInstances, flowerInstances)
}

/**
 * Generate and save grass data for a batch of tiles via the manager.
 * Yields to the event loop periodically and saves in parallel batches.
 */
export async function generateAndSaveGrassData(
  tiles: { tileX: number; tileZ: number; splatmap: Uint8Array }[],
  hMgr: TerrainHeightManager,
  grassMgr: {
    saveGrassData(
      tileX: number,
      tileZ: number,
      data: GrassPlacementData
    ): Promise<void>
  },
  onProgress?: (label: string) => void
): Promise<void> {
  const BATCH_SIZE = 8
  const grassResults: {
    tileX: number
    tileZ: number
    data: GrassPlacementData
  }[] = []
  for (let i = 0; i < tiles.length; i++) {
    const tile = tiles[i]
    const data = computeGrassPlacement(
      tile.tileX,
      tile.tileZ,
      tile.splatmap,
      hMgr
    )
    grassResults.push({ tileX: tile.tileX, tileZ: tile.tileZ, data })
    if (i % 4 === 3) {
      onProgress?.(`Generating grass... ${i + 1}/${tiles.length}`)
      await new Promise((r) => setTimeout(r, 0))
    }
  }
  for (let i = 0; i < grassResults.length; i += BATCH_SIZE) {
    const batch = grassResults.slice(i, i + BATCH_SIZE)
    onProgress?.(
      `Saving grass... ${Math.min(i + BATCH_SIZE, grassResults.length)}/${grassResults.length}`
    )
    await Promise.all(
      batch.map((g) => grassMgr.saveGrassData(g.tileX, g.tileZ, g.data))
    )
  }
}

/** Base radius around each tree center in which grass/flowers are removed, scaled by tree scale. */
export const TREE_CLEAR_RADIUS_BASE = 0.7

/**
 * Filter all grass/flower types by a removal predicate.
 * Returns null if no instances were removed (caller can skip saving).
 */
export function filterGrassData(
  data: GrassPlacementData,
  shouldRemove: (x: number, z: number) => boolean
): GrassPlacementData | null {
  const shortRaw = getInstanceData(data, 'short')
  const tallRaw = getInstanceData(data, 'tall')
  const flowerRaw = getInstanceData(data, 'flower')

  const shortFiltered = filterVegetationInstances(shortRaw, shouldRemove)
  const tallFiltered = filterVegetationInstances(tallRaw, shouldRemove)
  const flowerFiltered = filterVegetationInstances(flowerRaw, shouldRemove)

  if (
    shortFiltered === shortRaw &&
    tallFiltered === tallRaw &&
    flowerFiltered === flowerRaw
  ) {
    return null
  }

  return packGrassBuffer(shortFiltered, tallFiltered, flowerFiltered)
}

/**
 * Remove grass/flower instances that overlap with tree trunks.
 * Returns null if no instances were removed (caller can skip saving).
 */
export function removeGrassNearTrees(
  grassData: GrassPlacementData,
  treeData: TreePlacementData
): GrassPlacementData | null {
  const totalTrees = treeData.tree1Count + treeData.tree2Count
  if (totalTrees === 0) return null

  // Store x, z, r² per tree (radius proportional to tree scale)
  const treeInfo = new Float64Array(totalTrees * 3)
  let idx = 0
  for (const type of ['tree1', 'tree2'] as const) {
    const raw = getTreeInstanceData(treeData, type)
    for (let i = 0; i < raw.length; i += FLOATS_PER_INSTANCE) {
      const scale = raw[i + 4]
      const r = TREE_CLEAR_RADIUS_BASE * scale
      treeInfo[idx++] = raw[i]
      treeInfo[idx++] = raw[i + 2]
      treeInfo[idx++] = r * r // r²
    }
  }

  return filterGrassData(grassData, (x, z) => {
    for (let i = 0; i < totalTrees; i++) {
      const base = i * 3
      const dx = x - treeInfo[base]
      const dz = z - treeInfo[base + 1]
      if (dx * dx + dz * dz <= treeInfo[base + 2]) return true
    }
    return false
  })
}

/** Clear cells overlapping a world-space rectangle. */
export function removeGrassInRect(
  data: GrassPlacementData,
  minX: number,
  minZ: number,
  maxX: number,
  maxZ: number
): GrassPlacementData | null {
  return filterGrassData(
    data,
    (x, z) =>
      Math.floor(x) <= maxX &&
      Math.floor(x) + 1 > minX &&
      Math.floor(z) <= maxZ &&
      Math.floor(z) + 1 > minZ
  )
}

export function encodeGrassBuffer(
  data: GrassPlacementData,
  tileX: number,
  tileZ: number
): ArrayBuffer {
  const bytes = new Uint8Array(V4_FILE_BYTES)
  new DataView(bytes.buffer).setUint32(0, V4_MAGIC, true)
  const originX = tileX * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const originZ = tileZ * TERRAIN_TILE_SIZE - TERRAIN_TILE_SIZE / 2
  const types = ['short', 'tall', 'flower'] as const
  for (let type = 0; type < types.length; type++) {
    const raw = getInstanceData(data, types[type])
    for (let i = 0; i < raw.length; i += FLOATS_PER_INSTANCE) {
      const x = Math.min(
        TILE_DIM - 1,
        Math.max(0, Math.floor(raw[i] - originX))
      )
      const z = Math.min(
        TILE_DIM - 1,
        Math.max(0, Math.floor(raw[i + 2] - originZ))
      )
      const index = V4_HEADER_BYTES + (z * TILE_DIM + x) * 3 + type
      bytes[index] = Math.min(255, bytes[index] + 1)
    }
  }
  return bytes.buffer
}

export function readGrassDensity(buffer: ArrayBuffer): Uint8Array {
  const view = new DataView(buffer)
  if (buffer.byteLength < 4) throw new Error('Invalid grass tile')
  const magic = view.getUint32(0, true)
  if (magic === V4_MAGIC && buffer.byteLength === V4_FILE_BYTES)
    return new Uint8Array(buffer, V4_HEADER_BYTES)
  if (magic !== V3_MAGIC || buffer.byteLength < V3_HEADER_BYTES)
    throw new Error('Invalid grass tile')
  const counts = [4, 8, 12].map((offset) => view.getUint32(offset, true))
  const total = counts.reduce((sum, count) => sum + count, 0)
  if (buffer.byteLength !== V3_HEADER_BYTES + total * V3_BYTES_PER_INSTANCE)
    throw new Error('Invalid grass tile length')
  const density = new Uint8Array(TILE_DIM * TILE_DIM * 3)
  let offset = V3_HEADER_BYTES
  for (let type = 0; type < counts.length; type++) {
    for (let i = 0; i < counts[type]; i++, offset += V3_BYTES_PER_INSTANCE) {
      const x = Math.min(
        TILE_DIM - 1,
        Math.floor((view.getUint16(offset, true) * TILE_DIM) / 65535)
      )
      const z = Math.min(
        TILE_DIM - 1,
        Math.floor((view.getUint16(offset + 2, true) * TILE_DIM) / 65535)
      )
      const index = (z * TILE_DIM + x) * 3 + type
      density[index] = Math.min(255, density[index] + 1)
    }
  }
  return density
}

export function decodeGrassData(
  buffer: ArrayBuffer,
  tileX: number,
  tileZ: number,
  heightmap: Uint16Array | null,
  cleared?: Uint8Array
): GrassPlacementData {
  return expandGrass(readGrassDensity(buffer), tileX, tileZ, heightmap, cleared)
}

/** Deterministically thin a Float32Array of instances by keeping only a fraction. */
function thinInstances(src: Float32Array, keep: number): Float32Array {
  if (keep >= 1) return src
  return filterVegetationInstances(src, (x, z) => {
    const h =
      ((Math.imul((x * 374761) | 0, 668265263) ^
        Math.imul((z * 550929) | 0, 374761393)) >>>
        0) /
      0xffffffff
    return h >= keep
  })
}

/** Extract raw instance Float32Array for a given type from decoded data. */
export function getInstanceData(
  data: GrassPlacementData,
  type: 'short' | 'tall' | 'flower'
): Float32Array {
  const shortFloats = data.shortCount * FLOATS_PER_INSTANCE
  const tallFloats = data.tallCount * FLOATS_PER_INSTANCE

  switch (type) {
    case 'short':
      return new Float32Array(data.buffer, HEADER_BYTES, shortFloats)
    case 'tall':
      return new Float32Array(
        data.buffer,
        HEADER_BYTES + shortFloats * 4,
        tallFloats
      )
    case 'flower':
      return new Float32Array(
        data.buffer,
        HEADER_BYTES + (shortFloats + tallFloats) * 4,
        data.flowerCount * FLOATS_PER_INSTANCE
      )
  }
}

/**
 * Extract instance data with density thinning applied.
 * Use this for display; use getInstanceData() for data manipulation.
 */
export function getThinnedInstanceData(
  data: GrassPlacementData,
  type: 'short' | 'tall' | 'flower'
): Float32Array {
  const raw = getInstanceData(data, type)
  if (type === 'flower') return raw
  return thinInstances(raw, getCurrentPreset().grassDensity)
}

/**
 * Regenerate vegMeta (byte 3) for a tile's splatmap in-place. Uses the same
 * scatter helper and seed as the region generator, so the resulting pattern
 * matches what `generateSplatMap` would have produced for this tile — grass
 * circles continue naturally across tile borders without seams.
 */
export function regenerateVegMeta(
  splatData: Uint8Array,
  tileX: number,
  tileZ: number
): void {
  const D = TILE_DIM
  const grassMask = buildGrassMask(splatData, D * D)
  const densityGrid = new Uint8Array(D * D)
  const typeGrid = new Uint8Array(D * D)
  scatterGrassCircles(
    D,
    D,
    tileX * D,
    tileZ * D,
    grassMask,
    densityGrid,
    typeGrid,
    0
  )

  for (let i = 0; i < D * D; i++) {
    splatData[i * BYTES_PER_CELL + VEGMETA_OFFSET] = writeGrass(
      densityGrid[i],
      typeGrid[i] === 1
    )
  }
}

import { RegionImageCache } from './regionImageCache'
import { pickMinimapSourceSize } from './regionMinimapGenerator'
import { REGION_CELLS, TILE_DIM, regionKey } from './terrain-constants'
import {
  WORLD_MIN_REGION_Z,
  WORLD_MAX_REGION_Z,
  wrapRegionX,
} from './world-wrap'
import type { WorldMapView } from '../utils/worldMapViewState'

export interface MapViewport extends WorldMapView {
  width: number
  height: number
}

interface MapTile {
  rx: number
  rz: number
  copies: number[]
  distanceSq: number
}

export function planWorldMapTiles(view: MapViewport, dpr: number) {
  const { camX, camZ, width, height, zoomSpan } = view
  const scale = Math.min(width, height) / (zoomSpan * REGION_CELLS)
  const sourceSize = pickMinimapSourceSize(REGION_CELLS * scale * dpr)
  const halfWidth = width / (2 * scale)
  const halfHeight = height / (2 * scale)
  const halfExtent = (halfWidth + halfHeight) / Math.SQRT2
  const left = camX - halfExtent
  const top = camZ - halfExtent
  const index = (v: number) => Math.floor((v + TILE_DIM / 2) / REGION_CELLS)
  const minZ = Math.max(WORLD_MIN_REGION_Z, index(top))
  const maxZ = Math.min(WORLD_MAX_REGION_Z, index(camZ + halfExtent))
  const minX = index(left)
  const maxX = index(camX + halfExtent)
  const tiles = new Map<string, MapTile>()
  const radius = REGION_CELLS / Math.SQRT2
  const offset = (REGION_CELLS - TILE_DIM) / 2
  for (let rz = minZ; rz <= maxZ; rz++) {
    const dz = rz * REGION_CELLS + offset - camZ
    for (let x = minX; x <= maxX; x++) {
      const dx = x * REGION_CELLS + offset - camX
      // Test the tile and viewport axes of the -45° map.
      if (
        Math.max(Math.abs(dx), Math.abs(dz)) >= halfExtent + REGION_CELLS / 2 ||
        Math.abs(dx + dz) / Math.SQRT2 >= halfWidth + radius ||
        Math.abs(dz - dx) / Math.SQRT2 >= halfHeight + radius
      )
        continue
      const rx = wrapRegionX(x)
      const key = regionKey(rx, rz)
      const distanceSq = dx * dx + dz * dz
      const tile = tiles.get(key)
      if (tile) {
        tile.copies.push(x)
        tile.distanceSq = Math.min(tile.distanceSq, distanceSq)
      } else {
        tiles.set(key, { rx, rz, copies: [x], distanceSq })
      }
    }
  }
  const ordered = [...tiles.values()].sort(
    (a, b) => a.distanceSq - b.distanceSq
  )
  return {
    tiles: ordered,
    scale,
    sourceSize,
    left,
    top,
    extent: halfExtent * 2,
  }
}

type Paint = (tile: MapTile, image: CanvasImageSource) => void
const MAX_REQUESTS = 6

export class WorldMapTileLoader {
  private active = new Map<string, AbortController>()
  private visible = new Map<string, MapTile>()
  private waiting: string[] = []
  private paint?: Paint
  private version = 0
  private size = 0

  constructor(private cache: RegionImageCache) {}

  update(
    plan: ReturnType<typeof planWorldMapTiles>,
    version: number,
    paint: Paint
  ) {
    if (this.version !== version || this.size !== plan.sourceSize) this.clear()
    this.version = version
    this.size = plan.sourceSize
    this.paint = paint
    this.visible.clear()
    this.waiting.length = 0
    // Touch central tiles last for LRU eviction and pop them first for download.
    for (let i = plan.tiles.length - 1; i >= 0; i--) {
      const tile = plan.tiles[i]
      const { rx, rz } = tile
      const cached = this.cache.bestCached(rx, rz, version, this.size)
      if (cached) {
        paint(tile, cached.image)
        if (cached.size >= this.size) continue
      }
      const key = regionKey(rx, rz)
      this.visible.set(key, tile)
      if (!this.active.has(key)) this.waiting.push(key)
    }
    for (const [key, controller] of this.active) {
      if (this.visible.has(key)) continue
      controller.abort()
      this.active.delete(key)
    }
    this.pump()
  }

  clear() {
    for (const controller of this.active.values()) controller.abort()
    this.active.clear()
    this.visible.clear()
    this.waiting.length = 0
    this.paint = undefined
  }

  private pump() {
    while (this.active.size < MAX_REQUESTS && this.waiting.length) {
      const key = this.waiting.pop()!
      const { rx, rz } = this.visible.get(key)!
      const controller = new AbortController()
      this.active.set(key, controller)
      void this.cache
        .load(rx, rz, this.version, this.size, controller.signal)
        .then((image) => {
          if (this.active.get(key) !== controller) return
          this.active.delete(key)
          const tile = this.visible.get(key)
          this.visible.delete(key)
          if (tile && image) this.paint?.(tile, image)
          this.pump()
        })
    }
  }
}

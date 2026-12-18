import { loadTerrainFile } from '../network/terrainFileSource'
import { GrassDecoder } from '../utils/grass-decoder'
import { apiFetch, getTerrainApiUrl } from '../utils/networkUtils'
import {
  decodeGrassData,
  readGrassDensity,
  encodeGrassBuffer,
  removeGrassInRect,
  filterGrassData,
  type GrassPlacementData,
} from '../utils/grass-data'
import { worldRectToTileBounds } from '../components/game-scene/terrain-utils'
import { tileKey } from './terrain-height-types'
import type { TerrainHeightManager } from './terrainHeightManager'
import { clearedCellAt } from '../terrain/landscaping'
import { wrapTileX } from '../terrain/world-wrap'

export interface GrassCarveRect {
  minX: number
  minZ: number
  maxX: number
  maxZ: number
}

export class TerrainGrassDataManager {
  private decoder = new GrassDecoder()
  private cache = new Map<string, GrassPlacementData>()
  private originalGrass = new Map<string, GrassPlacementData>()
  private inflight = new Map<string, Promise<GrassPlacementData | null>>()
  private ensureInflight = new Map<string, Promise<boolean>>()
  /** Tiles known to have no server data (404). Prevents repeated fetches. */
  private missingTiles = new Set<string>()
  private terrainApiUrl: string
  private generation = 0
  private restarting = new Set<string>()
  private landscapingMasks = new Map<string, Uint8Array>()
  private tileUpdateListeners: ((tileX: number, tileZ: number) => void)[] = []
  private heightManager: TerrainHeightManager
  private _suppressListeners = false

  constructor(heightManager: TerrainHeightManager) {
    this.terrainApiUrl = getTerrainApiUrl()
    this.heightManager = heightManager
  }

  /** Suppress tile-update listeners during bulk operations.
   *  Call with `true` before batch saves, `false` when done. */
  set suppressListeners(v: boolean) {
    this._suppressListeners = v
  }

  /** Subscribe to tile data updates. Returns unsubscribe function. */
  onTileUpdated(cb: (tileX: number, tileZ: number) => void): () => void {
    this.tileUpdateListeners.push(cb)
    return () => {
      this.tileUpdateListeners = this.tileUpdateListeners.filter(
        (l) => l !== cb
      )
    }
  }

  async loadGrassData(
    tileX: number,
    tileZ: number
  ): Promise<GrassPlacementData | null> {
    const key = tileKey(tileX, tileZ)

    const cached = this.cache.get(key)
    if (cached) return cached

    if (this.missingTiles.has(key)) return null

    const existing = this.inflight.get(key)
    if (existing) return existing

    return this.startLoad(tileX, tileZ)
  }

  private startLoad(tileX: number, tileZ: number, snapshot?: Uint8Array) {
    const key = tileKey(tileX, tileZ)
    const maskKey = tileKey(wrapTileX(tileX), tileZ)
    const gen = this.generation
    const isCurrent = (): boolean => this.inflight.get(key) === promise
    const replacement = () => {
      if (gen !== this.generation) return null
      const current = this.inflight.get(key) ?? this.cache.get(key)
      if (current) return current
      return this.restarting.has(key) ? this.loadGrassData(tileX, tileZ) : null
    }
    this.restarting.delete(key)
    const promise = Promise.resolve().then(
      async (): Promise<GrassPlacementData | null> => {
        try {
          if (!isCurrent()) return replacement()
          let density = snapshot
          if (!density) {
            const { bytes, cleared } = await loadTerrainFile(
              this.terrainApiUrl,
              tileX,
              tileZ,
              'grass'
            )
            if (!isCurrent()) return replacement()
            if (!bytes) {
              this.missingTiles.add(key)
              return null
            }
            this.applyLandscapingMask(tileX, tileZ, cleared)
            density = readGrassDensity(bytes.buffer)
          }
          const heightmap =
            this.heightManager.getHeightmap(tileX, tileZ) ??
            (await this.heightManager.loadHeightmap(tileX, tileZ))
          while (isCurrent()) {
            const mask = this.landscapingMasks.get(maskKey)
            const data = await this.decoder.decode(
              density,
              tileX,
              tileZ,
              heightmap,
              mask
            )
            if (!isCurrent()) return replacement()
            if (!data) return null
            if (mask !== this.landscapingMasks.get(maskKey)) continue
            this.cache.set(key, data)
            if (snapshot) {
              for (const cb of this.tileUpdateListeners) cb(tileX, tileZ)
            }
            return data
          }
          return replacement()
        } catch (e) {
          if (!isCurrent()) return replacement()
          console.error(`Grass data fetch error (${tileX}, ${tileZ}):`, e)
          return null
        } finally {
          if (isCurrent()) this.inflight.delete(key)
        }
      }
    )
    this.inflight.set(key, promise)
    return promise
  }

  /** Snapshot the original grass before any carved tile reaches the server. */
  ensureOriginalGrass(tileX: number, tileZ: number): Promise<boolean> {
    const key = tileKey(tileX, tileZ)
    if (this.originalGrass.has(key)) return Promise.resolve(true)
    const pending = this.ensureInflight.get(key)
    if (pending) return pending
    const current = this.cache.get(key)
    if (!current) return Promise.resolve(false)
    const snapshot: GrassPlacementData = {
      shortCount: current.shortCount,
      tallCount: current.tallCount,
      flowerCount: current.flowerCount,
      buffer: current.buffer.slice(0),
    }
    const promise = (async () => {
      const response = await apiFetch(
        `${this.terrainApiUrl}/api/terrain/grass-original/${tileX}/${tileZ}/ensure`,
        { method: 'POST' }
      ).catch(() => null)
      this.ensureInflight.delete(key)
      if (!response?.ok) {
        console.error(
          `Grass original ensure failed (${tileX}, ${tileZ}): ${response?.status ?? 'network error'}`
        )
        return false
      }
      this.originalGrass.set(key, snapshot)
      return true
    })()
    this.ensureInflight.set(key, promise)
    return promise
  }

  /** Remove grass inside the given world rects across every affected tile.
   *  Owns the carve invariant: the original snapshot is ensured before a
   *  carved tile is saved, and the save is skipped if that guarantee fails. */
  async removeGrassInRects(rects: GrassCarveRect[]): Promise<void> {
    if (rects.length === 0) return

    const tileBuckets = new Map<
      string,
      { tx: number; tz: number; rects: GrassCarveRect[] }
    >()
    for (const rect of rects) {
      const { tileMinX, tileMaxX, tileMinZ, tileMaxZ } = worldRectToTileBounds(
        rect.minX,
        rect.minZ,
        rect.maxX,
        rect.maxZ
      )
      for (let tz = tileMinZ; tz <= tileMaxZ; tz++) {
        for (let tx = tileMinX; tx <= tileMaxX; tx++) {
          const key = tileKey(tx, tz)
          let bucket = tileBuckets.get(key)
          if (!bucket) {
            bucket = { tx, tz, rects: [] }
            tileBuckets.set(key, bucket)
          }
          bucket.rects.push(rect)
        }
      }
    }

    await Promise.all(
      [...tileBuckets.values()].map(async ({ tx, tz, rects }) => {
        let data =
          this.getCachedGrassData(tx, tz) ?? (await this.loadGrassData(tx, tz))
        if (!data) return
        let changed = false
        for (const rect of rects) {
          const filtered = removeGrassInRect(
            data,
            rect.minX,
            rect.minZ,
            rect.maxX,
            rect.maxZ
          )
          if (filtered) {
            data = filtered
            changed = true
          }
        }
        if (!changed) return
        // Snapshot from the still-uncarved cache before persisting the carve.
        if (!(await this.ensureOriginalGrass(tx, tz))) {
          console.error(`Skipping grass carve save (${tx}, ${tz}): no original`)
          return
        }
        await this.saveGrassData(tx, tz, data)
      })
    )
  }

  /** Load original (pre-housing) grass data from server. Returns null if none exists. */
  async loadOriginalGrass(
    tileX: number,
    tileZ: number
  ): Promise<GrassPlacementData | null> {
    const key = tileKey(tileX, tileZ)
    if (this.originalGrass.has(key)) return this.originalGrass.get(key)!
    try {
      const url = `${this.terrainApiUrl}/api/terrain/grass-original/${tileX}/${tileZ}`
      const response = await fetch(url)
      if (response.status === 404 || !response.ok) return null
      const buffer = await response.arrayBuffer()
      const heightmap =
        this.heightManager.getHeightmap(tileX, tileZ) ??
        (await this.heightManager.loadHeightmap(tileX, tileZ))
      const data = decodeGrassData(buffer, tileX, tileZ, heightmap)
      this.originalGrass.set(key, data)
      return data
    } catch {
      return null
    }
  }

  /** Restore grass data for a tile from the original snapshot.
   *  Returns true if restored, false if no original exists. */
  async restoreFromOriginal(tileX: number, tileZ: number): Promise<boolean> {
    const key = tileKey(tileX, tileZ)
    const original =
      this.originalGrass.get(key) ??
      // Try loading from server (e.g. after page refresh)
      (await this.loadOriginalGrass(tileX, tileZ))
    if (!original) return false
    // Deep copy so original stays pristine
    const restored: GrassPlacementData = {
      shortCount: original.shortCount,
      tallCount: original.tallCount,
      flowerCount: original.flowerCount,
      buffer: original.buffer.slice(0),
    }
    await this.saveGrassData(tileX, tileZ, restored)
    return true
  }

  /** Save pre-computed grass data to the server. */
  async saveGrassData(
    tileX: number,
    tileZ: number,
    data: GrassPlacementData
  ): Promise<void> {
    data = this.filterLandscaping(tileX, tileZ, data)
    const key = tileKey(tileX, tileZ)
    this.inflight.delete(key)
    this.cache.set(key, data)
    this.missingTiles.delete(key)

    if (!this._suppressListeners) {
      for (const cb of this.tileUpdateListeners) cb(tileX, tileZ)
    }

    try {
      const url = `${this.terrainApiUrl}/api/terrain/grass/${tileX}/${tileZ}`
      const wireBuffer = encodeGrassBuffer(data, tileX, tileZ)
      const response = await apiFetch(url, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: wireBuffer,
      })
      if (!response.ok) {
        console.error(
          `Failed to save grass data (${tileX}, ${tileZ}): ${response.status}`
        )
      }
    } catch (e) {
      console.error(`Grass data save error (${tileX}, ${tileZ}):`, e)
    }
  }

  /** Get cached grass data (synchronous). */
  getCachedGrassData(tileX: number, tileZ: number): GrassPlacementData | null {
    return this.cache.get(tileKey(tileX, tileZ)) ?? null
  }

  private filterLandscaping(
    tileX: number,
    tileZ: number,
    data: GrassPlacementData
  ) {
    const mask = this.landscapingMasks.get(tileKey(wrapTileX(tileX), tileZ))
    return mask
      ? (filterGrassData(data, (x, z) =>
          clearedCellAt(mask, tileX, tileZ, x, z)
        ) ?? data)
      : data
  }

  applyLandscapingMask(tileX: number, tileZ: number, mask: Uint8Array) {
    const key = tileKey(wrapTileX(tileX), tileZ)
    const previous = this.landscapingMasks.get(key)
    if (
      previous?.length === mask.length &&
      mask.every((byte, i) => byte === previous[i])
    )
      return
    this.landscapingMasks.set(key, mask)
    for (const [key, data] of this.cache) {
      const [tx, tz] = key.split(',').map(Number)
      if (wrapTileX(tx) !== wrapTileX(tileX) || tz !== tileZ) continue
      const filtered = this.filterLandscaping(tx, tz, data)
      if (filtered === data) continue
      this.cache.set(key, filtered)
      for (const cb of this.tileUpdateListeners) cb(tx, tz)
    }
  }

  /** Invalidate cache for a tile. */
  invalidateLandscaping(tileX: number, tileZ: number): void {
    this.landscapingMasks.delete(tileKey(wrapTileX(tileX), tileZ))
    for (const key of [
      ...this.cache.keys(),
      ...this.missingTiles,
      ...this.inflight.keys(),
    ]) {
      const [tx, tz] = key.split(',').map(Number)
      if (wrapTileX(tx) === wrapTileX(tileX) && tz === tileZ) {
        if (this.inflight.has(key)) this.restarting.add(key)
        this.invalidate(tx, tz)
      }
    }
  }

  applySnapshot(
    tileX: number,
    tileZ: number,
    bytes: number[] | Uint8Array | null
  ): void {
    const heightmap = this.heightManager.getHeightmap(tileX, tileZ)
    if (!heightmap) throw new Error('Terrain height must arrive before grass')
    const density =
      bytes === null ? null : readGrassDensity(new Uint8Array(bytes).buffer)
    const keys = new Set([tileKey(tileX, tileZ)])
    for (const key of [...this.cache.keys(), ...this.inflight.keys()]) {
      const [x, z] = key.split(',').map(Number)
      if (wrapTileX(x) === wrapTileX(tileX) && z === tileZ) keys.add(key)
    }
    for (const key of keys) {
      const [x, z] = key.split(',').map(Number)
      this.invalidate(x, z)
      if (density) {
        void this.startLoad(x, z, density)
      } else {
        this.missingTiles.add(key)
        for (const cb of this.tileUpdateListeners) cb(x, z)
      }
    }
  }

  invalidate(tileX: number, tileZ: number): void {
    const key = tileKey(tileX, tileZ)
    this.inflight.delete(key)
    this.cache.delete(key)
    this.missingTiles.delete(key)
  }

  async refreshTiles(
    tiles: readonly (readonly [number, number])[]
  ): Promise<void> {
    const unique = new Map<string, readonly [number, number]>()
    for (const tile of tiles) {
      unique.set(tileKey(tile[0], tile[1]), tile)
    }

    await Promise.all(
      Array.from(unique.values(), ([tileX, tileZ]) => {
        this.invalidate(tileX, tileZ)
        return this.loadGrassData(tileX, tileZ).finally(() => {
          for (const cb of this.tileUpdateListeners) cb(tileX, tileZ)
        })
      })
    )
  }

  /** Clear all caches so every tile is re-fetched from the server. */
  invalidateAll(): void {
    this.generation++
    this.cache.clear()
    this.originalGrass.clear()
    this.missingTiles.clear()
    this.inflight.clear()
    this.restarting.clear()
    this.landscapingMasks.clear()
  }

  dispose() {
    this.invalidateAll()
    this.decoder.dispose()
  }

  /** Evict cached data for tiles not in the given set. */
  evictExcept(keepKeys: Set<string>): void {
    for (const key of this.inflight.keys()) {
      if (!keepKeys.has(key)) this.inflight.delete(key)
    }
    for (const key of this.restarting) {
      if (!keepKeys.has(key)) this.restarting.delete(key)
    }
    for (const key of this.cache.keys()) {
      if (!keepKeys.has(key)) {
        this.cache.delete(key)
        this.originalGrass.delete(key)
      }
    }
  }
}

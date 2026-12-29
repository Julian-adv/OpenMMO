import { afterEach, describe, expect, it, vi } from 'vitest'
import { RegionImageCache } from './regionImageCache'
import { REGION_CELLS, TILE_DIM, regionKey } from './terrain-constants'
import {
  WORLD_WIDTH_X,
  WORLD_REGIONS_X,
  WORLD_MIN_REGION_Z,
  WORLD_MAX_REGION_Z,
  wrapRegionX,
} from './world-wrap'
import { planWorldMapTiles, WorldMapTileLoader } from './worldMapTiles'

const center = (REGION_CELLS - TILE_DIM) / 2
const view = {
  camX: center,
  camZ: center,
  width: 1024,
  height: 1024,
  zoomSpan: 4,
}

describe('world map viewport', () => {
  it('chooses the smallest sufficient baked size at each zoom and pixel ratio', () => {
    for (const [zoomSpan, dpr, sourceSize] of [
      [32, 1, 128],
      [8, 1, 128],
      [8, 1.5, 256],
      [4, 1, 256],
      [3, 1, 512],
      [2, 2, 1024],
      [1, 2, 1024],
    ]) {
      expect(planWorldMapTiles({ ...view, zoomSpan }, dpr).sourceSize).toBe(
        sourceSize
      )
    }
  })

  it('excludes the corners outside a rotated view and orders by distance', () => {
    const { tiles } = planWorldMapTiles({ ...view, zoomSpan: 1 }, 1)
    expect(tiles[0]).toMatchObject({ rx: 0, rz: 0 })
    expect(tiles.map((t) => [t.rx, t.rz])).toEqual(
      expect.arrayContaining([
        [0, -1],
        [-1, 0],
        [1, 0],
        [0, 1],
      ])
    )
    expect(tiles).toHaveLength(5)
    const wide = planWorldMapTiles({ ...view, width: 2048, zoomSpan: 1 }, 1)
    expect(wide.tiles).toContainEqual(expect.objectContaining({ rx: 1, rz: 1 }))
    expect(wide.tiles).not.toContainEqual(
      expect.objectContaining({ rx: 1, rz: -1 })
    )
    const distances = wide.tiles.map((t) => t.distanceSq)
    expect(distances).toEqual([...distances].sort((a, b) => a - b))
  })

  it('groups wrapped copies and clamps the polar edges', () => {
    const { tiles } = planWorldMapTiles(
      { ...view, width: 2048, zoomSpan: 32 },
      1
    )
    expect(tiles.some((t) => t.copies.length > 1)).toBe(true)
    expect(new Set(tiles.map((t) => regionKey(t.rx, t.rz))).size).toBe(
      tiles.length
    )
    expect(
      tiles.every(
        ({ rx, rz }) =>
          rx === wrapRegionX(rx) &&
          rz >= WORLD_MIN_REGION_Z &&
          rz <= WORLD_MAX_REGION_Z
      )
    ).toBe(true)
    const beyond = planWorldMapTiles(
      { ...view, camZ: (WORLD_MAX_REGION_Z + 10) * REGION_CELLS },
      1
    )
    expect(beyond.tiles).toHaveLength(0)
  })
})

function setup() {
  const requests: {
    url: string
    signal: AbortSignal
    finish: (status?: number) => void
  }[] = []
  vi.stubGlobal(
    'fetch',
    (url: string, { signal }: { signal: AbortSignal }) =>
      new Promise<Response>((resolve) => {
        requests.push({
          url,
          signal,
          finish: (status = 200) => resolve(new Response(url, { status })),
        })
      })
  )
  vi.stubGlobal('createImageBitmap', async (blob: Blob) => ({
    url: await blob.text(),
    close: vi.fn(),
  }))
  const cache = new RegionImageCache()
  const loader = new WorldMapTileLoader(cache)
  const paint = vi.fn()
  const plan = planWorldMapTiles(view, 1)
  return { requests, loader, paint, plan, cache }
}

afterEach(() => vi.unstubAllGlobals())

describe('world map downloads', () => {
  it('starts at the center, limits concurrency and paints without waiting for a slow tile', async () => {
    const { requests, loader, paint, plan } = setup()
    loader.update(plan, 0, paint)
    expect(requests).toHaveLength(6)
    expect(requests[0].url).toMatch(/\/minimap\/0\/0\?v=\d+-0&size=256$/)
    requests[2].finish()
    await vi.waitFor(() => expect(paint).toHaveBeenCalledTimes(1))
    expect(paint.mock.calls[0][0]).toEqual(plan.tiles[2])
    expect(requests).toHaveLength(7)
    requests[3].finish(404)
    await vi.waitFor(() => expect(requests).toHaveLength(8))
    expect(paint).toHaveBeenCalledTimes(1)
    loader.clear()
    expect(requests.filter((r) => r.signal.aborted)).toHaveLength(6)
  })

  it('retains overlapping requests, redirects wrapped results and discards obsolete work', async () => {
    const { requests, loader, paint, plan } = setup()
    loader.update(plan, 0, paint)
    const next = vi.fn()
    loader.update(
      planWorldMapTiles({ ...view, camX: view.camX + WORLD_WIDTH_X }, 1),
      0,
      next
    )
    expect(requests).toHaveLength(6)
    requests[0].finish()
    await vi.waitFor(() => expect(next).toHaveBeenCalledTimes(1))
    expect(next.mock.calls[0][0].copies).toEqual([WORLD_REGIONS_X])
    const far = planWorldMapTiles(
      { ...view, camZ: view.camZ + 10 * REGION_CELLS },
      1
    )
    loader.update(far, 0, next)
    expect(requests[1].signal.aborted).toBe(true)
    expect(requests[7].url).toContain('/minimap/0/10?')
    requests[1].finish()
    requests[7].finish()
    await vi.waitFor(() => expect(next).toHaveBeenCalledTimes(2))
    expect(next.mock.calls[1][0].rz).toBe(10)
    expect(paint).not.toHaveBeenCalled()
    loader.clear()
  })

  it('keeps central tiles when the cache shrinks and releases evicted bitmaps', async () => {
    const { requests, loader, paint, plan, cache } = setup()
    const pair = { ...plan, tiles: plan.tiles.slice(0, 2) }
    loader.update(pair, 0, paint)
    for (const request of requests) request.finish()
    await vi.waitFor(() => expect(paint).toHaveBeenCalledTimes(2))
    const images = new Map(
      paint.mock.calls.map(([tile, image]) => [tile, image])
    )
    loader.update(pair, 0, paint)
    cache.limit = 1
    expect(images.get(pair.tiles[1]).close).toHaveBeenCalledOnce()
    expect(images.get(pair.tiles[0]).close).not.toHaveBeenCalled()
    cache.flush()
    expect(images.get(pair.tiles[0]).close).toHaveBeenCalledOnce()
  })

  it('cancels obsolete zoom levels, previews coarse tiles and reuses sharper cached tiles', async () => {
    const { requests, loader, paint, plan } = setup()
    const tile = { ...plan, tiles: plan.tiles.slice(0, 1) }
    const sharp = { ...tile, sourceSize: 512 }
    loader.update(tile, 0, paint)
    requests[0].finish()
    await vi.waitFor(() => expect(paint).toHaveBeenCalledTimes(1))
    paint.mockClear()
    loader.update(sharp, 0, paint)
    expect(paint).toHaveBeenCalledWith(
      tile.tiles[0],
      expect.objectContaining({ url: requests[0].url })
    )
    expect(requests[1].url).toContain('size=512')
    loader.update(tile, 0, paint)
    expect(requests[1].signal.aborted).toBe(true)
    loader.update(sharp, 0, paint)
    paint.mockClear()
    requests[1].finish()
    requests[2].finish()
    await vi.waitFor(() => expect(paint).toHaveBeenCalledOnce())
    expect(paint.mock.calls[0][1].url).toBe(requests[2].url)
    paint.mockClear()
    loader.update({ ...tile, sourceSize: 128 }, 0, paint)
    expect(requests).toHaveLength(3)
    expect(paint.mock.calls[0][1].url).toBe(requests[0].url)
    paint.mockClear()
    loader.update(tile, 1, paint)
    expect(requests[3].url).toMatch(/v=\d+-1&/)
    expect(paint).not.toHaveBeenCalled()
    loader.clear()
  })
})

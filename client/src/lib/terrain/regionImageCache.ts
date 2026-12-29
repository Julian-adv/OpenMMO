import {
  MINIMAP_SOURCE_SIZES,
  regionMinimapServerUrl,
} from './regionMinimapGenerator'
import { regionKey } from './terrain-constants'
import { wrapRegionX } from './world-wrap'

const ERROR_RETRY_MS = 10_000
const ERROR_RETRY_MAX_MS = 300_000

type RegionImage = HTMLImageElement | ImageBitmap

function releaseImage(image: RegionImage) {
  if ('close' in image) image.close()
}

async function loadImage(
  url: string,
  signal?: AbortSignal
): Promise<RegionImage> {
  if (!signal) {
    return new Promise((resolve, reject) => {
      const image = new Image()
      image.onload = () => resolve(image)
      image.onerror = reject
      image.src = url
    })
  }
  const response = await fetch(url, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(15_000)]),
  })
  if (!response.ok) throw new Error(String(response.status))
  const blob = await response.blob()
  signal.throwIfAborted()
  return createImageBitmap(blob)
}

export class RegionImageCache {
  private images = new Map<string, RegionImage>()
  private pending = new Map<
    string,
    { promise: Promise<RegionImage | null>; signal?: AbortSignal }
  >()
  private failed = new Map<string, { retryAt: number; backoff: number }>()
  private version: number | null = null
  private maxImages = Infinity

  get limit(): number {
    return this.maxImages
  }

  set limit(value: number) {
    this.maxImages = value
    this.trim()
  }

  private touch(key: string) {
    const image = this.images.get(key)
    if (image) {
      this.images.delete(key)
      this.images.set(key, image)
    }
    return image
  }

  bestCached(rx: number, rz: number, version: number, sourceSize: number) {
    if (version !== this.version) return
    const region = regionKey(wrapRegionX(rx), rz)
    let best
    for (const size of MINIMAP_SOURCE_SIZES) {
      const key = region + '@' + size
      if (!this.images.has(key)) continue
      best = { key, size }
      if (size >= sourceSize) break
    }
    if (best) return { image: this.touch(best.key)!, size: best.size }
  }

  load(
    rx: number,
    rz: number,
    version: number,
    sourceSize = 1024,
    signal?: AbortSignal
  ): Promise<RegionImage | null> {
    if (version !== this.version) {
      this.flush()
      this.version = version
    }
    const wrx = wrapRegionX(rx)
    const key = regionKey(wrx, rz) + '@' + sourceSize
    const cached = this.touch(key)
    if (cached) return Promise.resolve(cached)
    const failure = this.failed.get(key)
    if (failure && Date.now() < failure.retryAt) return Promise.resolve(null)
    const inFlight = this.pending.get(key)
    if (inFlight && !inFlight.signal?.aborted) return inFlight.promise

    const promise = loadImage(
      regionMinimapServerUrl(wrx, rz, version, sourceSize),
      signal
    )
      .then((image) => {
        if (this.pending.get(key)?.promise !== promise || signal?.aborted) {
          releaseImage(image)
          return null
        }
        this.images.set(key, image)
        this.failed.delete(key)
        this.trim()
        return image
      })
      .catch(() => {
        if (this.pending.get(key)?.promise === promise && !signal?.aborted) {
          const backoff = failure
            ? Math.min(failure.backoff * 2, ERROR_RETRY_MAX_MS)
            : ERROR_RETRY_MS
          this.failed.set(key, { retryAt: Date.now() + backoff, backoff })
        }
        return null
      })
      .finally(() => {
        if (this.pending.get(key)?.promise === promise) this.pending.delete(key)
      })
    this.pending.set(key, { promise, signal })
    return promise
  }

  flush() {
    for (const image of this.images.values()) releaseImage(image)
    this.images.clear()
    this.pending.clear()
    this.failed.clear()
    this.version = null
  }

  private trim() {
    for (const [key, image] of this.images) {
      if (this.images.size <= this.maxImages) break
      this.images.delete(key)
      releaseImage(image)
    }
  }
}

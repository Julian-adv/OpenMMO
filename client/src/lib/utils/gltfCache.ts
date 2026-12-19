import { GLTFLoader, type GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js'
import { KTX2Loader } from 'three/examples/jsm/loaders/KTX2Loader.js'
import type { WebGPURenderer } from 'three/webgpu'
import * as THREE from 'three'
import { FileLoader, LoadingManager, LoaderUtils } from 'three'
import basisTranscoder from 'three/examples/jsm/libs/basis/basis_transcoder.js?url'
import basisWasm from 'three/examples/jsm/libs/basis/basis_transcoder.wasm?url'
import {
  getMaxTextureSize,
  hasMemoryHeadroom,
} from '../stores/graphicsSettings'
import { evictWarmupKey } from './pipelineWarmup'
import { yieldForModel } from './frameYield'

const transcoderManager = new LoadingManager().setURLModifier((url) =>
  url.endsWith('basis_transcoder.js')
    ? basisTranscoder
    : url.endsWith('basis_transcoder.wasm')
      ? basisWasm
      : url
)
const ktx2Loader = new KTX2Loader(transcoderManager).setWorkerLimit(2)
let textureSupport: Promise<void> | undefined
// Share downloads across character selection and game canvases.
const cache = new Map<string, GLTF>()
const inflight = new Map<string, Promise<GLTF>>()
const inflightRestores = new Map<string, Promise<void>>()
const pinned = new Set<string>()
const leases = new Map<string, number>()
const evictTimers = new Map<string, ReturnType<typeof setTimeout>>()
const sourceOrigin = new WeakMap<
  THREE.Texture['source'],
  { url: string; index: number }
>()
const closedSources = new WeakSet<THREE.Texture['source']>()
const restoredPreviewSources = new Set<THREE.Texture['source']>()
let activePreviewRenderers = 0
const loader = createGLTFLoader()
const fileLoader = new FileLoader().setResponseType('arraybuffer')

export const GLB_EVICT_DELAY_MS = 120_000
export const GLB_ROOMY_EVICT_DELAY_MS = 900_000

// Rebuilding an evicted model costs a fetch, parse, upload and pipeline warmup.
export function glbEvictDelay(): number {
  return hasMemoryHeadroom() ? GLB_ROOMY_EVICT_DELAY_MS : GLB_EVICT_DELAY_MS
}

export const glbWarmupKey = (url: string) => `glb:${url}`

export function createGLTFLoader(): GLTFLoader {
  return new GLTFLoader()
    .setMeshoptDecoder(MeshoptDecoder)
    .setKTX2Loader(ktx2Loader)
}

export function configureGLTFRenderer(renderer: WebGPURenderer): void {
  if (textureSupport) return
  if (typeof Worker !== 'undefined' && MeshoptDecoder.supported) {
    try {
      MeshoptDecoder.useWorkers(1)
    } catch {
      // Blob workers may be blocked by browser policy.
    }
  }
  textureSupport = renderer.init().then(() => {
    ktx2Loader.detectSupport(renderer)
  })
  void textureSupport.catch(() => {
    textureSupport = undefined
  })
}

function closeImageData(source: THREE.Texture['source']): void {
  const image = source.data as {
    width?: number
    height?: number
    close?: () => void
  } | null
  if (image && typeof image.close === 'function') {
    const width = image.width ?? 0
    const height = image.height ?? 0
    image.close()
    // Keep a lightweight size stub: Three's Source.getSize() reads data.width/height
    // whenever data !== null, while closedSources tracks whether pixels were freed.
    source.data = { width, height }
    closedSources.add(source)
  }
}

/** Tracks secondary preview WebGPURenderers so ImageBitmaps stay open while a
 *  preview is active and any re-decoded bitmaps close once the preview closes. */
export function registerPreviewRenderer(): () => void {
  activePreviewRenderers++
  let released = false
  return () => {
    if (released) return
    released = true
    activePreviewRenderers = Math.max(0, activePreviewRenderers - 1)
    if (activePreviewRenderers === 0 && !hasMemoryHeadroom()) {
      for (const source of restoredPreviewSources) closeImageData(source)
      restoredPreviewSources.clear()
    }
  }
}

function cancelEviction(url: string): void {
  const timer = evictTimers.get(url)
  if (timer !== undefined) {
    clearTimeout(timer)
    evictTimers.delete(url)
  }
}

function collectObjectResources(roots: Iterable<THREE.Object3D | undefined>) {
  const geometries = new Set<THREE.BufferGeometry>()
  const materials = new Set<THREE.Material>()
  const textures = new Set<THREE.Texture>()

  for (const root of roots) {
    root?.traverse((node) => {
      const geo = (node as { geometry?: unknown }).geometry
      if (geo instanceof THREE.BufferGeometry) geometries.add(geo)
      const mat = (node as { material?: unknown }).material
      if (!mat) return
      for (const m of Array.isArray(mat) ? mat : [mat]) {
        if (!(m instanceof THREE.Material) || materials.has(m)) continue
        materials.add(m)
        for (const [key, value] of Object.entries(m)) {
          if (
            value instanceof THREE.Texture &&
            key !== 'envMap' &&
            !value.isRenderTargetTexture
          )
            textures.add(value)
        }
      }
    })
  }

  return { geometries, materials, textures }
}

function collectGLTFResources(gltf: GLTF) {
  return collectObjectResources(
    gltf.scenes?.length ? gltf.scenes : [gltf.scene]
  )
}

function groupBitmapSourcesFromTextures(textures: Iterable<THREE.Texture>) {
  const bySource = new Map<THREE.Texture['source'], THREE.Texture[]>()
  for (const tex of textures) {
    if (
      (tex as THREE.CompressedTexture).isCompressedTexture ||
      (tex as THREE.DataTexture).isDataTexture
    )
      continue
    const list = bySource.get(tex.source)
    if (list) list.push(tex)
    else bySource.set(tex.source, [tex])
  }
  return bySource
}

function groupBitmapSources(gltf: GLTF) {
  return groupBitmapSourcesFromTextures(collectGLTFResources(gltf).textures)
}

/** Disposes geometries, materials, and owned textures of a cached GLTF. */
export function disposeGLTFResources(gltf: GLTF): void {
  const { geometries, materials, textures } = collectGLTFResources(gltf)
  for (const geometry of geometries) geometry.dispose()
  const seen = new Set<THREE.Texture['source']>()
  for (const texture of textures) {
    texture.onUpdate = null
    texture.dispose()
    if (!seen.has(texture.source)) {
      seen.add(texture.source)
      restoredPreviewSources.delete(texture.source)
      closeImageData(texture.source)
    }
  }
  for (const material of materials) material.dispose()
}

function scheduleEviction(url: string, delayMs = glbEvictDelay()): void {
  if (pinned.has(url) || (leases.get(url) ?? 0) > 0 || evictTimers.has(url))
    return
  const timer = setTimeout(() => {
    evictTimers.delete(url)
    if (pinned.has(url) || (leases.get(url) ?? 0) > 0 || inflight.has(url))
      return
    const gltf = cache.get(url)
    leases.delete(url)
    if (!gltf) return
    cache.delete(url)
    disposeGLTFResources(gltf)
    evictWarmupKey(glbWarmupKey(url))
  }, delayMs)
  evictTimers.set(url, timer)
}

/** Acquires a ref-counted lease on `url` and returns an idempotent release fn.
 *  Pair with `loadGLB(url, { leased: true })` so unused entries dispose after idle. */
export function retainGLB(
  url: string,
  evictDelayMs = glbEvictDelay()
): () => void {
  cancelEviction(url)
  leases.set(url, (leases.get(url) ?? 0) + 1)
  let released = false
  return () => {
    if (released) return
    released = true
    const next = (leases.get(url) ?? 1) - 1
    if (next > 0) {
      leases.set(url, next)
    } else {
      leases.delete(url)
      scheduleEviction(url, evictDelayMs)
    }
  }
}

/** Drops a parsed GLB so its next load downloads and parses again; the caller disposes what it held. */
export function evictGLB(url: string): void {
  cancelEviction(url)
  pinned.delete(url)
  leases.delete(url)
  cache.delete(url)
  evictWarmupKey(glbWarmupKey(url))
}

/** Drops the parser and its raw GLB chunks while keeping `associations`. */
export function releaseGLTFParser(gltf: GLTF): void {
  if (!gltf.parser) return
  gltf.parser = {
    associations: gltf.parser.associations,
  } as GLTF['parser']
}

type ResizableImage = ImageBitmapSource & {
  width?: number
  height?: number
  naturalWidth?: number
  naturalHeight?: number
  close?: () => void
}

/** A copy of `img` no larger than `maxSize`, or null when it already fits. */
async function resizedBitmap(
  img: ResizableImage | null | undefined,
  maxSize: number
): Promise<ImageBitmap | null> {
  if (!img || typeof img !== 'object') return null
  if (maxSize <= 0 || typeof createImageBitmap !== 'function') return null
  const width = img.naturalWidth || img.width || 0
  const height = img.naturalHeight || img.height || 0
  const largest = Math.max(width, height)
  if (!width || !height || largest <= maxSize) return null
  const scale = maxSize / largest
  try {
    return await createImageBitmap(img, {
      resizeWidth: Math.max(1, Math.round(width * scale)),
      resizeHeight: Math.max(1, Math.round(height * scale)),
      resizeQuality: 'medium',
      colorSpaceConversion: 'none',
      premultiplyAlpha: 'none',
    })
  } catch {
    return null
  }
}

/** Downscales uncompressed textures in a parsed GLTF so max(w, h) <= maxSize. */
export async function downscaleGLTFTextures(
  gltf: GLTF,
  maxSize: number,
  bySource = groupBitmapSources(gltf)
): Promise<void> {
  await Promise.all(
    [...bySource].map(async ([source, textures]) => {
      const img = source.data as ResizableImage | null | undefined
      const resized = await resizedBitmap(img, maxSize)
      if (!resized) return
      source.data = resized
      source.needsUpdate = true
      if (typeof img?.close === 'function') img.close()
      for (const tex of textures) tex.needsUpdate = true
    })
  )
}

/** The bitmap of a texture the main renderer has not taken yet. */
export function unsentBitmap(texture: THREE.Texture): ImageBitmap | null {
  const image = texture.source.data as ResizableImage | null
  return activePreviewRenderers === 0 &&
    !restoredPreviewSources.has(texture.source) &&
    typeof image?.close === 'function'
    ? (image as ImageBitmap)
    : null
}

/** Keeps an unsent bitmap no larger than `maxSize`, so a later upload stays
 *  small for a texture that is otherwise only drawn from a copy. */
export async function shrinkUnsentBitmap(
  texture: THREE.Texture,
  maxSize: number
): Promise<void> {
  const image = unsentBitmap(texture)
  const resized = await resizedBitmap(image, maxSize)
  if (!resized) return
  if (unsentBitmap(texture) !== image) return resized.close()
  texture.source.data = resized
  image!.close()
}

/** Closes each ImageBitmap once every Texture sharing its Source has uploaded
 *  to the main renderer, while recording source origin so secondary preview
 *  renderers can restore closed bitmaps on demand. */
export function attachReleaseAfterUpload(
  gltf: GLTF,
  url: string,
  bySource = groupBitmapSources(gltf)
): void {
  let index = 0
  for (const [source, textures] of bySource) {
    const idx = index++
    const image = source.data as { close?: () => void } | null | undefined
    if (!image || typeof image.close !== 'function') continue
    sourceOrigin.set(source, { url, index: idx })
    const pending = new Set(textures)
    for (const tex of textures) {
      const prev = tex.onUpdate
      tex.onUpdate = (uploaded) => {
        prev?.(uploaded)
        if (activePreviewRenderers > 0) return
        pending.delete(tex)
        tex.onUpdate = prev ?? null
        if (pending.size === 0) {
          // Defer until Textures.updateTexture finishes post-onUpdate bookkeeping.
          queueMicrotask(() => {
            if (activePreviewRenderers === 0) closeImageData(source)
          })
        }
      }
    }
  }
}

async function fetchAndParseGLB(url: string, stagger = false) {
  const [data] = await Promise.all([fileLoader.loadAsync(url), textureSupport])
  if (stagger) await yieldForModel()
  const gltf = await loader.parseAsync(data, LoaderUtils.extractUrlBase(url))
  releaseGLTFParser(gltf)
  const bySource = groupBitmapSources(gltf)
  const maxTexSize = getMaxTextureSize()
  if (maxTexSize !== null) {
    await downscaleGLTFTextures(gltf, maxTexSize, bySource)
  }
  return { gltf, bySource }
}

async function restoreUrl(
  url: string,
  needed: Map<number, THREE.Texture['source']>,
  fetchGLB: (url: string) => Promise<GLTF>
): Promise<void> {
  let fresh: GLTF
  try {
    fresh = await fetchGLB(url)
  } catch {
    return
  }
  const freshResources = collectGLTFResources(fresh)
  if (activePreviewRenderers > 0) {
    const freshSources = [
      ...groupBitmapSourcesFromTextures(freshResources.textures).keys(),
    ]
    for (const [idx, targetSource] of needed) {
      const freshSource = freshSources[idx]
      if (!freshSource?.data || !closedSources.has(targetSource)) continue
      targetSource.data = freshSource.data
      freshSource.data = null
      closedSources.delete(targetSource)
      restoredPreviewSources.add(targetSource)
    }
  }
  disposeGLTFResources(fresh)
}

/** Re-decodes any closed ImageBitmaps on `root` so a secondary preview
 *  WebGPURenderer can upload textures already released by the main renderer. */
export async function restoreClosedGLBTextures(
  root: THREE.Object3D,
  fetchGLB?: (url: string) => Promise<GLTF>
): Promise<void> {
  if (activePreviewRenderers === 0) return

  const missingByUrl = new Map<string, Map<number, THREE.Texture['source']>>()
  for (const tex of collectObjectResources([root]).textures) {
    if (!closedSources.has(tex.source)) continue
    const origin = sourceOrigin.get(tex.source)
    if (!origin) continue
    let byIdx = missingByUrl.get(origin.url)
    if (!byIdx) {
      byIdx = new Map()
      missingByUrl.set(origin.url, byIdx)
    }
    byIdx.set(origin.index, tex.source)
  }

  if (missingByUrl.size === 0) return

  const fetcher =
    fetchGLB ?? (async (u: string) => (await fetchAndParseGLB(u)).gltf)
  await Promise.all(
    [...missingByUrl].map(([url, needed]) => {
      if (!fetchGLB) {
        const existing = inflightRestores.get(url)
        if (existing) return existing
        const p = restoreUrl(url, needed, fetcher).finally(() => {
          inflightRestores.delete(url)
        })
        inflightRestores.set(url, p)
        return p
      }
      return restoreUrl(url, needed, fetcher)
    })
  )
}

/** Test-only helper to seed the cache without fetching over HTTP. */
export function _seedGLBCacheForTest(
  url: string,
  gltf: GLTF,
  options?: { leased?: boolean }
): void {
  if (!options?.leased) {
    pinned.add(url)
    cancelEviction(url)
  }
  cache.set(url, gltf)
}

export function _hasCachedGLBForTest(url: string): boolean {
  return cache.has(url)
}

export function loadGLB(
  url: string,
  options?: { leased?: boolean }
): Promise<GLTF> {
  if (!options?.leased) {
    pinned.add(url)
    cancelEviction(url)
  }

  const cached = cache.get(url)
  if (cached) return Promise.resolve(cached)

  const existing = inflight.get(url)
  if (existing) return existing

  // Only the parse needs KTX2 support; download alongside GPU init.
  const promise = fetchAndParseGLB(url, options?.leased)
    .then(async ({ gltf, bySource }) => {
      attachReleaseAfterUpload(gltf, url, bySource)
      // Dynamic: metal-reflection pulls three/webgpu, which stays out of the login bundle.
      const { applyMetalReflections } =
        await import('../effects/metal-reflection')
      applyMetalReflections(gltf.scene)
      cache.set(url, gltf)
      inflight.delete(url)
      if (!pinned.has(url) && (leases.get(url) ?? 0) === 0) {
        scheduleEviction(url)
      }
      return gltf
    })
    .catch((err) => {
      inflight.delete(url)
      throw err
    })
  inflight.set(url, promise)
  return promise
}

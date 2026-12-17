import { GLTFLoader, type GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js'
import { KTX2Loader } from 'three/examples/jsm/loaders/KTX2Loader.js'
import type { WebGPURenderer } from 'three/webgpu'
import * as THREE from 'three'
import { FileLoader, LoadingManager, LoaderUtils } from 'three'
import basisTranscoder from 'three/examples/jsm/libs/basis/basis_transcoder.js?url'
import basisWasm from 'three/examples/jsm/libs/basis/basis_transcoder.wasm?url'
import { getMaxTextureSize } from '../stores/graphicsSettings'
import { evictWarmupKey } from './pipelineWarmup'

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
const pinned = new Set<string>()
const leases = new Map<string, number>()
const evictTimers = new Map<string, ReturnType<typeof setTimeout>>()
const loader = createGLTFLoader()
const fileLoader = new FileLoader().setResponseType('arraybuffer')

export const GLB_EVICT_DELAY_MS = 120_000
export const glbWarmupKey = (url: string) => `glb:${url}`

export function createGLTFLoader(): GLTFLoader {
  return new GLTFLoader()
    .setMeshoptDecoder(MeshoptDecoder)
    .setKTX2Loader(ktx2Loader)
}

export function configureGLTFRenderer(renderer: WebGPURenderer): void {
  if (textureSupport) return
  textureSupport = renderer.init().then(() => {
    ktx2Loader.detectSupport(renderer)
  })
  void textureSupport.catch(() => {
    textureSupport = undefined
  })
}

function cancelEviction(url: string): void {
  const timer = evictTimers.get(url)
  if (timer !== undefined) {
    clearTimeout(timer)
    evictTimers.delete(url)
  }
}

function collectGLTFResources(gltf: GLTF) {
  const geometries = new Set<THREE.BufferGeometry>()
  const materials = new Set<THREE.Material>()
  const textures = new Set<THREE.Texture>()
  const roots = gltf.scenes?.length ? gltf.scenes : [gltf.scene]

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

/** Disposes geometries, materials, and owned textures of a cached GLTF. */
export function disposeGLTFResources(gltf: GLTF): void {
  const { geometries, materials, textures } = collectGLTFResources(gltf)
  for (const geometry of geometries) geometry.dispose()
  const closedImages = new Set<unknown>()
  for (const texture of textures) {
    texture.dispose()
    const image = texture.image as { close?: () => void } | null
    if (
      image &&
      typeof image.close === 'function' &&
      !closedImages.has(image)
    ) {
      closedImages.add(image)
      image.close()
    }
  }
  for (const material of materials) material.dispose()
}

function scheduleEviction(url: string, delayMs = GLB_EVICT_DELAY_MS): void {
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
  evictDelayMs = GLB_EVICT_DELAY_MS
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

/** Downscales uncompressed textures in a parsed GLTF so max(w, h) <= maxSize. */
export async function downscaleGLTFTextures(
  gltf: GLTF,
  maxSize: number
): Promise<void> {
  if (maxSize <= 0 || typeof createImageBitmap !== 'function') return

  const bySource = new Map<THREE.Texture['source'], THREE.Texture[]>()
  for (const tex of collectGLTFResources(gltf).textures) {
    if (
      (tex as THREE.CompressedTexture).isCompressedTexture ||
      (tex as THREE.DataTexture).isDataTexture
    )
      continue
    const list = bySource.get(tex.source)
    if (list) list.push(tex)
    else bySource.set(tex.source, [tex])
  }

  await Promise.all(
    [...bySource].map(async ([source, textures]) => {
      const img = source.data as ResizableImage | null
      if (!img || typeof img !== 'object') return
      const width = img.naturalWidth || img.width || 0
      const height = img.naturalHeight || img.height || 0
      const largest = Math.max(width, height)
      if (!width || !height || largest <= maxSize) return

      const scale = maxSize / largest
      const resizeWidth = Math.max(1, Math.round(width * scale))
      const resizeHeight = Math.max(1, Math.round(height * scale))
      try {
        const resized = await createImageBitmap(img, {
          resizeWidth,
          resizeHeight,
          resizeQuality: 'medium',
          colorSpaceConversion: 'none',
          premultiplyAlpha: 'none',
        })
        source.data = resized
        source.needsUpdate = true
        if (typeof img.close === 'function') img.close()
        for (const tex of textures) tex.needsUpdate = true
      } catch {
        // Keep original image if the source cannot be resized as an ImageBitmap.
      }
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
  const promise = Promise.all([fileLoader.loadAsync(url), textureSupport])
    .then(([data]) => loader.parseAsync(data, LoaderUtils.extractUrlBase(url)))
    .then(async (gltf) => {
      releaseGLTFParser(gltf)
      const maxTexSize = getMaxTextureSize()
      if (maxTexSize !== null) await downscaleGLTFTextures(gltf, maxTexSize)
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

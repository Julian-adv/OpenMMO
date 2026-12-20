import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  _hasCachedGLBForTest,
  _seedGLBCacheForTest,
  attachReleaseAfterUpload,
  disposeGLTFResources,
  downscaleGLTFTextures,
  evictGLB,
  registerPreviewRenderer,
  releaseGLTFParser,
  restoreClosedGLBTextures,
  retainGLB,
} from './gltfCache'
import { graphicsQuality } from '../stores/graphicsSettings'

function fakeBitmap(width: number, height: number) {
  return { width, height, close: vi.fn() }
}

function makeFakeGLTF(
  image: ReturnType<typeof fakeBitmap> = fakeBitmap(512, 512)
) {
  const geometry = new THREE.BoxGeometry(1, 1, 1)
  const texture = new THREE.Texture(image as unknown as TexImageSource)
  const material = new THREE.MeshStandardMaterial({ map: texture })
  const mesh = new THREE.Mesh(geometry, material)
  const scene = new THREE.Group()
  scene.add(mesh)
  return {
    gltf: { scene, scenes: [scene] } as unknown as GLTF,
    geometry,
    material,
    texture,
    image,
  }
}

describe('releaseGLTFParser', () => {
  it('replaces the parser to drop raw GLB chunks while keeping associations', () => {
    const mesh = new THREE.Mesh()
    const associations = new Map([[mesh, { meshes: 0, primitives: 0 }]])
    const originalParser = {
      associations,
      extensions: {
        KHR_binary_glTF: { body: new ArrayBuffer(1024), content: '{}' },
      },
      json: { buffers: [{ byteLength: 1024 }] },
    }
    const gltf = { parser: originalParser } as unknown as GLTF

    releaseGLTFParser(gltf)

    expect(gltf.parser).not.toBe(originalParser)
    expect(gltf.parser.associations).toBe(associations)
    expect(gltf.parser.associations.get(mesh)).toEqual({
      meshes: 0,
      primitives: 0,
    })
    expect('extensions' in gltf.parser).toBe(false)
    expect('json' in gltf.parser).toBe(false)
  })

  it('is a no-op when parser is missing', () => {
    expect(() => releaseGLTFParser({} as GLTF)).not.toThrow()
  })
})

describe('downscaleGLTFTextures', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('downscales oversized textures once per shared source and closes old bitmaps', async () => {
    const createBitmap = vi.fn(
      async (
        _src: unknown,
        opts?: { resizeWidth?: number; resizeHeight?: number }
      ) => fakeBitmap(opts?.resizeWidth ?? 0, opts?.resizeHeight ?? 0)
    )
    vi.stubGlobal('createImageBitmap', createBitmap)

    const bigImage = fakeBitmap(2048, 1024)
    const smallImage = fakeBitmap(256, 256)
    const sharedSource = new THREE.Source(bigImage)
    const roughnessTex = new THREE.Texture()
    roughnessTex.source = sharedSource
    const metalnessTex = new THREE.Texture()
    metalnessTex.source = sharedSource
    const smallTex = new THREE.Texture(smallImage as unknown as TexImageSource)
    const dataTex = new THREE.DataTexture(new Uint8Array(16), 2, 2)

    const material = new THREE.MeshStandardMaterial({
      map: smallTex,
      roughnessMap: roughnessTex,
      metalnessMap: metalnessTex,
      aoMap: dataTex,
    })
    const scene = new THREE.Group()
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), material))
    const gltf = { scene, scenes: [scene] } as unknown as GLTF

    await downscaleGLTFTextures(gltf, 512)

    expect(createBitmap).toHaveBeenCalledTimes(1)
    expect(createBitmap).toHaveBeenCalledWith(bigImage, {
      resizeWidth: 512,
      resizeHeight: 256,
      resizeQuality: 'medium',
      colorSpaceConversion: 'none',
      premultiplyAlpha: 'none',
    })
    expect(bigImage.close).toHaveBeenCalledTimes(1)
    expect(smallImage.close).not.toHaveBeenCalled()
    expect((roughnessTex.image as { width: number }).width).toBe(512)
    expect((roughnessTex.image as { height: number }).height).toBe(256)
    expect(metalnessTex.image).toBe(roughnessTex.image)
    expect(smallTex.image).toBe(smallImage)
  })
})

describe('retainGLB ref-counted eviction', () => {
  afterEach(() => {
    vi.useRealTimers()
    evictGLB('/models/test-evict-a.glb')
    evictGLB('/models/test-evict-b.glb')
    evictGLB('/models/test-pinned.glb')
  })

  it('disposes and evicts a leased GLB after the grace delay once all leases release', () => {
    vi.useFakeTimers()
    const url = '/models/test-evict-a.glb'
    const { gltf, geometry, material, texture, image } = makeFakeGLTF()
    const geoDispose = vi.spyOn(geometry, 'dispose')
    const matDispose = vi.spyOn(material, 'dispose')
    const texDispose = vi.spyOn(texture, 'dispose')

    const release1 = retainGLB(url, 1000)
    const release2 = retainGLB(url, 1000)
    _seedGLBCacheForTest(url, gltf, { leased: true })

    release1()
    release1() // idempotent
    vi.advanceTimersByTime(2000)
    expect(_hasCachedGLBForTest(url)).toBe(true)
    expect(geoDispose).not.toHaveBeenCalled()

    release2()
    vi.advanceTimersByTime(999)
    expect(_hasCachedGLBForTest(url)).toBe(true)

    vi.advanceTimersByTime(1)
    expect(_hasCachedGLBForTest(url)).toBe(false)
    expect(geoDispose).toHaveBeenCalledTimes(1)
    expect(matDispose).toHaveBeenCalledTimes(1)
    expect(texDispose).toHaveBeenCalledTimes(1)
    expect(image.close).toHaveBeenCalledTimes(1)
  })

  it('cancels pending eviction if retained again during the grace window', () => {
    vi.useFakeTimers()
    const url = '/models/test-evict-b.glb'
    const { gltf, geometry } = makeFakeGLTF()
    const geoDispose = vi.spyOn(geometry, 'dispose')

    const release1 = retainGLB(url, 1000)
    _seedGLBCacheForTest(url, gltf, { leased: true })
    release1()

    vi.advanceTimersByTime(500)
    const release2 = retainGLB(url, 1000)
    vi.advanceTimersByTime(1000)
    expect(_hasCachedGLBForTest(url)).toBe(true)
    expect(geoDispose).not.toHaveBeenCalled()

    release2()
    vi.advanceTimersByTime(1000)
    expect(_hasCachedGLBForTest(url)).toBe(false)
    expect(geoDispose).toHaveBeenCalledTimes(1)
  })

  it('never evicts entries pinned by an unleased load', () => {
    vi.useFakeTimers()
    const url = '/models/test-pinned.glb'
    const { gltf, geometry } = makeFakeGLTF()
    const geoDispose = vi.spyOn(geometry, 'dispose')

    const release = retainGLB(url, 1000)
    _seedGLBCacheForTest(url, gltf, { leased: false })
    release()

    vi.advanceTimersByTime(5000)
    expect(_hasCachedGLBForTest(url)).toBe(true)
    expect(geoDispose).not.toHaveBeenCalled()
  })

  it('does not dispose shared envMap or render-target textures on eviction', () => {
    const { gltf, material, texture } = makeFakeGLTF()
    const sharedEnv = new THREE.Texture()
    ;(sharedEnv as { isRenderTargetTexture: boolean }).isRenderTargetTexture =
      true
    material.envMap = sharedEnv
    const rtTex = new THREE.Texture()
    ;(rtTex as { isRenderTargetTexture: boolean }).isRenderTargetTexture = true
    material.roughnessMap = rtTex

    const mapDispose = vi.spyOn(texture, 'dispose')
    const envDispose = vi.spyOn(sharedEnv, 'dispose')
    const rtDispose = vi.spyOn(rtTex, 'dispose')

    disposeGLTFResources(gltf)

    expect(mapDispose).toHaveBeenCalledTimes(1)
    expect(envDispose).not.toHaveBeenCalled()
    expect(rtDispose).not.toHaveBeenCalled()
  })
})

describe('ImageBitmap release after upload and preview restore', () => {
  const flushMicrotasks = () => Promise.resolve()

  it('closes a shared ImageBitmap after every texture using its source uploads, preserving dimensions', async () => {
    const img = fakeBitmap(1024, 512)
    const source = new THREE.Source(img)
    const roughTex = new THREE.Texture()
    roughTex.source = source
    const metalTex = new THREE.Texture()
    metalTex.source = source
    const material = new THREE.MeshStandardMaterial({
      roughnessMap: roughTex,
      metalnessMap: metalTex,
    })
    const scene = new THREE.Group()
    scene.add(new THREE.Mesh(new THREE.BoxGeometry(), material))
    const gltf = { scene, scenes: [scene] } as unknown as GLTF

    attachReleaseAfterUpload(gltf, '/models/shared-orm.glb')

    roughTex.onUpdate?.(roughTex)
    await flushMicrotasks()
    expect(img.close).not.toHaveBeenCalled()
    expect(source.data).toBe(img)

    metalTex.onUpdate?.(metalTex)
    // Still readable synchronously for Textures.updateTexture post-onUpdate info tracking.
    expect(source.data).toBe(img)
    await flushMicrotasks()
    expect(img.close).toHaveBeenCalledTimes(1)
    expect(source.data).toEqual({ width: 1024, height: 512 })
    expect(roughTex.width).toBe(1024)
    expect(roughTex.height).toBe(512)
  })

  it('defers closing while a preview renderer is active and restores closed textures for previews', async () => {
    graphicsQuality.set('low')
    const url = '/models/preview-char.glb'
    const originalImg = fakeBitmap(512, 512)
    const { gltf, texture } = makeFakeGLTF(originalImg)
    texture.needsUpdate = true
    const versionBefore = texture.version

    attachReleaseAfterUpload(gltf, url)
    texture.onUpdate?.(texture)
    await flushMicrotasks()
    expect(originalImg.close).toHaveBeenCalledTimes(1)
    expect(texture.source.data).toEqual({ width: 512, height: 512 })

    const releasePreview = registerPreviewRenderer()
    const freshImg = fakeBitmap(512, 512)
    const fresh = makeFakeGLTF(freshImg)
    const freshGeoDispose = vi.spyOn(fresh.geometry, 'dispose')
    const freshMatDispose = vi.spyOn(fresh.material, 'dispose')
    const fetchGLB = vi.fn(async () => fresh.gltf)

    await restoreClosedGLBTextures(gltf.scene, fetchGLB)

    expect(fetchGLB).toHaveBeenCalledWith(url)
    expect(texture.source.data).toBe(freshImg)
    expect(texture.version).toBe(versionBefore)
    expect(freshImg.close).not.toHaveBeenCalled()
    expect(freshGeoDispose).toHaveBeenCalledTimes(1)
    expect(freshMatDispose).toHaveBeenCalledTimes(1)

    releasePreview()
    expect(freshImg.close).toHaveBeenCalledTimes(1)
    expect(texture.source.data).toEqual({ width: 512, height: 512 })
    graphicsQuality.set('high')
  })

  it('keeps restored bitmaps for the next preview when memory is not constrained', async () => {
    graphicsQuality.set('high')
    const url = '/models/preview-roomy.glb'
    const { gltf, texture } = makeFakeGLTF(fakeBitmap(512, 512))
    attachReleaseAfterUpload(gltf, url)
    texture.onUpdate?.(texture)
    await flushMicrotasks()

    const freshImg = fakeBitmap(512, 512)
    const fetchGLB = vi.fn(async () => makeFakeGLTF(freshImg).gltf)
    registerPreviewRenderer()()
    const release = registerPreviewRenderer()
    await restoreClosedGLBTextures(gltf.scene, fetchGLB)
    release()
    expect(freshImg.close).not.toHaveBeenCalled()

    const again = registerPreviewRenderer()
    await restoreClosedGLBTextures(gltf.scene, fetchGLB)
    again()
    expect(fetchGLB).toHaveBeenCalledOnce()
  })

  it('closes fresh bitmaps if the preview closes while restore is in flight', async () => {
    const url = '/models/preview-closed-midflight.glb'
    const originalImg = fakeBitmap(512, 512)
    const { gltf, texture } = makeFakeGLTF(originalImg)
    attachReleaseAfterUpload(gltf, url)
    texture.onUpdate?.(texture)
    await flushMicrotasks()

    const releasePreview = registerPreviewRenderer()
    const freshImg = fakeBitmap(512, 512)
    const fresh = makeFakeGLTF(freshImg)
    let resolveFetch!: (g: GLTF) => void
    const fetchGLB = vi.fn(
      () => new Promise<GLTF>((resolve) => (resolveFetch = resolve))
    )

    const restoring = restoreClosedGLBTextures(gltf.scene, fetchGLB)
    releasePreview()
    resolveFetch(fresh.gltf)
    await restoring

    expect(texture.source.data).toEqual({ width: 512, height: 512 })
    expect(freshImg.close).toHaveBeenCalledTimes(1)
  })

  it('keeps newly uploaded bitmaps open while a preview renderer is active', async () => {
    const releasePreview = registerPreviewRenderer()
    const img = fakeBitmap(512, 512)
    const { gltf, texture } = makeFakeGLTF(img)

    attachReleaseAfterUpload(gltf, '/models/new-hair.glb')
    texture.onUpdate?.(texture)
    await flushMicrotasks()
    expect(img.close).not.toHaveBeenCalled()
    expect(texture.source.data).toBe(img)

    releasePreview()
  })
})

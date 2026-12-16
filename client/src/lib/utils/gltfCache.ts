import { GLTFLoader, type GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js'
import { KTX2Loader } from 'three/examples/jsm/loaders/KTX2Loader.js'
import type { WebGPURenderer } from 'three/webgpu'
import { FileLoader, LoadingManager, LoaderUtils } from 'three'
import basisTranscoder from 'three/examples/jsm/libs/basis/basis_transcoder.js?url'
import basisWasm from 'three/examples/jsm/libs/basis/basis_transcoder.wasm?url'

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
const loader = createGLTFLoader()
const fileLoader = new FileLoader().setResponseType('arraybuffer')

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

/** Drops a parsed GLB so its next load downloads and parses again; the caller disposes what it held. */
export function evictGLB(url: string): void {
  cache.delete(url)
}

/** Drops the parser and its raw GLB chunks while keeping `associations`. */
export function releaseGLTFParser(gltf: GLTF): void {
  if (!gltf.parser) return
  gltf.parser = {
    associations: gltf.parser.associations,
  } as GLTF['parser']
}

export function loadGLB(url: string): Promise<GLTF> {
  const cached = cache.get(url)
  if (cached) return Promise.resolve(cached)

  const existing = inflight.get(url)
  if (existing) return existing

  // Only the parse needs KTX2 support; download alongside GPU init.
  const promise = Promise.all([fileLoader.loadAsync(url), textureSupport])
    .then(([data]) => loader.parseAsync(data, LoaderUtils.extractUrlBase(url)))
    .then(async (gltf) => {
      releaseGLTFParser(gltf)
      // Dynamic: metal-reflection pulls three/webgpu, which stays out of the login bundle.
      const { applyMetalReflections } =
        await import('../effects/metal-reflection')
      applyMetalReflections(gltf.scene)
      cache.set(url, gltf)
      inflight.delete(url)
      return gltf
    })
    .catch((err) => {
      inflight.delete(url)
      throw err
    })
  inflight.set(url, promise)
  return promise
}

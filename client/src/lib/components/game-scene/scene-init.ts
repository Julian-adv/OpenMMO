import * as THREE from 'three'
import { PMREMGenerator, type WebGPURenderer } from 'three/webgpu'
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js'
import { RefractionRenderManager } from '../../managers/refractionRenderManager'
import { ReflectionRenderManager } from '../../managers/reflectionRenderManager'
import { loadFoamTexture } from '../../shaders/water-foam-gen'
import { loadCausticsTexture } from '../../shaders/caustics-gen'
import {
  TERRAIN_TILE_SEGMENTS,
  TERRAIN_TILE_SIZE,
  createTerrainGeometry,
} from './terrain-utils'

export interface SceneInitResult {
  terrainGeometry: THREE.BufferGeometry
  waterNormalMap: THREE.Texture | null
  waterFoamMapPromise: Promise<THREE.Texture | null>
  waterCausticsMapPromise: Promise<THREE.Texture | null>
  refractionManager: RefractionRenderManager | null
  refractionTexture: THREE.Texture | null
  reflectionManager: ReflectionRenderManager | null
  reflectionTexture: THREE.Texture | null
}

export interface WaterEffectsResult {
  refractionManager: RefractionRenderManager
  refractionTexture: THREE.Texture
  reflectionManager: ReflectionRenderManager
  reflectionTexture: THREE.Texture
}

export function initEnvironment(renderer: WebGPURenderer, scene: THREE.Scene) {
  if (scene.environment) return
  renderer.init().then(() => {
    if (scene.environment) return
    const pmremGenerator = new PMREMGenerator(renderer)
    const room = new RoomEnvironment()
    const rt = pmremGenerator.fromScene(room)
    scene.environment = rt.texture
    scene.environmentIntensity = 0.5
    room.dispose()
    pmremGenerator.dispose()
  })
}

export function initWaterEffects(
  renderer: WebGPURenderer,
  scene: THREE.Scene,
  viewportWidth: number,
  viewportHeight: number,
  waterRtDivisor?: number
): WaterEffectsResult {
  const refractionManager = new RefractionRenderManager(
    renderer,
    scene,
    viewportWidth,
    viewportHeight,
    waterRtDivisor
  )
  const reflectionManager = new ReflectionRenderManager(
    renderer,
    scene,
    viewportWidth,
    viewportHeight,
    waterRtDivisor
  )

  return {
    refractionManager,
    refractionTexture: refractionManager.texture,
    reflectionManager,
    reflectionTexture: reflectionManager.texture,
  }
}

export function initScene(
  renderer: WebGPURenderer,
  scene: THREE.Scene,
  viewportWidth: number,
  viewportHeight: number,
  options: {
    skipWaterLayer?: boolean
    skipWaterEffects?: boolean
    skipEnvironment?: boolean
    waterRtDivisor?: number
  } = {}
): SceneInitResult {
  // Create terrain geometry
  const terrainGeometry = createTerrainGeometry(
    TERRAIN_TILE_SIZE,
    TERRAIN_TILE_SEGMENTS
  )

  // Shared by both skip paths: no refraction/reflection render targets.
  const noWaterEffects = {
    refractionManager: null,
    refractionTexture: null,
    reflectionManager: null,
    reflectionTexture: null,
  }

  if (options.skipWaterLayer) {
    return {
      terrainGeometry,
      waterNormalMap: null,
      waterFoamMapPromise: Promise.resolve(null),
      waterCausticsMapPromise: Promise.resolve(null),
      ...noWaterEffects,
    }
  }

  // Load water textures
  const loader = new THREE.TextureLoader()
  const waterNormalMap = loader.load('/textures/waternormals.jpg')
  waterNormalMap.wrapS = waterNormalMap.wrapT = THREE.RepeatWrapping

  const waterFoamMapPromise = loadFoamTexture()
  const waterCausticsMapPromise = loadCausticsTexture()

  if (!options.skipEnvironment) initEnvironment(renderer, scene)

  if (options.skipWaterEffects) {
    return {
      terrainGeometry,
      waterNormalMap,
      waterFoamMapPromise,
      waterCausticsMapPromise,
      ...noWaterEffects,
    }
  }

  const waterEffects = initWaterEffects(
    renderer,
    scene,
    viewportWidth,
    viewportHeight,
    options.waterRtDivisor
  )

  return {
    terrainGeometry,
    waterNormalMap,
    waterFoamMapPromise,
    waterCausticsMapPromise,
    ...waterEffects,
  }
}

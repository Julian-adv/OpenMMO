import * as THREE from 'three'
import type { WebGPURenderer } from 'three/webgpu'
import { CSMShadowNode } from 'three/addons/csm/CSMShadowNode.js'
import type { GraphicsPreset } from '../../stores/graphicsSettings'
import {
  enableShadowCasterLayer,
  pcfShadowFilter,
} from '../../utils/pointShadow'

const CSM_MAX_FAR = 200
const CSM_CASCADES = 2

export function setupCsmShadow(light: THREE.DirectionalLight): void {
  enableShadowCasterLayer(light)
  const csm = new CSMShadowNode(light, {
    cascades: CSM_CASCADES,
    maxFar: CSM_MAX_FAR,
    mode: 'practical',
    lightMargin: 100,
  })
  csm.fade = true
  // Same render-group uniform churn as pointShadow.ts: three@0.186.1 rebuilds
  // the fade graph on every shader build, and the cascades' cloned shadows
  // drop filterNode, so they fall back to the per-build PCF filter.
  const internals = csm as unknown as {
    _setupFade(): unknown
    _init(builder: unknown): void
  }
  const setupFade = internals._setupFade.bind(csm)
  let fadeNode: unknown
  internals._setupFade = () => (fadeNode ??= setupFade())
  const init = internals._init.bind(csm)
  internals._init = (builder) => {
    init(builder)
    for (const cascade of csm.lights) {
      enableShadowCasterLayer(cascade)
      ;(
        cascade.shadow as unknown as { filterNode: typeof pcfShadowFilter }
      ).filterNode = pcfShadowFilter
    }
  }
  light.shadow.shadowNode = csm
}

export function setDirectionalShadowIntensity(
  light: THREE.DirectionalLight,
  intensity: number
): void {
  light.shadow.intensity = intensity
  const csm = light.shadow.shadowNode
  if (csm instanceof CSMShadowNode) {
    // CSM keeps a separate shadow for each cascade.
    for (const cascade of csm.lights) {
      if (cascade.shadow) cascade.shadow.intensity = intensity
    }
  }
}

/** Wide enough to hide acne at each map size; wider lifts shadows off slopes. */
export function sunShadowNormalBias(shadowMapSize: number): number {
  return Math.min(0.15, (0.06 * 4096) / shadowMapSize)
}

const _tmpVec2 = new THREE.Vector2()

export function applyGraphicsPreset(
  renderer: WebGPURenderer,
  preset: GraphicsPreset,
  directionalLight: THREE.DirectionalLight | null | undefined
): void {
  const newRatio = Math.min(window.devicePixelRatio, preset.pixelRatioCap)
  if (renderer.getPixelRatio() !== newRatio) {
    const sz = renderer.getSize(_tmpVec2)
    const minCss = Math.max(1, Math.ceil(1 / Math.max(0.25, newRatio)))
    const width = Math.max(sz.width, minCss)
    const height = Math.max(sz.height, minCss)
    if (width !== sz.width || height !== sz.height) {
      renderer.setSize(width, height, false)
    }
    renderer.setPixelRatio(newRatio)
  }

  if (directionalLight?.shadow) {
    const cur = directionalLight.shadow.mapSize
    if (cur.x !== preset.shadowMapSize) {
      cur.set(preset.shadowMapSize, preset.shadowMapSize)
      directionalLight.shadow.needsUpdate = true
    }
    directionalLight.shadow.normalBias = sunShadowNormalBias(
      preset.shadowMapSize
    )
    const csm = directionalLight.shadow.shadowNode
    if (csm instanceof CSMShadowNode) {
      // Cascades keep the map size they were cloned with.
      for (const { shadow } of csm.lights) {
        if (shadow)
          shadow.normalBias = sunShadowNormalBias(shadow.mapSize.width)
      }
    }
  }
}

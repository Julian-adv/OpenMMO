import {
  MathUtils,
  SkinnedMesh,
  type Group,
  type MeshStandardMaterial,
} from 'three'
import { isDeer } from '../../../types/Monster'

const FADE_SECONDS = 0.5
const START_OPACITY = 0.25

export function startWildlifeFade(scene: Group) {
  const mesh = scene.children[0]
  if (!(mesh instanceof SkinnedMesh) || Array.isArray(mesh.material)) return
  const coat: MeshStandardMaterial = mesh.material
  const fading = coat.clone()
  fading.transparent = true
  fading.opacity = START_OPACITY
  mesh.material = fading
  let elapsed = 0
  return {
    update(seconds: number) {
      elapsed += seconds
      const progress = MathUtils.smoothstep(elapsed, 0, FADE_SECONDS)
      fading.opacity = MathUtils.lerp(START_OPACITY, 1, progress)
      return elapsed >= FADE_SECONDS
    },
    dispose() {
      mesh.material = coat
      fading.dispose()
    },
  }
}

let deerCoat: WeakRef<MeshStandardMaterial> | undefined

export function prepareWildlife(scene: Group, shareDeerMaps = true) {
  const mesh = scene.children[0]
  if (!(mesh instanceof SkinnedMesh)) return
  const material: MeshStandardMaterial = mesh.material
  material.color.setScalar(material.userData.wildlifeColorScale)
  // GLTFLoader flips Y for meshes without tangents. Keep the source orientation.
  material.normalScale.y = 1
  mesh.boundingSphere = mesh.geometry.boundingSphere.clone()
  mesh.boundingSphere.radius += 0.35

  if (!shareDeerMaps || !isDeer(mesh.name)) return
  const coat = deerCoat?.deref()
  if (!coat) {
    deerCoat = new WeakRef(material)
    return
  }
  material.map = coat.map
  material.normalMap = coat.normalMap
  material.roughnessMap = coat.roughnessMap
}

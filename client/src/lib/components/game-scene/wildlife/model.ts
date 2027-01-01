import { SkinnedMesh, type Group, type MeshStandardMaterial } from 'three'
import { isDeer } from '../../../types/Monster'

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

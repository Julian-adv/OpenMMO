import * as THREE from 'three'

export function buildWoodenGate(fence: THREE.Group) {
  const gate = new THREE.Group()
  // Trim the overhanging rails to the posts on the gate copy only.
  const panel = fence.clone()
  panel.traverse((mesh) => {
    if (!(mesh instanceof THREE.Mesh)) return
    mesh.geometry = mesh.geometry.clone()
    const vertices = mesh.geometry.getAttribute('position')
    for (let i = 0; i < vertices.count; i++)
      vertices.setX(i, THREE.MathUtils.clamp(vertices.getX(i), -0.41, 0.41))
    mesh.geometry.computeBoundingBox()
    mesh.geometry.computeBoundingSphere()
  })
  panel.scale.set(0.98 / 0.82, 0.96, 1)
  const wood = new THREE.MeshStandardMaterial({
    color: 0x95633e,
    roughness: 0.95,
  })
  const iron = new THREE.MeshStandardMaterial({
    color: 0x443b34,
    metalness: 0.45,
  })
  const brace = new THREE.BoxGeometry(0.98, 0.07, 0.045)
  const band = new THREE.BoxGeometry(0.28, 0.065, 0.135)
  const latch = new THREE.BoxGeometry(0.27, 0.065, 0.14)
  const target = new THREE.BoxGeometry(0.96, 0.85, 0.12)
  const invisible = new THREE.MeshBasicMaterial({ visible: false })

  for (const side of [-1, 1]) {
    const hinge = new THREE.Group()
    hinge.name = side < 0 ? 'gate_left' : 'gate_right'
    hinge.position.set(side * 0.93, 0.045, 0)
    const leaf = panel.clone()
    leaf.position.x = -side * 0.43
    hinge.add(leaf)
    const diagonal = new THREE.Mesh(brace, wood)
    diagonal.position.set(leaf.position.x, 0.45, 0.048)
    diagonal.rotation.z = -side * 0.53
    hinge.add(diagonal)
    for (const y of [0.25, 0.72]) {
      const strap = new THREE.Mesh(band, iron)
      strap.position.set(side * 0.1, y, 0)
      hinge.add(strap)
    }
    if (side < 0) {
      const bolt = new THREE.Mesh(latch, iron)
      bolt.position.set(0.93, 0.72, 0)
      hinge.add(bolt)
    }
    const hit = new THREE.Mesh(target, invisible)
    hit.position.set(leaf.position.x, 0.43, 0)
    hinge.add(hit)
    gate.add(hinge)
  }
  return gate
}

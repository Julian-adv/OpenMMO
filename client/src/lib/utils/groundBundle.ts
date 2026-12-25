import * as THREE from 'three'

function makeBundle() {
  const group = new THREE.Group()
  const profile = [
    [0, 0],
    [0.16, 0],
    [0.225, 0.035],
    [0.25, 0.11],
    [0.235, 0.195],
    [0.18, 0.265],
    [0.087, 0.313],
    [0.062, 0.343],
    [0.085, 0.385],
    [0.117, 0.425],
    [0.065, 0.41],
    [0, 0.38],
  ]
  const cloth = new THREE.LatheGeometry(
    profile.map(([x, y]) => new THREE.Vector2(x, y)),
    48
  )
  const pos = cloth.attributes.position
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i),
      y = pos.getY(i),
      z = pos.getZ(i)
    const a = Math.atan2(z, x)
    const pleat = Math.sin(8 * a + 2 * y) + 0.45 * Math.cos(5 * a)
    const r = 1 + pleat * (0.018 + 0.12 * (y / 0.425) ** 3)
    pos.setXYZ(i, x * r, y + Math.max(y - 0.35, 0) * pleat * 0.26, z * r * 0.84)
  }
  cloth.computeVertexNormals()
  group.add(
    new THREE.Mesh(
      cloth,
      new THREE.MeshStandardMaterial({ color: 0x9c4a38, roughness: 0.94 })
    )
  )
  const rope = new THREE.MeshStandardMaterial({
    color: 0xf4c978,
    roughness: 0.83,
  })
  const band = new THREE.TorusGeometry(0.079, 0.012, 6, 22)
  for (const y of [0.329, 0.347]) {
    const loop = new THREE.Mesh(band, rope)
    loop.rotation.x = Math.PI / 2
    loop.position.y = y
    loop.scale.y = 0.86
    group.add(loop)
  }
  for (const side of [-1, 1]) {
    const tie = new THREE.Mesh(band, rope)
    tie.scale.set(0.83, 0.32, 0.8)
    tie.rotation.z = side * 0.55
    tie.position.set(side * 0.054, 0.356, 0.076)
    group.add(tie)
  }
  return group
}

let bundle: THREE.Group | undefined
export function createGroundBundle() {
  bundle ??= makeBundle()
  return bundle.clone()
}

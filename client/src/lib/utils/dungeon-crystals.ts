import * as THREE from 'three'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import type {
  DungeonFloorLayout,
  DungeonShaft,
} from '../managers/dungeonManager'
import { caveCrystalMaterial } from '../effects/crystal-glow'

/** [radius, height, x, z, lean] of each shard. */
type Shard = [number, number, number, number, number]

const CLUSTERS: Shard[][] = [
  [
    [0.3, 1.9, 0, 0, 0.05],
    [0.2, 1.3, 0.42, 0.1, 0.35],
    [0.18, 1.1, -0.38, 0.2, 0.4],
    [0.15, 0.8, 0.1, -0.48, 0.5],
    [0.12, 0.6, -0.3, -0.4, 0.6],
  ],
  [
    [0.26, 1.4, -0.2, 0.1, 0.15],
    [0.24, 1.6, 0.25, -0.1, 0.12],
    [0.16, 0.9, 0.5, 0.4, 0.5],
    [0.14, 0.8, -0.55, -0.3, 0.55],
  ],
  [
    [0.34, 1.2, 0.1, 0, 0.1],
    [0.18, 1.5, -0.35, -0.15, 0.2],
    [0.16, 0.7, 0.45, -0.4, 0.55],
    [0.13, 0.6, 0, 0.55, 0.6],
    [0.12, 0.5, -0.5, 0.45, 0.65],
  ],
]
const TELEPORT_CRYSTAL: Shard[] = [
  [0.42, 2.7, 0, 0, 0],
  [0.22, 1.5, 0.52, 0.15, 0.22],
  [0.2, 1.3, -0.5, 0.25, 0.25],
  [0.2, 1.2, 0.1, -0.55, 0.26],
  [0.14, 0.8, -0.4, -0.45, 0.4],
  [0.14, 0.7, 0.35, 0.6, 0.45],
]
export const TELEPORT_CRYSTAL_HEIGHT = 2.7
const TIP_SHARE = 0.25

function shardsGeometry(shards: Shard[]): THREE.BufferGeometry {
  const parts = shards.flatMap(([r, h, x, z, lean]) => {
    const body = h * (1 - TIP_SHARE)
    const pose = new THREE.Matrix4().compose(
      new THREE.Vector3(x, -0.05, z),
      new THREE.Quaternion().setFromAxisAngle(
        new THREE.Vector3(z, 0, -x).normalize(),
        lean
      ),
      new THREE.Vector3(1, 1, 1)
    )
    return [
      new THREE.CylinderGeometry(r, r * 0.8, body, 6, 1, true).translate(
        0,
        body / 2,
        0
      ),
      new THREE.ConeGeometry(r, h - body, 6, 1, true).translate(
        0,
        (h + body) / 2,
        0
      ),
    ].map((g) => g.applyMatrix4(pose))
  })
  const merged = mergeGeometries(parts)
  for (const part of parts) part.dispose()
  return merged
}

let clusterGeometries: THREE.BufferGeometry[] | null = null
let teleportGeometry: THREE.BufferGeometry | null = null

/** Every wall crystal of a floor, one instanced mesh per shape, and a light
 *  spot (floor-local) over each. */
export function buildCaveCrystals(props: DungeonFloorLayout['props']) {
  const crystals = props.filter((p) => p.kind === 'cave_crystal')
  const glows: THREE.Vector3[] = []
  const meshes: THREE.InstancedMesh[] = []
  if (crystals.length === 0) return { meshes, glows }
  clusterGeometries ??= CLUSTERS.map(shardsGeometry)
  const pose = new THREE.Object3D()
  for (const [shape, geometry] of clusterGeometries.entries()) {
    const mine = crystals.filter(
      (_, i) => i % clusterGeometries!.length === shape
    )
    if (mine.length === 0) continue
    const mesh = new THREE.InstancedMesh(
      geometry,
      caveCrystalMaterial(),
      mine.length
    )
    for (const [i, p] of mine.entries()) {
      const scale = 0.85 + ((p.rotation % 7) / 7) * 0.4
      pose.position.set(p.x + p.w / 2, 0, p.z + p.d / 2)
      pose.rotation.y = (p.rotation * Math.PI) / 180
      pose.scale.setScalar(scale)
      pose.updateMatrix()
      mesh.setMatrixAt(i, pose.matrix)
      glows.push(new THREE.Vector3(pose.position.x, 1.4, pose.position.z))
    }
    mesh.castShadow = true
    mesh.receiveShadow = true
    mesh.raycast = () => {}
    mesh.computeBoundingSphere()
    meshes.push(mesh)
  }
  return { meshes, glows }
}

/** The crystal on `shaft`'s footprint that leads to the next floor, floor-local. */
export function buildTeleportCrystal(
  shaft: DungeonShaft | null | undefined
): THREE.Mesh | null {
  if (!shaft?.crystal) return null
  teleportGeometry ??= shardsGeometry(TELEPORT_CRYSTAL)
  const mesh = new THREE.Mesh(teleportGeometry, caveCrystalMaterial(true))
  const half = shaft.crystal.size / 2
  mesh.position.set(shaft.x + half, 0, shaft.z + half)
  mesh.castShadow = true
  return mesh
}

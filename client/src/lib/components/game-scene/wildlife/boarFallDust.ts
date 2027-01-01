import * as THREE from 'three'
import {
  dustMaterial,
  instancedMesh,
  placeDust,
  type Dust,
} from '../../../effects/dormant-wake'
import { createRng } from '../../../utils/simplex-noise'
import { boarSideImpact } from './boarMotion'

const localCamera = new THREE.Camera()
const puffs: Dust[] = []
const rand = createRng(438)
const count = 11
for (let i = 0; i < count; i++) {
  const angle = ((i + rand() * 0.6) * 2 * Math.PI) / count
  const dx = Math.cos(angle)
  const dz = Math.sin(angle)
  const speed = 1.3 + rand() * 1.2
  puffs.push({
    at: boarSideImpact * 1000 + rand() * 30,
    life: 270 + rand() * 110,
    x: -0.3 + dx * 0.24,
    y: 0,
    z: 0.35 + dz * 0.4,
    vx: dx * speed,
    vy: 0.15 + rand() * 0.3,
    vz: dz * speed,
    size: 0.21,
    grow: 0.48 + rand() * 0.38,
    peak: 0.62,
    seed: rand(),
    shade: 1.2 + rand() * 0.6,
  })
}

const end = Math.max(...puffs.map((p) => p.at + p.life)) / 1000

export class BoarFallDust {
  private readonly material = dustMaterial()
  private readonly mesh = instancedMesh(
    new THREE.PlaneGeometry(),
    this.material,
    puffs.length
  )

  static active(time: number) {
    return time >= boarSideImpact && time < end
  }

  constructor(group: THREE.Group) {
    this.mesh.raycast = () => {}
    group.add(this.mesh)
  }

  update(time: number, offset: THREE.Vector3, camera: THREE.Camera) {
    this.mesh.position.copy(offset)
    localCamera.quaternion
      .copy(this.mesh.parent!.quaternion)
      .invert()
      .multiply(camera.quaternion)
    placeDust(this.mesh, puffs, time * 1000, localCamera)
  }

  dispose() {
    this.mesh.removeFromParent()
    this.mesh.geometry.dispose()
    this.material.dispose()
    this.mesh.dispose()
  }
}

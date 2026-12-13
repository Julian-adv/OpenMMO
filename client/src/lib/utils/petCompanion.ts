import * as THREE from 'three'
import { loadGLB } from './gltfCache'
import { PuppyModel, PUPPY_HEIGHT, PUPPY_PATH } from './puppyModel'
import type { PetKind } from '../network/networkTypes'

export const PET_HEIGHT = 0.85
const REST_DISTANCE = 1.1
const LEASH_DISTANCE = 1.7
const TELEPORT_DISTANCE = 18
const MAX_SPEED = 9
const FETCH_SPEED = 11
const FETCH_TIMEOUT = 1.6
const SIDE_OFFSET = 0.55

function ignoreRaycast() {}

interface PetLook {
  fur: string
  accent: string
  earInner: string
  ears: 'floppy' | 'pointed' | 'long'
  tail: 'wag' | 'long' | 'pom'
  hops: boolean
  /** Unscaled height of the tallest point. */
  top: number
}

const LOOKS: Record<PetKind, PetLook> = {
  puppy: {
    fur: '#c58a4c',
    accent: '#f2e3c6',
    earInner: '#8a5a2c',
    ears: 'floppy',
    tail: 'wag',
    hops: false,
    top: 0.74,
  },
  kitten: {
    fur: '#8c9098',
    accent: '#f3f1ec',
    earInner: '#e7a9b0',
    ears: 'pointed',
    tail: 'long',
    hops: false,
    top: 0.84,
  },
  bunny: {
    fur: '#efe9df',
    accent: '#ffffff',
    earInner: '#eeb3bb',
    ears: 'long',
    tail: 'pom',
    hops: true,
    top: 1.01,
  },
}

/** Where a pet settles: `REST_DISTANCE` behind its owner, a step aside. */
export function petRestPoint(
  owner: { x: number; z: number },
  ownerYaw: number,
  out: { x: number; z: number }
) {
  const sin = Math.sin(ownerYaw)
  const cos = Math.cos(ownerYaw)
  out.x = owner.x - sin * REST_DISTANCE + cos * SIDE_OFFSET
  out.z = owner.z - cos * REST_DISTANCE - sin * SIDE_OFFSET
  return out
}

export class PetCompanion {
  readonly root = new THREE.Group()
  private readonly body = new THREE.Group()
  private readonly legs: THREE.Mesh[] = []
  private readonly tail = new THREE.Group()
  private readonly geometries: THREE.BufferGeometry[] = []
  private readonly materials: THREE.Material[] = []
  private readonly look: PetLook
  private readonly rest = { x: 0, z: 0 }
  private placed = false
  private stride = 0
  private clock = 0
  private fetchTarget: { x: number; z: number } | null = null
  private fetchTime = 0
  private returning = false

  private puppy?: PuppyModel
  private disposed = false
  readonly height: number
  readonly ready: Promise<void>

  constructor(kind: PetKind) {
    this.look = LOOKS[kind]
    this.root.name = `Pet:${kind}`
    this.height = kind === 'puppy' ? PUPPY_HEIGHT : PET_HEIGHT
    this.ready = this.buildModel(kind)
  }

  private async buildModel(kind: PetKind) {
    if (kind === 'puppy') {
      try {
        const gltf = await loadGLB(PUPPY_PATH)
        if (this.disposed) return
        this.puppy = new PuppyModel(gltf)
        this.root.add(this.puppy.root)
      } catch {
        if (this.disposed) return
      }
    }
    if (!this.puppy) this.build()
    this.root.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) return
      object.raycast = ignoreRaycast
      object.castShadow = true
      object.receiveShadow = !!this.puppy
    })
  }

  get fetching() {
    return this.fetchTarget !== null
  }

  /** Dash to a spot where loot just left the ground, then come back. */
  fetch(x: number, z: number) {
    this.fetchTarget = { x, z }
    this.fetchTime = 0
  }

  update(
    deltaTime: number,
    owner: { x: number; y: number; z: number },
    ownerYaw: number,
    visible: boolean
  ) {
    this.root.visible = visible
    if (!visible) {
      this.placed = false
      return
    }
    const position = this.root.position
    petRestPoint(owner, ownerYaw, this.rest)
    const ownerDx = owner.x - position.x
    const ownerDz = owner.z - position.z
    const ownerDistance = Math.hypot(ownerDx, ownerDz)
    if (!this.placed || ownerDistance > TELEPORT_DISTANCE) {
      position.set(this.rest.x, owner.y, this.rest.z)
      this.root.rotation.y = ownerYaw
      this.placed = true
      this.returning = false
      this.fetchTarget = null
      return
    }
    this.clock += deltaTime

    let targetX = position.x
    let targetZ = position.z
    let speed = 0
    if (this.puppy?.pickingUp) {
      this.puppy.update(deltaTime, 0)
      position.y = owner.y
      return
    }
    if (this.fetchTarget) {
      this.fetchTime += deltaTime
      targetX = this.fetchTarget.x
      targetZ = this.fetchTarget.z
      speed = FETCH_SPEED
      const remaining = Math.hypot(targetX - position.x, targetZ - position.z)
      const reached = remaining < (this.puppy ? 0.3 : 0.25)
      if (reached || this.fetchTime > FETCH_TIMEOUT) {
        if (this.puppy && reached) {
          this.puppy.pickUp()
          speed = 0
        }
        this.fetchTarget = null
        this.returning = true
      }
    } else if (this.returning || ownerDistance > LEASH_DISTANCE) {
      if (Math.hypot(this.rest.x - position.x, this.rest.z - position.z) < 0.05)
        this.returning = false
      targetX = this.rest.x
      targetZ = this.rest.z
      speed = Math.min(
        MAX_SPEED,
        1.5 + Math.max(0, ownerDistance - REST_DISTANCE) * 3
      )
    }

    const dx = targetX - position.x
    const dz = targetZ - position.z
    const distance = Math.hypot(dx, dz)
    const step = Math.min(distance, speed * deltaTime)
    const moving = step > 1e-4
    if (moving) {
      position.x += (dx / distance) * step
      position.z += (dz / distance) * step
      this.turnToward(Math.atan2(dx, dz), deltaTime)
      this.stride += step * 9
    } else if (ownerDistance > 0.3) {
      this.turnToward(Math.atan2(ownerDx, ownerDz), deltaTime * 0.4)
    }
    position.y += (owner.y - position.y) * Math.min(1, deltaTime * 8)
    if (this.puppy)
      this.puppy.update(deltaTime, step / Math.max(deltaTime, 0.001))
    else this.animate(moving)
  }

  wander(dt: number, phase: number) {
    this.clock += dt
    const t = this.clock * 0.65 + phase
    const x = Math.cos(phase) * 1.35 + 0.55 * Math.sin(t)
    const z = Math.sin(phase) * 1.35 + 0.38 * Math.sin(t * 2)
    this.root.position.set(x, 0, z)
    this.turnToward(Math.atan2(0.55 * Math.cos(t), 0.76 * Math.cos(t * 2)), dt)
    this.stride += dt * 6
    if (this.puppy) this.puppy.update(dt, 0.38)
    else this.animate(true)
  }

  dispose() {
    this.disposed = true
    this.puppy?.dispose()
    this.root.removeFromParent()
    for (const geometry of this.geometries) geometry.dispose()
    for (const material of this.materials) material.dispose()
  }

  private turnToward(yaw: number, deltaTime: number) {
    const current = this.root.rotation.y
    const delta = Math.atan2(Math.sin(yaw - current), Math.cos(yaw - current))
    this.root.rotation.y = current + delta * Math.min(1, deltaTime * 12)
  }

  private animate(moving: boolean) {
    const swing = moving ? Math.sin(this.stride) : 0
    if (this.look.hops) {
      this.body.position.y = moving ? Math.abs(swing) * 0.16 : 0
      this.body.rotation.x = moving ? -swing * 0.12 : 0
    } else {
      this.body.position.y = moving
        ? Math.abs(swing) * 0.03
        : Math.sin(this.clock * 2) * 0.006
    }
    this.legs.forEach((leg, index) => {
      const phase = index === 0 || index === 3 ? 1 : -1
      leg.rotation.x = swing * 0.7 * phase
    })
    const wag = this.look.tail === 'wag' ? 9 : 2.2
    const reach = this.look.tail === 'pom' ? 0.05 : 0.45
    this.tail.rotation.y = Math.sin(this.clock * wag) * reach
  }

  private material(color: string) {
    const material = new THREE.MeshStandardMaterial({ color, roughness: 0.9 })
    this.materials.push(material)
    return material
  }

  private part(
    parent: THREE.Object3D,
    geometry: THREE.BufferGeometry,
    material: THREE.Material,
    position: [number, number, number],
    scale: [number, number, number] = [1, 1, 1]
  ) {
    this.geometries.push(geometry)
    const mesh = new THREE.Mesh(geometry, material)
    mesh.position.set(...position)
    mesh.scale.set(...scale)
    parent.add(mesh)
    return mesh
  }

  private build() {
    const { look } = this
    const fur = this.material(look.fur)
    const accent = this.material(look.accent)
    const inner = this.material(look.earInner)
    const dark = this.material('#231c1a')
    const sphere = () => new THREE.SphereGeometry(1, 16, 12)
    this.root.add(this.body)

    this.part(this.body, sphere(), fur, [0, 0.36, -0.04], [0.2, 0.19, 0.3])
    this.part(this.body, sphere(), accent, [0, 0.3, 0.1], [0.15, 0.13, 0.16])

    const head = new THREE.Group()
    head.position.set(0, 0.56, 0.27)
    this.body.add(head)
    this.part(head, sphere(), fur, [0, 0, 0], [0.19, 0.18, 0.18])
    const muzzle = look.ears === 'floppy' ? 0.11 : 0.07
    this.part(head, sphere(), accent, [0, -0.05, 0.14], [0.1, 0.075, muzzle])
    this.part(
      head,
      sphere(),
      dark,
      [0, -0.02, 0.14 + muzzle],
      [0.028, 0.022, 0.02]
    )
    for (const side of [-1, 1]) {
      this.part(
        head,
        sphere(),
        dark,
        [side * 0.085, 0.04, 0.155],
        [0.027, 0.03, 0.018]
      )
      this.buildEar(head, side, fur, inner)
    }

    for (const [x, z] of [
      [-0.11, 0.14],
      [0.11, 0.14],
      [-0.11, -0.2],
      [0.11, -0.2],
    ]) {
      const geometry = new THREE.CylinderGeometry(0.05, 0.045, 0.24, 10)
      geometry.translate(0, -0.12, 0)
      const leg = this.part(this.body, geometry, fur, [x, 0.24, z])
      this.part(leg, sphere(), accent, [0, -0.22, 0.015], [0.055, 0.03, 0.07])
      this.legs.push(leg)
    }

    this.tail.position.set(0, 0.42, -0.32)
    this.body.add(this.tail)
    if (look.tail === 'pom') {
      this.part(this.tail, sphere(), accent, [0, 0, -0.02], [0.07, 0.07, 0.07])
    } else {
      const length = look.tail === 'long' ? 0.36 : 0.2
      const geometry = new THREE.CylinderGeometry(0.02, 0.035, length, 8)
      geometry.translate(0, length / 2, 0)
      const tail = this.part(this.tail, geometry, fur, [0, 0, 0])
      tail.rotation.x = look.tail === 'long' ? -0.5 : -0.9
    }

    this.root.scale.setScalar(this.height / look.top)
  }

  private buildEar(
    head: THREE.Object3D,
    side: number,
    fur: THREE.Material,
    inner: THREE.Material
  ) {
    const sphere = () => new THREE.SphereGeometry(1, 12, 8)
    if (this.look.ears === 'floppy') {
      const ear = this.part(
        head,
        sphere(),
        inner,
        [side * 0.18, 0.02, -0.01],
        [0.05, 0.13, 0.085]
      )
      ear.rotation.z = side * 0.25
    } else if (this.look.ears === 'pointed') {
      const geometry = new THREE.ConeGeometry(0.075, 0.15, 4)
      const ear = this.part(head, geometry, fur, [side * 0.11, 0.2, -0.01])
      ear.rotation.z = -side * 0.2
      this.part(
        ear,
        new THREE.ConeGeometry(0.045, 0.1, 4),
        inner,
        [0, -0.01, 0.025]
      )
    } else {
      const ear = this.part(
        head,
        sphere(),
        fur,
        [side * 0.075, 0.28, -0.03],
        [0.05, 0.17, 0.035]
      )
      ear.rotation.z = -side * 0.12
      this.part(ear, sphere(), inner, [0, 0, 0.55], [0.6, 0.8, 0.5])
    }
  }
}

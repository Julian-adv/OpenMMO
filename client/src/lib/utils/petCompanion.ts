import * as THREE from 'three'
import { normalWorld, positionWorld } from 'three/tsl'
import { CrowFlight } from './crowFlight'
import { loadGLB, retainGLB } from './gltfCache'
import { PetModel, PET_MODELS } from './petModel'
import type { PetKind } from '../network/networkTypes'

export const SHELTER_PERCH_Z = 2.45
const REST_DISTANCE = 1.1
const LEASH_DISTANCE = 1.7
const TELEPORT_DISTANCE = 18
const MAX_SPEED = 9
const WALK_SPEED = 3
const FETCH_TIMEOUT = 3
const SIDE_OFFSET = 0.55
// Avoid self-shadowing on the coat.
const coatShadowPosition = positionWorld.add(normalWorld.mul(0.025))

function ignoreRaycast() {}

interface PetLook {
  fur: string
  accent: string
  earInner: string
  ears: 'floppy' | 'pointed'
  tail: 'wag' | 'long'
  /** Unscaled height of the tallest point. */
  top: number
}

const LOOKS: Record<Exclude<PetKind, 'crow'>, PetLook> = {
  puppy: {
    fur: '#c58a4c',
    accent: '#f2e3c6',
    earInner: '#8a5a2c',
    ears: 'floppy',
    tail: 'wag',
    top: 0.74,
  },
  kitten: {
    fur: '#8c9098',
    accent: '#f3f1ec',
    earInner: '#e7a9b0',
    ears: 'pointed',
    tail: 'long',
    top: 0.84,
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
  readonly crow?: CrowFlight
  private readonly rest = { x: 0, z: 0 }
  private wag = 9
  private placed = false
  private stride = 0
  private clock = 0
  private fetchTarget: { x: number; z: number } | null = null
  private fetchTime = 0
  private returning = false

  private model?: PetModel
  private glbRelease?: () => void
  private disposed = false
  readonly height: number
  readonly ready: Promise<void>

  constructor(kind: PetKind) {
    if (kind === 'crow') this.crow = new CrowFlight(this.root)
    else this.root.rotation.order = 'YXZ'
    this.root.name = `Pet:${kind}`
    const { height, scale } = PET_MODELS[kind]
    this.root.scale.setScalar(scale)
    this.height = height * scale
    this.ready = this.buildModel(kind)
  }

  private async buildModel(kind: PetKind) {
    const spec = PET_MODELS[kind]
    const release = retainGLB(spec.path)
    try {
      const gltf = await loadGLB(spec.path, { leased: true })
      if (this.disposed) {
        release()
        return
      }
      this.glbRelease = release
      this.model = new PetModel(gltf)
      this.root.add(this.model.root)
    } catch {
      release()
      if (this.disposed) return
      if (kind === 'crow') this.buildCrow()
      else this.build(LOOKS[kind])
    }
    this.root.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) return
      object.raycast = ignoreRaycast
      if (this.crow && object instanceof THREE.SkinnedMesh)
        object.boundingSphere = new THREE.Sphere(
          new THREE.Vector3(0, 0.62, 0),
          0.9
        )
      object.castShadow = true
      object.receiveShadow = !!this.model
      if (!this.model || this.crow) return
      const materials = Array.isArray(object.material)
        ? object.material
        : [object.material]
      for (const material of materials)
        material.receivedShadowPositionNode = coatShadowPosition
    })
  }

  get fetching() {
    return this.crow?.fetching ?? this.fetchTarget !== null
  }

  alignToGround(groundY: (x: number, z: number) => number) {
    const { position, rotation } = this.root
    const { x, z } = position
    position.y = groundY(x, z)
    const reach = this.height * 0.35
    const dx = Math.sin(rotation.y) * reach
    const dz = Math.cos(rotation.y) * reach
    const rise = groundY(x + dx, z + dz) - groundY(x - dx, z - dz)
    // Keep the pet upright across abrupt steps and ledges.
    rotation.x = Math.abs(rise) < reach * 1.5 ? -Math.atan2(rise, 2 * reach) : 0
  }

  fetch(x: number, z: number) {
    if (this.crow) return this.crow.fetch(x, z)
    this.fetchTarget = { x, z }
    this.fetchTime = 0
  }

  update(
    deltaTime: number,
    owner: { x: number; y: number; z: number },
    ownerYaw: number,
    visible: boolean,
    shoulder: THREE.Vector3 | null = null,
    attacking = false
  ) {
    this.root.visible = visible
    this.meal = undefined
    if (this.crow) {
      this.crow.update(
        deltaTime,
        owner,
        ownerYaw,
        visible,
        shoulder,
        attacking,
        this.model
      )
      if (!this.model)
        this.body.position.y = this.crow.elevation / this.root.scale.y
      return
    }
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
    if (this.model?.pickingUp) {
      this.model.update(deltaTime, 0)
      position.y = owner.y
      return
    }
    if (this.fetchTarget) {
      this.fetchTime += deltaTime
      targetX = this.fetchTarget.x
      targetZ = this.fetchTarget.z
      const remaining = Math.hypot(targetX - position.x, targetZ - position.z)
      speed = Math.min(WALK_SPEED, remaining * 4)
      const reached = remaining < (this.model ? 0.3 : 0.25)
      if (reached || this.fetchTime > FETCH_TIMEOUT) {
        if (this.model && reached) {
          this.model.pickUp()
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
      const speedLimit = this.returning
        ? Math.min(MAX_SPEED, WALK_SPEED + Math.max(0, ownerDistance - 4) * 3)
        : MAX_SPEED
      speed = Math.min(
        speedLimit,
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
    if (this.model)
      this.model.update(deltaTime, step / Math.max(deltaTime, 0.001))
    else this.animate(moving)
  }

  private meal?: {
    id: number
    origin: THREE.Vector3
    home: THREE.Vector3
    time: number
  }

  approachTreat(dt: number, id: number, x: number, z: number, groundY = 0) {
    if (this.meal?.id !== id) {
      const origin = this.root.position.clone()
      this.meal = { id, origin, home: this.meal?.home ?? origin, time: 0 }
    }
    const meal = this.meal
    meal.time += dt
    const dx = x - meal.origin.x
    const dz = z - meal.origin.z
    const distance = Math.hypot(dx, dz)
    const travel = Math.max(0, distance - this.height * 0.62)
    const duration = THREE.MathUtils.clamp(travel / 2.6, 0.8, 3.6)
    const progress = Math.min(1, meal.time / duration)
    const ratio = (progress * travel) / Math.max(0.001, distance)
    this.root.position.set(
      meal.origin.x + dx * ratio,
      meal.origin.y * (1 - progress) + groundY * progress,
      meal.origin.z + dz * ratio
    )
    this.turnToward(Math.atan2(dx, dz), dt)
    if (progress === 1) {
      const bite = 0.5 - 0.15 * Math.cos((meal.time - duration) * 9)
      this.model?.animate('fetch', dt, bite)
    } else if (this.crow) {
      this.root.position.y += 0.6 * Math.sin(progress * Math.PI)
      this.model?.animate(progress > 0.82 ? 'land' : 'fly', dt)
    } else this.model?.update(dt, travel / duration)
  }

  wander(dt: number, phase: number) {
    if (this.meal) {
      const { home: origin } = this.meal
      const pos = this.root.position
      const distance = pos.distanceTo(origin)
      if (distance > dt * 2) {
        this.turnToward(Math.atan2(origin.x - pos.x, origin.z - pos.z), dt)
        pos.lerp(origin, (dt * 2) / distance)
        if (this.crow) this.model?.animate('fly', dt)
        else this.model?.update(dt, 2)
        return
      }
      this.meal = undefined
    }
    this.clock += dt
    if (this.crow) {
      const time = this.clock % 18
      if (time < 10) {
        this.root.position.set(0, 0.92, SHELTER_PERCH_Z)
        this.turnToward(0.4, dt)
        this.model?.animate(time > 6 && time < 8 ? 'preen' : 'idle', dt)
        return
      }
      const progress = (time - 10) / 8
      const t = 2 * Math.PI * THREE.MathUtils.smoothstep(progress, 0, 1)
      const x = 4 * Math.sin(t)
      const z = SHELTER_PERCH_Z * Math.cos(t)
      this.root.position.set(x, 0.92 + 1.3 * Math.sin(Math.PI * progress), z)
      this.turnToward(
        Math.atan2(4 * Math.cos(t), -SHELTER_PERCH_Z * Math.sin(t)),
        dt
      )
      this.model?.animate(
        time < 10.45 ? 'takeoff' : time > 17.55 ? 'land' : 'fly',
        dt
      )
      return
    }
    const angle = this.clock * 0.15 + phase
    const t = angle + Math.sin(3 * angle) / 3
    const x = 4.5 * Math.cos(t)
    const z = 1.4 * Math.sin(t)
    const dx = -4.5 * Math.sin(t)
    const dz = 1.4 * Math.cos(t)
    const speed = 0.15 * (1 + Math.cos(3 * angle)) * Math.hypot(dx, dz)
    this.root.position.set(x, 0, z)
    this.turnToward(Math.atan2(dx, dz), dt)
    this.stride += dt * speed * 9
    if (this.model) this.model.update(dt, speed)
    else this.animate(speed > 0.01)
  }

  dispose() {
    this.disposed = true
    this.model?.dispose()
    this.glbRelease?.()
    this.glbRelease = undefined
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
    this.body.position.y = moving
      ? Math.abs(swing) * 0.03
      : Math.sin(this.clock * 2) * 0.006
    this.legs.forEach((leg, index) => {
      const phase = index === 0 || index === 3 ? 1 : -1
      leg.rotation.x = swing * 0.7 * phase
    })
    this.tail.rotation.y = Math.sin(this.clock * this.wag) * 0.45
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

  private buildCrow() {
    const feather = this.material('#282937')
    this.root.add(this.body)
    this.part(
      this.body,
      new THREE.SphereGeometry(1, 12, 8),
      feather,
      [0, 0.2, 0],
      [0.09, 0.1, 0.16]
    )
    this.part(
      this.body,
      new THREE.SphereGeometry(0.075, 12, 8),
      feather,
      [0, 0.33, 0.1]
    )
    this.part(
      this.body,
      new THREE.ConeGeometry(0.035, 0.12, 6),
      feather,
      [0, 0.33, 0.2]
    ).rotation.x = Math.PI / 2
    for (const side of [-1, 1])
      this.part(
        this.body,
        new THREE.CylinderGeometry(0.008, 0.008, 0.14, 6),
        feather,
        [side * 0.045, 0.07, 0]
      )
  }

  private build(look: PetLook) {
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
      this.buildEar(head, side, look.ears, fur, inner)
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
    this.wag = look.tail === 'wag' ? 9 : 2.2
    const length = look.tail === 'long' ? 0.36 : 0.2
    const geometry = new THREE.CylinderGeometry(0.02, 0.035, length, 8)
    geometry.translate(0, length / 2, 0)
    const tail = this.part(this.tail, geometry, fur, [0, 0, 0])
    tail.rotation.x = look.tail === 'long' ? -0.5 : -0.9

    this.root.scale.setScalar(this.height / look.top)
  }

  private buildEar(
    head: THREE.Object3D,
    side: number,
    ears: PetLook['ears'],
    fur: THREE.Material,
    inner: THREE.Material
  ) {
    const sphere = () => new THREE.SphereGeometry(1, 12, 8)
    if (ears === 'floppy') {
      const ear = this.part(
        head,
        sphere(),
        inner,
        [side * 0.18, 0.02, -0.01],
        [0.05, 0.13, 0.085]
      )
      ear.rotation.z = side * 0.25
    } else {
      const geometry = new THREE.ConeGeometry(0.075, 0.15, 4)
      const ear = this.part(head, geometry, fur, [side * 0.11, 0.2, -0.01])
      ear.rotation.z = -side * 0.2
      this.part(
        ear,
        new THREE.ConeGeometry(0.045, 0.1, 4),
        inner,
        [0, -0.01, 0.025]
      )
    }
  }
}

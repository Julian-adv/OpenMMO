import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { normalWorld, positionWorld } from 'three/tsl'
import { CrowFlight } from './crowFlight'
import { loadGLB, retainGLB } from './gltfCache'
import { PetModel, PET_MODELS, preparePetSurface } from './petModel'
import type { PetKind } from '../network/networkTypes'
import { playPetCall } from '../managers/sfxManager'
import { shortestWrappedDeltaX } from '../terrain/world-wrap'

export const SHELTER_PERCH_Z = 2.45
const MAX_MODEL_RETRY_MS = 30_000
const REST_DISTANCE = 1.1
const LEASH_DISTANCE = 1.7
const TELEPORT_DISTANCE = 18
const MAX_SPEED = 9
const WALK_SPEED = 3
const FETCH_TIMEOUT = 3
const SIDE_OFFSET = 0.55
const TRAIL_STEP = 0.5
const TRAIL_MAX = 48
const VERTICAL_TELEPORT = 3.5
const STUCK_SNAP_DELAY = 0.35
const REST_FALLBACK_OFFSETS: readonly [number, number][] = [
  [REST_DISTANCE, -SIDE_OFFSET],
  [0, SIDE_OFFSET],
  [0, -SIDE_OFFSET],
]
// Avoid self-shadowing on the coat.
const coatShadowPosition = positionWorld.add(normalWorld.mul(0.025))

export type SegmentBlocked = (
  x0: number,
  z0: number,
  x1: number,
  z1: number
) => boolean

function ignoreRaycast() {}

type ModelWaiter = (gltf: GLTF | undefined) => void
interface PendingModel {
  waiters: Set<ModelWaiter>
  timer?: ReturnType<typeof setTimeout>
}

const pendingModels = new Map<string, PendingModel>()

async function loadPetModel(path: string, pending: PendingModel, delay = 1000) {
  try {
    const gltf = await loadGLB(path, { leased: true })
    if (!pending.waiters.size) return
    pendingModels.delete(path)
    for (const resolve of pending.waiters) resolve(gltf)
    pending.waiters.clear()
  } catch (error) {
    if (!pending.waiters.size) return
    if (pending.timer === undefined)
      console.warn(`Retrying pet model ${path}`, error)
    pending.timer = setTimeout(() => {
      void loadPetModel(path, pending, Math.min(delay * 2, MAX_MODEL_RETRY_MS))
    }, delay)
  }
}

function waitForPetModel(path: string, resolve: ModelWaiter) {
  let pending = pendingModels.get(path)
  if (!pending) {
    pending = { waiters: new Set([resolve]) }
    pendingModels.set(path, pending)
    void loadPetModel(path, pending)
  } else {
    pending.waiters.add(resolve)
  }
  return () => {
    if (!pending.waiters.delete(resolve)) return
    resolve(undefined)
    if (pending.waiters.size > 0) return
    clearTimeout(pending.timer)
    pendingModels.delete(path)
  }
}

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
  readonly crow?: CrowFlight
  private readonly rest = { x: 0, z: 0 }
  private placed = false
  private clock = 0
  private callIn = 10 + Math.random() * 20
  private fetchTarget: { x: number; z: number } | null = null
  private fetchTime = 0
  private returning = false
  private readonly trail: { x: number; z: number }[] = []
  private blockedTime = 0

  private model?: PetModel
  private cancelLoad?: () => void
  private glbRelease?: () => void
  readonly height: number
  readonly ready: Promise<void>

  constructor(private readonly kind: PetKind) {
    if (kind === 'crow') this.crow = new CrowFlight(this.root)
    else this.root.rotation.order = 'YXZ'
    this.root.name = `Pet:${kind}`
    const { height, scale } = PET_MODELS[kind]
    this.root.scale.setScalar(scale)
    this.height = height * scale
    this.ready = this.buildModel(kind)
  }

  private async buildModel(kind: PetKind) {
    const { path } = PET_MODELS[kind]
    this.glbRelease = retainGLB(path)
    const gltf = await new Promise<GLTF | undefined>((resolve) => {
      this.cancelLoad = waitForPetModel(path, resolve)
    })
    this.cancelLoad = undefined
    if (!gltf || !this.glbRelease) return
    await preparePetSurface(gltf.scene, kind)
    if (!this.glbRelease) return
    try {
      this.model = new PetModel(gltf)
    } catch (error) {
      this.glbRelease()
      this.glbRelease = undefined
      console.error(`Failed to build pet model ${path}`, error)
      return
    }
    this.root.add(this.model.root)
    this.root.traverse((object) => {
      if (!(object instanceof THREE.Mesh)) return
      object.raycast = ignoreRaycast
      if (this.crow && object instanceof THREE.SkinnedMesh)
        object.boundingSphere = new THREE.Sphere(
          new THREE.Vector3(0, 0.62, 0),
          0.9
        )
      object.castShadow = true
      object.receiveShadow = true
      if (this.crow) return
      const materials = Array.isArray(object.material)
        ? object.material
        : [object.material]
      for (const material of materials)
        material.receivedShadowPositionNode = coatShadowPosition
    })
  }

  get loaded() {
    return !!this.model
  }

  updateCall(
    dt: number,
    getListener: () => { x: number; z: number } | undefined,
    origin?: { x: number; z: number }
  ) {
    if (!this.loaded || !this.root.visible) return
    this.callIn -= dt
    if (this.callIn > 0) return
    this.callIn = 35 + Math.random() * 40
    const listener = getListener()
    if (!listener) return
    const { x, z } = this.root.position
    const dx = shortestWrappedDeltaX(listener.x, x + (origin?.x ?? 0))
    const dz = z + (origin?.z ?? 0) - listener.z
    playPetCall(this.kind, Math.hypot(dx, dz))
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

  private resolveRest(
    owner: { x: number; z: number },
    ownerYaw: number,
    isBlocked?: SegmentBlocked
  ) {
    const sin = Math.sin(ownerYaw)
    const cos = Math.cos(ownerYaw)
    this.rest.x = owner.x - sin * REST_DISTANCE + cos * SIDE_OFFSET
    this.rest.z = owner.z - cos * REST_DISTANCE - sin * SIDE_OFFSET
    if (!isBlocked || !isBlocked(owner.x, owner.z, this.rest.x, this.rest.z))
      return
    for (const [back, side] of REST_FALLBACK_OFFSETS) {
      const cx = owner.x - sin * back + cos * side
      const cz = owner.z - cos * back - sin * side
      if (!isBlocked(owner.x, owner.z, cx, cz)) {
        this.rest.x = cx
        this.rest.z = cz
        return
      }
    }
    this.rest.x = owner.x
    this.rest.z = owner.z
  }

  private snapToRest(
    owner: { x: number; y: number; z: number },
    ownerYaw: number
  ) {
    this.root.position.set(this.rest.x, owner.y, this.rest.z)
    this.root.rotation.y = ownerYaw
    this.placed = true
    this.returning = false
    this.fetchTarget = null
    this.blockedTime = 0
    this.trail.length = 0
    this.trail.push({ x: owner.x, z: owner.z })
  }

  private recordTrail(owner: { x: number; z: number }) {
    const last = this.trail[this.trail.length - 1]
    if (!last || Math.hypot(owner.x - last.x, owner.z - last.z) >= TRAIL_STEP) {
      this.trail.push({ x: owner.x, z: owner.z })
      if (this.trail.length > TRAIL_MAX) this.trail.shift()
    }
  }

  private followTarget(
    position: { x: number; z: number },
    owner: { x: number; z: number },
    isBlocked: SegmentBlocked | undefined,
    isOwnerBlocked: () => boolean,
    preferRest: boolean
  ): { x: number; z: number } | null {
    if (
      preferRest &&
      (!isBlocked ||
        !isBlocked(position.x, position.z, this.rest.x, this.rest.z))
    ) {
      return this.rest
    }
    if (!isOwnerBlocked() || !isBlocked) return owner
    for (let i = this.trail.length - 1; i >= 0; i--) {
      const pt = this.trail[i]
      if (!isBlocked(position.x, position.z, pt.x, pt.z)) {
        if (i > 0) this.trail.splice(0, i)
        return pt
      }
    }
    return null
  }

  update(
    deltaTime: number,
    owner: { x: number; y: number; z: number },
    ownerYaw: number,
    visible: boolean,
    shoulder: THREE.Vector3 | null = null,
    attacking = false,
    isBlocked?: SegmentBlocked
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
      return
    }
    if (!visible) {
      this.placed = false
      this.trail.length = 0
      this.blockedTime = 0
      return
    }
    const position = this.root.position
    let restResolved = false
    const ensureRest = () => {
      if (restResolved) return
      restResolved = true
      this.resolveRest(owner, ownerYaw, isBlocked)
    }
    const ownerDx = owner.x - position.x
    const ownerDz = owner.z - position.z
    const ownerDistance = Math.hypot(ownerDx, ownerDz)
    if (
      !this.placed ||
      ownerDistance > TELEPORT_DISTANCE ||
      Math.abs(owner.y - position.y) > VERTICAL_TELEPORT
    ) {
      ensureRest()
      this.snapToRest(owner, ownerYaw)
      return
    }
    this.recordTrail(owner)

    let targetX = position.x
    let targetZ = position.z
    let speed = 0
    let ownerBlocked: boolean | undefined
    const isOwnerBlocked = () =>
      (ownerBlocked ??=
        isBlocked?.(position.x, position.z, owner.x, owner.z) ?? false)
    if (this.model?.pickingUp) {
      this.model.update(deltaTime, 0)
      position.y = owner.y
      return
    }
    if (this.fetchTarget) {
      this.fetchTime += deltaTime
      const fetchBlocked =
        isBlocked?.(
          position.x,
          position.z,
          this.fetchTarget.x,
          this.fetchTarget.z
        ) ?? false
      if (fetchBlocked) {
        const via =
          this.fetchTime > FETCH_TIMEOUT ||
          isBlocked?.(owner.x, owner.z, this.fetchTarget.x, this.fetchTarget.z)
            ? null
            : this.followTarget(
                position,
                owner,
                isBlocked,
                isOwnerBlocked,
                false
              )
        if (via) {
          targetX = via.x
          targetZ = via.z
          speed = WALK_SPEED
        } else {
          this.fetchTarget = null
          this.returning = true
        }
      } else {
        targetX = this.fetchTarget.x
        targetZ = this.fetchTarget.z
        const remaining = Math.hypot(targetX - position.x, targetZ - position.z)
        speed = Math.min(WALK_SPEED, remaining * 4)
        const reached = remaining < 0.3
        if (reached || this.fetchTime > FETCH_TIMEOUT) {
          if (this.model && reached) {
            this.model.pickUp()
            speed = 0
          }
          this.fetchTarget = null
          this.returning = true
        }
      }
    } else if (
      this.returning ||
      ownerDistance > LEASH_DISTANCE ||
      isOwnerBlocked()
    ) {
      ensureRest()
      const via = this.followTarget(
        position,
        owner,
        isBlocked,
        isOwnerBlocked,
        true
      )
      if (via) {
        if (
          via === this.rest &&
          Math.hypot(this.rest.x - position.x, this.rest.z - position.z) < 0.05
        )
          this.returning = false
        targetX = via.x
        targetZ = via.z
        const speedLimit = this.returning
          ? Math.min(MAX_SPEED, WALK_SPEED + Math.max(0, ownerDistance - 4) * 3)
          : MAX_SPEED
        speed = Math.min(
          speedLimit,
          1.5 + Math.max(0, ownerDistance - REST_DISTANCE) * 3
        )
      }
    }

    const dx = targetX - position.x
    const dz = targetZ - position.z
    const distance = Math.hypot(dx, dz)
    const step = Math.min(distance, speed * deltaTime)
    let moving = step > 1e-4
    if (moving) {
      const nextX = position.x + (dx / distance) * step
      const nextZ = position.z + (dz / distance) * step
      if (isBlocked?.(position.x, position.z, nextX, nextZ)) {
        moving = false
      } else {
        position.x = nextX
        position.z = nextZ
        this.turnToward(Math.atan2(dx, dz), deltaTime)
      }
    } else if (ownerDistance > 0.3) {
      this.turnToward(Math.atan2(ownerDx, ownerDz), deltaTime * 0.4)
    }

    const stuckFollowing =
      !this.fetchTarget &&
      !moving &&
      (this.returning || ownerDistance > LEASH_DISTANCE || isOwnerBlocked())
    if (stuckFollowing) {
      this.blockedTime += deltaTime
      if (this.blockedTime >= STUCK_SNAP_DELAY) {
        ensureRest()
        this.snapToRest(owner, ownerYaw)
        return
      }
    } else {
      this.blockedTime = 0
    }

    position.y += (owner.y - position.y) * Math.min(1, deltaTime * 8)
    this.model?.update(
      deltaTime,
      moving ? step / Math.max(deltaTime, 0.001) : 0
    )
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
    this.model?.update(dt, speed)
  }

  dispose() {
    this.cancelLoad?.()
    this.model?.dispose()
    this.model = undefined
    this.glbRelease?.()
    this.glbRelease = undefined
    this.root.removeFromParent()
  }

  private turnToward(yaw: number, deltaTime: number) {
    const current = this.root.rotation.y
    const delta = Math.atan2(Math.sin(yaw - current), Math.cos(yaw - current))
    this.root.rotation.y = current + delta * Math.min(1, deltaTime * 12)
  }
}

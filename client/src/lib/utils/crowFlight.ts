import * as THREE from 'three'
import { unwrapWorldXNear } from '../terrain/world-wrap'
import type { PetModel } from './petModel'

type Position = { x: number; y: number; z: number }
type Motion = 'idle' | 'takeoff' | 'fly' | 'land' | 'dive'

const FLIGHT_HEIGHT = 0.62
const TRANSITION = 0.45
const DIVE = 0.8
const FETCH_RADIUS = 4
const ORBIT_SPEED = (2 * Math.PI) / 4.5

export function shoulderPerch(arm: THREE.Object3D, out: THREE.Vector3) {
  arm.getWorldPosition(out)
  out.y += 0.075
  return out
}

export class CrowFlight {
  private motion: Motion = 'idle'
  private time = 0
  private idleTime = 0
  private placed = false
  private takingOffForLoot = false
  private readonly goal = new THREE.Vector3()
  private readonly start = new THREE.Vector3()
  private readonly perchOffset = new THREE.Vector3()
  private loot: { x: number; z: number } | null = null
  private yaw = 0
  private orbitAngle = 0
  private orbitTime = 0
  elevation = 0

  constructor(private readonly root: THREE.Group) {}

  get fetching() {
    return !!this.loot || this.motion === 'dive'
  }

  get perched() {
    return this.motion === 'idle'
  }

  fetch(x: number, z: number) {
    this.loot = { x, z }
  }

  private enter(motion: Motion) {
    this.motion = motion
    if (motion !== 'land') this.orbitTime = 0
    this.time = 0
    this.start.copy(this.root.position)
  }

  update(
    dt: number,
    owner: Position,
    yaw: number,
    visible: boolean,
    shoulder: THREE.Vector3 | null,
    attacking: boolean,
    model?: PetModel
  ) {
    if (!visible) {
      this.placed = false
      this.loot = null
      return
    }
    const pos = this.root.position
    const sin = Math.sin(yaw),
      cos = Math.cos(yaw)
    this.idleTime = shoulder ? this.idleTime + dt : 0
    const goal = this.goal.set(
      owner.x - sin + 0.75 * cos,
      owner.y + 0.76,
      owner.z - cos - 0.75 * sin
    )
    const ownerDistance = Math.hypot(owner.x - pos.x, owner.z - pos.z)
    if (!this.placed || ownerDistance > 18) {
      if (this.placed) this.loot = null
      this.placed = true
      pos.copy(shoulder ?? goal)
      this.enter(shoulder ? 'idle' : 'fly')
      this.root.rotation.y = yaw
    }

    if (this.loot) {
      this.loot.x = unwrapWorldXNear(owner.x, this.loot.x)
      if (
        Math.hypot(this.loot.x - owner.x, this.loot.z - owner.z) > FETCH_RADIUS
      )
        this.loot = null
    }
    if (this.motion === 'dive' && ownerDistance > FETCH_RADIUS)
      this.enter('fly')

    if (this.motion === 'idle' && (!shoulder || this.loot)) {
      this.takingOffForLoot = !!this.loot
      this.yaw = this.root.rotation.y
      this.enter('takeoff')
    }
    if (this.motion === 'land' && (!shoulder || this.loot)) this.enter('fly')
    this.time += dt
    const t = Math.min(1, this.time / TRANSITION)
    const rise = THREE.MathUtils.smoothstep(t, 0, 1)
    const canLand = shoulder !== null && this.idleTime > 0.32
    let contact = 0
    let facing = yaw
    let progress: number | undefined
    let glide = false
    let bank = 0

    switch (this.motion) {
      case 'idle':
        if (shoulder) pos.copy(shoulder)
        contact = 1
        this.root.rotation.y = yaw
        break
      case 'takeoff': {
        contact = 1 - rise
        if (this.takingOffForLoot) {
          pos.copy(this.start)
          pos.x += 0.55 * t * Math.cos(this.yaw)
          pos.z -= 0.55 * t * Math.sin(this.yaw)
        } else {
          if (attacking) goal.y = owner.y + 1.45
          pos.copy(owner).add(this.perchOffset).lerp(goal, rise)
        }
        if (t === 1) this.enter('fly')
        break
      }
      case 'fly': {
        if (!this.loot && (attacking || (shoulder && this.orbitTime > 0))) {
          if (!this.orbitTime)
            this.orbitAngle = Math.atan2(pos.x - owner.x, pos.z - owner.z)
          this.orbitTime += dt
          this.orbitAngle -= ORBIT_SPEED * dt
          const wave = Math.sin(this.orbitTime * 2.1)
          const radius = 1.6 + 0.12 * wave
          goal.set(
            owner.x + radius * Math.sin(this.orbitAngle),
            owner.y + 1.65 + 0.15 * wave,
            owner.z + radius * Math.cos(this.orbitAngle)
          )
          pos.lerp(goal, 1 - Math.exp(-6 * dt))
          facing = this.orbitAngle - Math.PI / 2
          bank = 0.24 * Math.min(1, this.orbitTime * 3)
          glide = this.orbitTime % 2.6 > 1.2
          if (canLand) this.enter('land')
          break
        }
        this.orbitTime = 0
        if (this.loot) goal.set(this.loot.x, owner.y, this.loot.z)
        const dx = goal.x - pos.x,
          dz = goal.z - pos.z
        const distance = pos.distanceTo(goal)
        if (distance > 0.08) facing = Math.atan2(dx, dz)
        if (distance > 0) pos.lerp(goal, Math.min(1, (dt * 10) / distance))
        if (pos.distanceToSquared(goal) < 0.0025) {
          if (this.loot) {
            this.loot = null
            pos.copy(goal)
            this.yaw = this.root.rotation.y
            this.enter('dive')
          } else if (canLand) this.enter('land')
        }
        break
      }
      case 'dive':
        facing = this.yaw
        if (this.time >= DIVE) this.enter('fly')
        break
      case 'land':
        contact = rise
        if (shoulder) pos.copy(this.start).lerp(shoulder, rise)
        if (t === 1) this.enter('idle')
        break
    }
    if (this.motion === 'idle') this.perchOffset.copy(pos).sub(owner)
    if (
      this.motion === 'land' ||
      (this.motion === 'takeoff' && !this.takingOffForLoot)
    ) {
      const arc = 4 * contact * (1 - contact)
      pos.y += (this.orbitTime ? 0.38 : 0.1) * arc
      pos.x += 0.18 * arc * cos
      pos.z -= 0.18 * arc * sin
    }
    const diff = facing - this.root.rotation.y
    this.root.rotation.y +=
      Math.atan2(Math.sin(diff), Math.cos(diff)) * Math.min(1, dt * 14)
    this.root.rotation.z = THREE.MathUtils.damp(
      this.root.rotation.z,
      bank - 0.16 * contact,
      18,
      dt
    )
    this.elevation = FLIGHT_HEIGHT * this.root.scale.y * (1 - contact)
    if (this.motion === 'dive') {
      progress = this.time / DIVE
      this.elevation *= Math.cos(Math.PI * progress) ** 2
    }
    if (this.motion === 'takeoff' || this.motion === 'land')
      progress = this.time / TRANSITION
    model?.animate(
      glide && this.motion === 'fly' ? 'glide' : this.motion,
      dt,
      progress
    )
  }
}

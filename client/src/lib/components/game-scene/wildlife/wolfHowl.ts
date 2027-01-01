import { Euler, MathUtils, type Object3D, Quaternion } from 'three'
import {
  type CalendarDate,
  computeCelestialDirectionalLightState,
  computeSunLightSnapshot,
  getGameCalendarDayIndex,
} from '../../../utils/celestialSimulation'
import { angleDelta } from '../../../utils/horseMovement'

const { clamp, smoothstep } = MathUtils
const duration = 4.1

export class WolfHowl {
  private readonly neck: Object3D
  private readonly chest: Object3D
  private readonly eyes: Object3D
  private readonly jaw: Object3D | undefined
  private readonly tilt = new Euler(0, 0, 0, 'YXZ')
  private readonly target = new Quaternion()
  private readonly pitch: number
  private readonly rotation = new Quaternion()
  private neckY = 0
  private neckZ = 0
  private chestY = 0
  private jawPitch = 0
  private posed = false

  constructor(
    model: Object3D,
    private readonly start: number,
    facing: number,
    time: { hour: number; date: CalendarDate }
  ) {
    this.neck = model.getObjectByName('joint1')!
    this.chest = model.getObjectByName('joint3')!
    this.eyes = model.getObjectByName('joint18')!
    this.jaw = model.getObjectByName('joint19')
    const light = computeCelestialDirectionalLightState(
      computeSunLightSnapshot(time.hour, time.date),
      getGameCalendarDayIndex(time.date)
    )
    const { x, y, z } = light.positionOffset
    this.pitch = light.useMoonLight
      ? 1.02 + 0.2 * Math.atan2(y, Math.hypot(x, z))
      : 1.16
    if (light.useMoonLight)
      this.tilt.y = clamp(angleDelta(facing, Math.atan2(x, z)), -0.4, 0.4)
  }

  // Restore the mixer pose before sampling the next frame.
  restore() {
    if (!this.posed) return
    this.neck.quaternion.copy(this.rotation)
    this.neck.position.y = this.neckY
    this.neck.position.z = this.neckZ
    this.chest.position.y = this.chestY
    this.eyes.scale.y = 1
    if (this.jaw) this.jaw.rotation.x = this.jawPitch
    this.posed = false
  }

  pose(now: number) {
    const t = (now - this.start) / 1000
    if (t >= duration) return false
    this.posed = true
    this.rotation.copy(this.neck.quaternion)
    this.neckY = this.neck.position.y
    this.neckZ = this.neck.position.z
    this.chestY = this.chest.position.y
    this.jawPitch = this.jaw?.rotation.x ?? 0

    const lift = smoothstep(t, 0, 0.68) * (1 - smoothstep(t, 3.24, duration))
    const voice = smoothstep(t, 0.1, 0.65) * (1 - smoothstep(t, 2.95, 3.85))
    const breath = smoothstep(t, 0, 0.46) * (1 - smoothstep(t, 0.7, 3.7))
    this.tilt.x =
      -this.pitch + 0.075 * smoothstep(t, 1, 3.4) + 0.012 * Math.sin(t * 8)
    this.neck.quaternion.slerp(this.target.setFromEuler(this.tilt), lift)
    this.neck.position.y += 0.05 * lift + 0.015 * breath
    this.neck.position.z += 0.09 * lift
    this.chest.position.y += 0.024 * breath
    this.eyes.scale.y = 1 - 0.38 * voice
    if (this.jaw)
      this.jaw.rotation.x = MathUtils.lerp(
        this.jawPitch,
        0.26 + 0.06 * breath + 0.014 * Math.sin(t * 14),
        voice
      )
    return true
  }
}

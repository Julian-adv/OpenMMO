import { MathUtils, Object3D } from 'three'
import type { MonsterData } from '../../../types/Monster'
import { angleDelta } from '../../../utils/horseMovement'
import { hoofedHitDuration, flinchNeck } from './hoofedMotion'

export class HoofedTurn {
  private hitTime = hoofedHitDuration
  private speed = 0
  private readonly look = new Object3D()

  constructor(model: Object3D) {
    // Keep steering separate from the neck's animated pitch.
    const neck = model.getObjectByName('joint1')!
    this.look.position.copy(neck.position)
    neck.parent!.add(this.look)
    neck.position.set(0, 0, 0)
    this.look.add(neck)
  }

  flinch() {
    this.hitTime = 0
  }

  update(
    current: number,
    target: number,
    state: MonsterData['state'],
    dt: number
  ) {
    if (this.hitTime < hoofedHitDuration) {
      this.hitTime =
        state === 'run' || state === 'walk'
          ? Math.min(this.hitTime + dt, hoofedHitDuration)
          : hoofedHitDuration
      flinchNeck(this.look, this.hitTime)
    }
    if (state === 'dead' || state === 'attack') {
      this.speed = this.look.rotation.y = 0
      return state === 'dead' ? current : target
    }
    if (current === target && !this.speed) return target
    const delta = angleDelta(current, target)
    if (Math.abs(delta) < 0.0005 && Math.abs(this.speed) < 0.01) {
      this.speed = this.look.rotation.y = 0
      return target
    }

    // Limit sharp heading changes when there's no room for an arc.
    const rate = state === 'run' ? 32 : 20
    const limit = state === 'run' ? 6 : 4
    const decay = Math.exp(-rate * dt)
    const change = (rate * delta - this.speed) * dt
    this.speed = MathUtils.clamp(
      (this.speed + rate * change) * decay,
      -limit,
      limit
    )
    this.look.rotation.y = 0.36 * Math.atan(this.speed * 0.06)
    const step = delta - (delta + change) * decay
    return current + MathUtils.clamp(step, -limit * dt, limit * dt)
  }
}

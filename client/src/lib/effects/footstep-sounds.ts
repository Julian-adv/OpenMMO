import { shortestWrappedDeltaX } from '../terrain/world-wrap'
import type { WalkSurface } from '../utils/housing-textures'
import type { MovementMode } from '../utils/movementUtils'

/** Half of each locomotion clip in locomotion.glb: one foot plant. */
const STEP_S: Record<MovementMode, number> = {
  walk: 1.033 / 2,
  jog: 0.833 / 2,
  run: 0.633 / 2,
}
/** A frame moving farther than this is a teleport, not a stride. */
const TELEPORT_M = 5
export const FOOTSTEP_HEARING_RANGE_M = 12

interface Stride {
  x: number
  z: number
  elapsed: number
}

export interface Walker {
  x: number
  y: number
  z: number
  /** On foot and moving under their own power. */
  walking: boolean
  mode?: MovementMode
}

/**
 * Step sounds for the local player and walkers within earshot, timed to the
 * clip's cadence while they move. The surface is looked up once per step.
 */
export class FootstepSounds {
  private local: Stride | null = null
  private remote = new Map<number, Stride>()
  private spare = new Map<number, Stride>()

  constructor(
    private surfaceAt: (x: number, y: number, z: number) => WalkSurface | null,
    private play: (surface: WalkSurface, distance: number) => void
  ) {}

  update(dt: number, self: Walker | null, others?: Iterable<[number, Walker]>) {
    if (!self) {
      this.local = null
      this.remote.clear()
      return
    }
    this.local = this.step(this.local, self, dt, 0)

    const next = this.spare
    next.clear()
    for (const [id, other] of others ?? []) {
      const distance = Math.hypot(
        shortestWrappedDeltaX(self.x, other.x),
        other.z - self.z,
        other.y - self.y
      )
      if (distance >= FOOTSTEP_HEARING_RANGE_M) continue
      const stride = this.step(this.remote.get(id) ?? null, other, dt, distance)
      if (stride) next.set(id, stride)
    }
    this.spare = this.remote
    this.remote = next
  }

  private step(
    last: Stride | null,
    w: Walker,
    dt: number,
    distance: number
  ): Stride | null {
    if (!w.walking) return null
    if (!last) return { x: w.x, z: w.z, elapsed: 0 }
    const moved = Math.hypot(shortestWrappedDeltaX(last.x, w.x), w.z - last.z)
    last.x = w.x
    last.z = w.z
    if (moved > TELEPORT_M) {
      last.elapsed = 0
      return last
    }
    if (moved <= 0) return last
    last.elapsed += dt
    const step = STEP_S[w.mode ?? 'jog']
    if (last.elapsed < step) return last
    last.elapsed = (last.elapsed - step) % step
    const surface = this.surfaceAt(w.x, w.y, w.z)
    if (surface) this.play(surface, distance)
    return last
  }
}

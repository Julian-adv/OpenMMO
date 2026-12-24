import type {
  MoveGoal,
  MoveDirection,
  MovePath,
  MoveProgress,
  Position,
} from '../../network/networkTypes'
import { shortestWrappedDeltaX, wrapWorldX } from '../../terrain/world-wrap'
import { STOP_BLEND_MS } from '../../utils/movementUtils'
import { MovementPlayback, type Pose } from '../../utils/movementPlayback'

const SEND_INTERVAL_MS = 200

export class ServerMovement {
  private readonly playback = new MovementPlayback()
  private directionInput: MoveDirection | null = null
  private requestId: number | null = null
  private stopId: number | null = null
  private lastPose: Pose | null = null
  private stopBlend: { from: Pose; target: Pose; at: number } | null = null
  private sentGoalIds: number[] = []
  private nextSendAt = 0
  private pending: MoveGoal | null = null
  private timer: ReturnType<typeof setTimeout> | null = null

  constructor(
    private readonly nextId: () => number,
    private readonly sendGoal: (goal: MoveGoal) => void,
    private readonly sendStop: (requestId: number) => void,
    private readonly sendDirection: (input: MoveDirection) => void = () => {}
  ) {}

  get active() {
    return this.requestId !== null
  }

  get stopping() {
    return (
      this.stopBlend !== null ||
      (this.directionInput !== null && this.awaitingStop)
    )
  }

  get awaitingStop() {
    return this.stopId !== null
  }

  isCurrentRequest(requestId: number) {
    return requestId === this.requestId
  }

  request(
    x: number,
    z: number,
    sprinting: boolean,
    stopAtEntrance = false,
    y: number | null = null,
    chase: { monsterId: string; stopRange: number } | null = null
  ) {
    if (!Number.isFinite(x) || !Number.isFinite(z)) return
    if (this.directionInput || this.stopping || !this.active) this.clear(false)
    this.requestId = this.nextId()
    this.pending = {
      request_id: this.requestId,
      x: wrapWorldX(x),
      z,
      y,
      sprinting,
      stop_at_entrance: stopAtEntrance,
      ...(chase
        ? { chase_monster_id: chase.monsterId, stop_range: chase.stopRange }
        : {}),
    }
    const delay = this.nextSendAt - performance.now()
    if (delay <= 0) this.flush()
    else if (this.timer === null)
      this.timer = setTimeout(() => this.flush(), delay)
  }

  direction(input: Omit<MoveDirection, 'request_id'>) {
    const previous = this.directionInput
    if (
      this.stopping ||
      !previous ||
      previous.rotation !== input.rotation ||
      previous.forward !== input.forward ||
      previous.turn !== input.turn ||
      previous.sprinting !== input.sprinting
    ) {
      this.clear(false)
      this.requestId = this.nextId()
      this.directionInput = { ...input, request_id: this.requestId }
    }
    this.sendDirection(this.directionInput!)
  }

  stopDirection() {
    if (!this.directionInput || this.stopping) return
    this.stopId = this.nextId()
    this.sendStop(this.stopId)
  }

  private flush() {
    if (this.timer !== null) clearTimeout(this.timer)
    this.timer = null
    if (!this.pending) return
    this.sentGoalIds.push(this.pending.request_id)
    this.sendGoal(this.pending)
    this.pending = null
    this.nextSendAt = performance.now() + SEND_INTERVAL_MS
  }

  get searchElapsedMs() {
    return this.playback.searchElapsedMs
  }

  private accept(update: MoveProgress | MovePath) {
    const goalIndex = this.sentGoalIds.indexOf(update.request_id)
    if (
      this.directionInput
        ? !this.isCurrentRequest(update.request_id)
        : goalIndex < 0
    )
      return false
    if (!this.playback.accept(update)) return false
    if (goalIndex > 0) this.sentGoalIds.splice(0, goalIndex)
    return true
  }

  acceptPath(path: MovePath) {
    return this.accept(path)
  }

  acceptProgress(progress: MoveProgress) {
    return this.accept(progress)
  }

  acceptStopped(
    progress: MoveProgress,
    displayed = this.lastPose,
    blendPosition = false
  ): boolean {
    if (progress.request_id !== this.stopId || progress.status !== 'stopped')
      return false
    this.stopId = null
    if (this.directionInput || blendPosition) {
      this.clear(false)
      if (displayed) {
        this.stopBlend = {
          from: { ...displayed, position: { ...displayed.position } },
          target: {
            position: { ...progress.position },
            rotation: progress.rotation,
            speed: 0,
          },
          at: performance.now(),
        }
        this.lastPose = this.stopBlend.from
      }
    }
    return true
  }

  sample(blocked: (from: Position, to: Position) => boolean): Pose | null {
    const pose = this.stopBlend
      ? this.sampleStop(blocked)
      : this.playback.sample(blocked)
    if (pose) this.lastPose = pose
    return pose
  }

  private sampleStop(blocked: (from: Position, to: Position) => boolean): Pose {
    const { from, target, at } = this.stopBlend!
    const elapsed = Math.min((performance.now() - at) / STOP_BLEND_MS, 1)
    const fraction = 1 - (1 - elapsed) ** 2
    const dx = shortestWrappedDeltaX(from.position.x, target.position.x)
    const rotationDelta = Math.atan2(
      Math.sin(target.rotation - from.rotation),
      Math.cos(target.rotation - from.rotation)
    )
    const position = {
      x: wrapWorldX(from.position.x + dx * fraction),
      y: from.position.y + (target.position.y - from.position.y) * fraction,
      z: from.position.z + (target.position.z - from.position.z) * fraction,
    }
    const settled =
      Math.hypot(
        dx,
        target.position.y - from.position.y,
        target.position.z - from.position.z
      ) < 1e-5 && Math.abs(rotationDelta) < 1e-5
    if (
      elapsed >= 1 ||
      settled ||
      blocked(this.lastPose?.position ?? from.position, position)
    ) {
      this.stopBlend = null
      return target
    }
    return {
      position,
      rotation: from.rotation + rotationDelta * fraction,
      speed: from.speed * (1 - elapsed),
    }
  }

  finish() {
    this.clear(false)
  }

  clear(notify = true) {
    const active = this.active
    if (this.timer !== null) clearTimeout(this.timer)
    this.timer = null
    this.pending = null
    this.directionInput = null
    this.lastPose = null
    this.stopBlend = null
    this.requestId = null
    this.playback.clear()
    this.sentGoalIds = []
    if (!notify) this.stopId = null
    if (active && notify) {
      this.stopId = this.nextId()
      this.sendStop(this.stopId)
    }
  }
}

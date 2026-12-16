import type { MoveDirection } from '../../network/networkTypes'
import { angleDelta } from '../../utils/horseMovement'

type Input = { forward: number; turn: number }
type ActiveDirection = {
  forward: number
  turn: number
  sprinting: boolean
  yaw: number
  payload: Omit<MoveDirection, 'request_id'>
  headingChangedAt: number
  nextRenewAt: number
}

const INPUT_RENEWAL_MS = 1000
const YAW_UPDATE_INTERVAL_MS = 150
const YAW_UPDATE_THRESHOLD_RAD = Math.PI / 36

export function cameraMovementHeading(input: Input, cameraYaw: number): number {
  return angleDelta(0, Math.atan2(input.turn, -input.forward) + cameraYaw)
}

export class KeyboardDirectionSender {
  private active: ActiveDirection | null = null

  constructor(
    private readonly send: (input: Omit<MoveDirection, 'request_id'>) => void,
    private readonly stop: () => void
  ) {}

  update(input: Input | null, cameraYaw: number, sprinting: boolean) {
    if (!input) {
      this.clear()
      return
    }
    const now = performance.now()
    const active = this.active
    const keyChanged =
      !active ||
      active.forward !== input.forward ||
      active.turn !== input.turn ||
      active.sprinting !== sprinting
    const yawChanged =
      !keyChanged &&
      cameraYaw !== active.yaw &&
      now - active.headingChangedAt >= YAW_UPDATE_INTERVAL_MS &&
      Math.abs(angleDelta(active.yaw, cameraYaw)) >= YAW_UPDATE_THRESHOLD_RAD

    if (keyChanged || yawChanged) {
      const payload: Omit<MoveDirection, 'request_id'> = {
        rotation: cameraMovementHeading(input, cameraYaw),
        forward: 1,
        turn: 0,
        sprinting,
      }
      this.active = {
        forward: input.forward,
        turn: input.turn,
        sprinting,
        yaw: cameraYaw,
        payload,
        headingChangedAt: now,
        nextRenewAt: now + INPUT_RENEWAL_MS,
      }
      this.send(payload)
      return
    }
    if (now < active.nextRenewAt) return
    this.send(active.payload)
    active.nextRenewAt = now + INPUT_RENEWAL_MS
  }

  clear() {
    if (!this.active) return
    this.stop()
    this.active = null
  }

  reset() {
    this.active = null
  }
}

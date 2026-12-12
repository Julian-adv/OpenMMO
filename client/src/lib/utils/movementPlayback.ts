import type {
  MovePath,
  MoveProgress,
  MoveWaypoint,
  Position,
} from '../network/networkTypes'
import { shortestWrappedDeltaX, wrapWorldX } from '../terrain/world-wrap'

const MAX_EXTRAPOLATION_MS = 500

export type Pose = {
  position: Position
  rotation: number
  speed: number
}

type MovementUpdate = {
  progress: MoveProgress
  waypoints: MoveWaypoint[]
  at: number
}

export class MovementPlayback {
  private anchor: MovementUpdate | null = null
  private queuedUpdates: MovementUpdate[] = []
  private blockedPose: Pose | null = null

  get searchElapsedMs(): number | null {
    return this.anchor?.progress.status === 'searching'
      ? performance.now() - this.anchor.at
      : null
  }

  accept(message: MovePath | MoveProgress) {
    const latest = this.queuedUpdates.at(-1) ?? this.anchor
    if (latest && message.server_time_ms < latest.progress.server_time_ms)
      return false

    let progress: MoveProgress
    let waypoints: MoveWaypoint[]
    if ('status' in message) {
      progress = message
      waypoints =
        message.status === 'moving' &&
        message.request_id === latest?.progress.request_id
          ? latest.waypoints
          : []
    } else {
      progress = { ...message, next_waypoint: 0, status: 'moving' }
      waypoints = message.waypoints
    }

    // Retargets and progress share the same server clock.
    const now = performance.now()
    const at = this.anchor
      ? this.anchor.at +
        (progress.server_time_ms - this.anchor.progress.server_time_ms)
      : now
    const update = { progress, waypoints, at }
    if (at > now) this.queuedUpdates.push(update)
    else {
      this.queuedUpdates.length = 0
      this.applyUpdate(update)
    }
    return true
  }

  private applyUpdate(update: MovementUpdate) {
    this.anchor = update
    this.blockedPose = null
  }

  sample(blocked?: (from: Position, to: Position) => boolean): Pose | null {
    const now = performance.now()
    while (this.queuedUpdates.length && this.queuedUpdates[0].at <= now) {
      this.applyUpdate(this.queuedUpdates.shift()!)
    }
    if (this.blockedPose) return this.blockedPose
    if (!this.anchor) return null
    const { progress: anchor, waypoints, at } = this.anchor
    let position = { ...anchor.position }
    let rotation = anchor.rotation
    let speed = waypoints.length > anchor.next_waypoint ? anchor.speed : 0
    const elapsedMs = now - at
    let elapsed = Math.min(elapsedMs, MAX_EXTRAPOLATION_MS) / 1000
    let budget = speed * elapsed
    if (anchor.status === 'moving') {
      for (
        let index = anchor.next_waypoint;
        index < waypoints.length;
        index++
      ) {
        const waypoint = waypoints[index]
        const target = waypoint.position
        const dx = shortestWrappedDeltaX(position.x, target.x)
        const dz = target.z - position.z
        const length = Math.hypot(dx, dz)
        if (waypoint.travel_seconds != null)
          speed = length / Math.max(waypoint.travel_seconds, 1e-5)
        const fraction =
          waypoint.travel_seconds != null
            ? Math.min(elapsed / waypoint.travel_seconds, 1)
            : length < 1e-5
              ? 1
              : Math.min(budget / length, 1)
        const next = {
          x: wrapWorldX(position.x + dx * fraction),
          y: position.y + (target.y - position.y) * fraction,
          z: position.z + dz * fraction,
        }
        if (blocked?.(position, next)) {
          speed = 0
          this.blockedPose = { position, rotation, speed }
          break
        }
        position = next
        if (waypoint.rotation != null) {
          const delta = Math.atan2(
            Math.sin(waypoint.rotation - rotation),
            Math.cos(waypoint.rotation - rotation)
          )
          rotation += delta * fraction
        } else if (length > 1e-5) rotation = Math.atan2(dx, dz)
        elapsed -= (waypoint.travel_seconds ?? 0) * fraction
        budget -= length * fraction
        if (fraction < 1) break
        if (index === waypoints.length - 1) speed = 0
      }
      if (elapsedMs >= MAX_EXTRAPOLATION_MS) speed = 0
    }
    return { position, rotation, speed }
  }

  clear() {
    this.anchor = null
    this.queuedUpdates.length = 0
    this.blockedPose = null
  }
}

import { shortestWrappedDeltaX } from '../terrain/world-wrap'
import { positionShortOfTarget, type Position } from '../utils/movementUtils'

// Guard against teleports between movement packets.
const LIVE_AIM_MAX_SHIFT_METERS = 4.0

export function computeChaseAim(
  monsterPos: Position,
  legTarget: Position,
  live: Position,
  stopRange: number,
  aimAtSync?: Position
): Position | undefined {
  const dx = shortestWrappedDeltaX(monsterPos.x, live.x)
  const dz = live.z - monsterPos.z
  if (dx * dx + dz * dz <= stopRange * stopRange) return monsterPos
  const aim = positionShortOfTarget(monsterPos, live, stopRange)
  const reference = aimAtSync ?? legTarget
  const shiftX = shortestWrappedDeltaX(reference.x, aim.x)
  const shiftZ = aim.z - reference.z
  if (
    shiftX * shiftX + shiftZ * shiftZ <=
    LIVE_AIM_MAX_SHIFT_METERS * LIVE_AIM_MAX_SHIFT_METERS
  )
    return aim

  // A late sync must not send a charge back to a passed waypoint.
  if (!aimAtSync) return undefined
  const tx = shortestWrappedDeltaX(monsterPos.x, legTarget.x)
  const tz = legTarget.z - monsterPos.z
  return tx * dx + tz * dz <= 0 ? monsterPos : undefined
}

// Nearby attack slots can alternate sides of a straight pursuit.
export function chargeDistanceCorrection(
  offset: Pick<Position, 'x' | 'z'>,
  from: Position,
  aim: Position,
  stopRange: number
) {
  const dx = shortestWrappedDeltaX(from.x, aim.x)
  const dz = aim.z - from.z
  const distance = Math.hypot(dx, dz)
  if (!distance) return undefined
  const x = dx / distance
  const z = dz / distance
  if (Math.abs(offset.x * z - offset.z * x) > stopRange) return undefined
  return Math.min(distance, offset.x * x + offset.z * z)
}

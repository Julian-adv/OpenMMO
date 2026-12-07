import {
  shortestWrappedDeltaX,
  unwrapWorldXNear,
  wrapWorldX,
} from '../terrain/world-wrap'

export type MovementMode = 'walk' | 'jog' | 'run'

export interface Position {
  x: number
  y: number
  z: number
}

export function positionShortOfTarget(
  from: Pick<Position, 'x' | 'z'>,
  target: Position,
  stopDistance: number
): Position {
  const dx = shortestWrappedDeltaX(from.x, target.x)
  const dz = target.z - from.z
  const distance = Math.hypot(dx, dz)
  const fraction =
    distance > 0 ? 1 - Math.min(stopDistance, distance) / distance : 0
  return {
    x: wrapWorldX(from.x + dx * fraction),
    y: target.y,
    z: from.z + dz * fraction,
  }
}

export interface MovementConfig {
  maxSpeed: number
  acceleration: number
  deceleration: number
  arrivalThreshold: number
}

export interface MovementState {
  currentSpeed: number
  startPos: Position
  targetPos: Position
  totalDistance: number
}

export interface MovementResult {
  newPos: Position
  newSpeed: number
  rotation: number
  arrived: boolean
}

export type PlayerStateName =
  | 'idle'
  | 'moving'
  | 'attack'
  | 'dead'
  | 'interact'
  | 'jump'

/** Rebuilt from scratch each frame by the remote movement loop, so every
 *  field must belong to the current state — nothing that has to survive a move. */
export interface PlayerState {
  position: Position
  state: PlayerStateName
  speed: number
  rotation: number
  movementMode?: MovementMode
  attackCounter?: number
  interactionAnim?: string
  interactionCounter?: number
  interactOffsetY?: number
}

/**
 * Movement-mode policy: sprint runs, torch walks, combat chase runs,
 * otherwise short distances walk and the rest (unknown distance too) jog.
 */
export function getMovementMode(
  distance?: number,
  hasTorch = false,
  sprinting = false,
  inCombat = false
): MovementMode {
  if (sprinting) {
    return 'run'
  }
  if (hasTorch) {
    return 'walk'
  }
  if (inCombat) {
    return 'run'
  }
  if (distance !== undefined && distance <= 3) {
    return 'walk'
  }
  return 'jog'
}

// Shared stop blend duration (ms) for local and remote players.
export const STOP_BLEND_MS = 120

const BASE_MAX_SPEED = 3
const BASE_RAMP_RATE = BASE_MAX_SPEED / (STOP_BLEND_MS / 1000)

export const DEFAULT_MOVEMENT_CONFIG: MovementConfig = {
  maxSpeed: BASE_MAX_SPEED,
  acceleration: BASE_RAMP_RATE,
  deceleration: BASE_RAMP_RATE,
  arrivalThreshold: 0.05,
}

// Mirrors shared/src/hunger.rs SPRINT_MOVE_MULT.
export const SPRINT_SPEED_MULT = 1.5

export function scaleMovementConfig(
  config: MovementConfig,
  mult: number
): MovementConfig {
  return {
    ...config,
    maxSpeed: config.maxSpeed * mult,
    acceleration: config.acceleration * mult,
    deceleration: config.deceleration * mult,
  }
}

// Calculate acceleration and deceleration distances based on config
export function getAccelDistance(config: MovementConfig): number {
  return (config.maxSpeed * config.maxSpeed) / (2 * config.acceleration)
}

export function getDecelDistance(config: MovementConfig): number {
  return (config.maxSpeed * config.maxSpeed) / (2 * config.deceleration)
}

/**
 * Calculate the next movement step with acceleration/deceleration
 *
 * @param currentPos - Current position
 * @param movement - Movement state (start, target, total distance, current speed)
 * @param config - Movement configuration
 * @param deltaTimeSeconds - Time delta in seconds
 * @returns Movement result with new position, speed, rotation, and arrival status
 */
export function calculateMovementStep(
  currentPos: Position,
  movement: MovementState,
  config: MovementConfig,
  deltaTimeSeconds: number
): MovementResult {
  const { targetPos, totalDistance } = movement
  const accelDistance = getAccelDistance(config)
  const decelDistance = getDecelDistance(config)

  // Calculate remaining distance on XZ plane (Y is handled by terrain)
  const dx = shortestWrappedDeltaX(currentPos.x, targetPos.x)
  const dz = targetPos.z - currentPos.z
  const remainingDistance = Math.sqrt(dx * dx + dz * dz)

  // Check if arrived
  if (remainingDistance <= config.arrivalThreshold) {
    return {
      newPos: {
        x: unwrapWorldXNear(currentPos.x, targetPos.x),
        y: currentPos.y,
        z: targetPos.z,
      },
      newSpeed: 0,
      rotation: Math.atan2(dx, dz),
      arrived: true,
    }
  }

  // Calculate traveled distance
  const traveledDistance = totalDistance - remainingDistance

  // Determine speed based on phase (acceleration, cruise, deceleration)
  let newSpeed = movement.currentSpeed
  if (traveledDistance < accelDistance) {
    // Acceleration phase
    newSpeed = Math.min(
      newSpeed + config.acceleration * deltaTimeSeconds,
      config.maxSpeed
    )
  } else if (remainingDistance > decelDistance) {
    // Cruise phase
    newSpeed = config.maxSpeed
  } else {
    // Deceleration phase
    newSpeed = Math.max(newSpeed - config.deceleration * deltaTimeSeconds, 0)
  }

  // Calculate rotation (direction of movement)
  const rotation = Math.atan2(dx, dz)

  // Move at current speed
  const moveDistance = newSpeed * deltaTimeSeconds

  let newPos: Position
  if (moveDistance >= remainingDistance || newSpeed <= 0.001) {
    // Arrived at destination
    newPos = {
      x: unwrapWorldXNear(currentPos.x, targetPos.x),
      y: currentPos.y,
      z: targetPos.z,
    }
    return {
      newPos,
      newSpeed: 0,
      rotation,
      arrived: true,
    }
  } else {
    // Continue moving on XZ plane
    const dirX = dx / remainingDistance
    const dirZ = dz / remainingDistance
    newPos = {
      x: currentPos.x + dirX * moveDistance,
      y: currentPos.y,
      z: currentPos.z + dirZ * moveDistance,
    }
  }

  return {
    newPos,
    newSpeed,
    rotation,
    arrived: false,
  }
}

/**
 * Initialize movement state from current position to target
 *
 * @param currentPos - Current position
 * @param targetPos - Target position
 * @param currentSpeed - Current movement speed (default 0)
 * @returns Movement state
 */
export function initMovementState(
  currentPos: Position,
  targetPos: Position,
  currentSpeed: number = 0
): MovementState {
  const dx = shortestWrappedDeltaX(currentPos.x, targetPos.x)
  const dz = targetPos.z - currentPos.z
  const totalDistance = Math.sqrt(dx * dx + dz * dz)

  return {
    currentSpeed,
    startPos: { ...currentPos },
    targetPos: { ...targetPos },
    totalDistance,
  }
}

/**
 * Check if target position has changed
 */
export function hasTargetChanged(
  movement: MovementState | undefined,
  newTarget: Position
): boolean {
  if (!movement) return true
  return (
    movement.targetPos.x !== newTarget.x ||
    movement.targetPos.y !== newTarget.y ||
    movement.targetPos.z !== newTarget.z
  )
}

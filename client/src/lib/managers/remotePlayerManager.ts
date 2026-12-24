import { steerHorse } from '../utils/horseMovement'
import { SvelteMap } from 'svelte/reactivity'
import { get } from 'svelte/store'
import { hmrSingleton } from '../utils/hmr'
import { fishingPose } from '../stores/fishingStore'
import { gameStore } from '../stores/gameStore'
import { isTorchItemDefId } from '../stores/inventoryStore'
import {
  calculateMovementStep,
  initMovementState,
  getMovementMode,
  hasTargetChanged,
  DEFAULT_MOVEMENT_CONFIG,
  SPRINT_SPEED_MULT,
  scaleMovementConfig,
  type Position,
  type MovementState,
  type MovementConfig,
  type PlayerState,
} from '../utils/movementUtils'
import { entityGroundY } from './entity-ground'
import { dungeonManager } from './dungeonManager'
import { FishingAnimationName, SitAnimationName } from '../types/animations'
import { shortestWrappedDeltaX, wrapWorldX } from '../terrain/world-wrap'
import type { TerrainHeightManager } from './terrainHeightManager'
import { mountFloats, mountSpeedMult } from '../utils/mounts'
import { MovementPlayback } from '../utils/movementPlayback'
import type {
  MountKind,
  PlayerCharge,
  MovePath,
  MoveProgress,
} from '../network/networkTypes'
import { chargeDashPose, type ChargeDash } from '../stores/chargeStrikeStore'
import { floatingSurfaceY } from '../utils/floatingSurface'

const MOVEMENT_CONFIG: MovementConfig = {
  ...DEFAULT_MOVEMENT_CONFIG,
}
const SPRINT_MOVEMENT_CONFIG = scaleMovementConfig(
  MOVEMENT_CONFIG,
  SPRINT_SPEED_MULT
)

/** Built once per mount kind the session actually sees. */
const mountedConfigs = new Map<string, MovementConfig>()

function movementConfigFor(
  mount: MountKind | null | undefined,
  sprinting: boolean
): MovementConfig {
  const base = sprinting ? SPRINT_MOVEMENT_CONFIG : MOVEMENT_CONFIG
  if (!mount) return base
  const key = `${mount}:${sprinting}`
  let config = mountedConfigs.get(key)
  if (!config) {
    config = scaleMovementConfig(base, mountSpeedMult(mount))
    mountedConfigs.set(key, config)
  }
  return config
}

/// Far enough that the player went somewhere, rather than the resting flush
/// that lands on the spot they already stopped at.
const PICKUP_CANCEL_DISTANCE = 0.2

function movedFar(
  from: Position,
  to: Position,
  threshold = PICKUP_CANCEL_DISTANCE
): boolean {
  const dx = shortestWrappedDeltaX(from.x, to.x)
  const dz = to.z - from.z
  return dx * dx + dz * dz > threshold * threshold
}

const FROZEN_STATES = new Set(['attack', 'dead', 'interact'])
/** Faster than the server so a remote replaying its trail catches up. */
const TRAIL_CATCH_UP_MULT = 1.5
/** Server ticks, so a long clip cannot grow the trail without bound. */
const MAX_TRAIL_POINTS = 200
const MAX_QUEUED_ATTACKS = 8

interface QueuedAttack {
  onStart?: () => void
  rotation?: number
}

interface TrailPoint {
  position: Position
  attacks?: QueuedAttack[]
}

function pushBoundedAttack(queue: QueuedAttack[], attack: QueuedAttack) {
  if (queue.length >= MAX_QUEUED_ATTACKS) queue.shift()?.onStart?.()
  queue.push(attack)
}

class PlayerStateManager {
  players = new SvelteMap<number, PlayerState>()

  heightManager: TerrainHeightManager | null = null

  /** Whether the player's current move is a sprint. */
  isSprinting(playerId: number): boolean {
    return this.targetSprinting.has(playerId)
  }

  isInterpolating(playerId: number): boolean {
    const position = this.players.get(playerId)?.position
    const target = this.targetPositions.get(playerId)
    return !!position && !!target && movedFar(position, target)
  }

  waterSurfaceAt: ((x: number, z: number) => number) | null = null
  hasWaterSurfaceData: ((x: number, z: number) => boolean) | null = null

  floatSurfaceY(
    mount: MountKind | null,
    x: number,
    z: number,
    fallbackY: number
  ): number | null {
    if (!mountFloats(mount)) return null
    return floatingSurfaceY({
      x,
      z,
      fallbackY,
      heightManager: this.heightManager,
      waterSurfaceAt: this.waterSurfaceAt,
      hasWaterSurfaceData: this.hasWaterSurfaceData,
    })
  }

  // Positions a remote passed while frozen in a clip, replayed in order once
  // it ends: heading straight for the latest one cuts corners through walls.
  private trails = new Map<number, TrailPoint[]>()

  // Attack animation duration in seconds (updated from actual animation data)
  attackAnimationDuration = 1.0

  // Remote player movement data (for acceleration/deceleration)
  private movementData = new SvelteMap<number, MovementState>()

  // Server-authoritative movement targets for each remote player.
  private targetPositions = new SvelteMap<number, Position>()

  // Server-authoritative target rotation for each remote player.
  private targetRotations = new SvelteMap<number, number>()
  // Only read inside the update loop — no reactivity needed.
  private targetSprinting = new Set<number>()

  // Queue for pending attacks while moving or mid-swing
  private attackQueue = new Map<number, QueuedAttack[]>()

  /** Flinch counters, kept apart from the player entries the movement loop
   *  rebuilds each frame. */
  hitCounters = new SvelteMap<number, number>()

  // Timestamp (performance.now()) when each player's attack animation started
  private attackStartTimes = new Map<number, number>()

  // Valhalla Charge legs, run on their own clock ahead of the walk.
  private dashes = new Map<number, ChargeDash>()

  private watched: {
    id: number
    playback: MovementPlayback
    sprinting?: boolean
  } | null = null

  watchMovement(id: number, update: MovePath | MoveProgress) {
    const player = this.players.get(id)
    if (
      !player ||
      FROZEN_STATES.has(player.state) ||
      this.trails.has(id) ||
      this.dashes.has(id)
    )
      return
    if (this.watched?.id !== id) {
      if ('status' in update) return
      this.watched = { id, playback: new MovementPlayback() }
      this.movementData.delete(id)
    }
    if (!this.watched.playback.accept(update)) return
    if ('status' in update && update.status !== 'moving') {
      this.watched = null
      this.setTargetPosition(id, update.position, update.rotation)
    }
  }

  private clearWatchPath(id: number) {
    if (this.watched?.id === id) this.watched = null
  }

  private trailStep: { rotation?: number; reachedAttacks?: QueuedAttack[] } = {}

  // Move remote players toward their target positions with acceleration/deceleration
  update(deltaTime: number) {
    const dt = deltaTime / 1000 // Convert to seconds
    const now = performance.now()

    // Check for attack animations that have finished
    let finishedAttacks: number[] | undefined
    this.attackStartTimes.forEach((startTime, playerId) => {
      const elapsed = (now - startTime) / 1000
      if (elapsed >= this.attackAnimationDuration) {
        ;(finishedAttacks ??= []).push(playerId)
      }
    })
    if (finishedAttacks) {
      for (const playerId of finishedAttacks) {
        this.attackStartTimes.delete(playerId)
        const p = this.players.get(playerId)
        if (p?.state !== 'attack') continue

        const next = this.shiftQueuedAttack(playerId)
        if (next) {
          this.executeAttack(playerId, next)
        } else {
          this.players.set(playerId, { ...p, state: 'idle' })
        }
      }
    }

    // Snapshot other-player store state once for the frame (torch lookup below).
    const otherPlayers = get(gameStore).otherPlayers

    // Update players
    this.targetPositions.forEach((targetPos, playerId) => {
      // Get current interpolated position or initialize from player position
      const currentPlayer = this.players.get(playerId)
      if (!currentPlayer) return

      const dash = this.dashes.get(playerId)
      if (dash) {
        this.advanceDash(playerId, dash, now, otherPlayers.get(playerId))
        return
      }

      const currentPos = currentPlayer.position
      const sprinting = this.targetSprinting.has(playerId)
      const other = otherPlayers.get(playerId)
      if (FROZEN_STATES.has(currentPlayer.state)) {
        const level = other?.floorLevel ?? 0
        const y =
          level < 0
            ? dungeonManager.liftGroundAt(-level, currentPos.x, currentPos.z)
            : null
        if (y !== null && y !== currentPos.y)
          this.players.set(playerId, {
            ...currentPlayer,
            position: { ...currentPos, y },
          })
        return
      }

      const mount = other?.mount ?? null
      const floor = other?.floorLevel ?? 0
      const hasTorch = isTorchItemDefId(other?.gear.off_hand)

      if (this.watched?.id === playerId) {
        const pose = this.watched.playback.sample()
        if (pose) {
          pose.position.y = this.groundY(
            mount,
            floor,
            pose.position,
            pose.position.y
          )
          const moving = pose.speed > 0
          const run =
            this.watched.sprinting ??
            pose.speed > movementConfigFor(mount, false).maxSpeed + 0.01
          this.players.set(playerId, {
            ...pose,
            state: moving ? 'moving' : 'idle',
            movementMode: moving
              ? getMovementMode(undefined, hasTorch, run)
              : undefined,
          })
          return
        }
      }

      const movementConfig = movementConfigFor(mount, sprinting)
      const trail = this.trails.get(playerId)
      if (trail) {
        const speed = movementConfig.maxSpeed * TRAIL_CATCH_UP_MULT
        const pos = { ...currentPos }
        const step = this.advanceAlongTrail(playerId, trail, pos, speed * dt)
        let rotation = step.rotation ?? currentPlayer.rotation
        pos.y = this.groundY(mount, floor, pos, currentPos.y)
        if (mount !== null)
          rotation = steerHorse(currentPlayer.rotation, rotation, dt).rotation
        const reached = step.reachedAttacks
        if (reached && reached.length > 0) {
          this.movementData.delete(playerId)
          if (!this.trails.has(playerId)) this.targetSprinting.delete(playerId)
          for (let i = 1; i < reached.length; i++) {
            this.enqueueAttack(playerId, reached[i])
          }
          this.executeAttack(playerId, reached[0], pos, rotation)
          return
        }
        // handleAttack reads the speed to queue swings until the remote stops.
        const running = this.movementData.get(playerId)
        if (running && this.trails.has(playerId)) running.currentSpeed = speed
        else
          this.movementData.set(
            playerId,
            initMovementState(pos, targetPos, speed)
          )
        this.players.set(playerId, {
          position: pos,
          state: 'moving',
          speed,
          rotation,
          movementMode: getMovementMode(undefined, hasTorch, sprinting),
        })
        return
      }

      // Get or initialize movement data
      let movement = this.movementData.get(playerId)
      const targetChanged = hasTargetChanged(movement, targetPos)

      if (targetChanged) {
        // New target - initialize movement from current position
        movement = initMovementState(
          currentPos,
          targetPos,
          movement?.currentSpeed ?? 0
        )
        this.movementData.set(playerId, movement)
      }

      // movement is guaranteed to be defined after above block
      if (!movement) return

      const mounted = mount !== null
      const result = calculateMovementStep(
        currentPos,
        movement,
        movementConfig,
        dt
      )

      if (mounted) {
        result.rotation = steerHorse(
          currentPlayer.rotation,
          this.targetRotations.get(playerId) ?? result.rotation,
          dt
        ).rotation
      }

      result.newPos.y = this.groundY(mount, floor, result.newPos, currentPos.y)

      // Update movement state
      movement.currentSpeed = result.newSpeed
      this.movementData.set(playerId, movement)

      // Update player
      // Since we skip movement update if player is already attacking,
      // currentState will just be based on whether they arrived
      const currentState = result.arrived ? 'idle' : 'moving'

      if (result.arrived) {
        if (sprinting) this.targetSprinting.delete(playerId)
        // Use server-authoritative rotation on arrival (handles face-only packets)
        const targetRotation = this.targetRotations.get(playerId)
        const arrivedRotation = mounted
          ? result.rotation
          : (targetRotation ?? currentPlayer?.rotation ?? result.rotation)
        const nextAttack = this.shiftQueuedAttack(playerId)
        if (nextAttack) {
          this.executeAttack(
            playerId,
            nextAttack,
            result.newPos,
            arrivedRotation
          )
        } else {
          this.players.set(playerId, {
            position: result.newPos,
            state: currentState,
            speed: 0,
            rotation: arrivedRotation,
            movementMode: undefined,
          })
        }
      } else {
        const movementMode = getMovementMode(
          movement.totalDistance,
          hasTorch,
          sprinting
        )

        this.players.set(playerId, {
          position: result.newPos,
          state: currentState,
          speed: result.newSpeed,
          rotation: result.rotation,
          movementMode,
        })
      }
    })
  }

  // calculateMovementStep only advances XZ and carries Y over, and the move
  // protocol has no per-waypoint Y, so the ground has to be resampled. Without
  // it a remote keeps the Y it entered the floor with, which reads as sinking
  // through dungeon and house stairs.
  private groundY(
    mount: MountKind | null,
    floor: number,
    pos: Position,
    fallbackY: number
  ): number {
    return (
      (floor === 0
        ? this.floatSurfaceY(mount, pos.x, pos.z, fallbackY)
        : null) ??
      entityGroundY(this.heightManager, floor, pos.x, pos.z, fallbackY)
    )
  }

  /** Walks `budget` metres of `trail` from `pos` (mutated in place), dropping
   *  points it reaches and pausing at any point with pinned attacks. */
  private advanceAlongTrail(
    playerId: number,
    trail: TrailPoint[],
    pos: Position,
    budget: number
  ): { rotation?: number; reachedAttacks?: QueuedAttack[] } {
    this.trailStep.rotation = undefined
    this.trailStep.reachedAttacks = undefined
    while (budget > 0 && trail.length > 0) {
      const next = trail[0]
      const dx = shortestWrappedDeltaX(pos.x, next.position.x)
      const dz = next.position.z - pos.z
      const distance = Math.sqrt(dx * dx + dz * dz)
      if (distance > 0) this.trailStep.rotation = Math.atan2(dx, dz)
      const t = distance <= budget ? 1 : budget / distance
      pos.x += dx * t
      pos.z += dz * t
      budget -= distance * t
      if (t === 1) {
        trail.shift()
        if (next.attacks && next.attacks.length > 0) {
          if (trail.length === 0) this.trails.delete(playerId)
          this.trailStep.reachedAttacks = next.attacks
          return this.trailStep
        }
      }
    }
    if (trail.length === 0) this.trails.delete(playerId)
    return this.trailStep
  }

  private extendTrail(playerId: number, from: Position, position: Position) {
    let trail = this.trails.get(playerId)
    const last = trail?.[trail.length - 1]?.position ?? from
    if (!movedFar(last, position, 0.01)) return
    if (!trail) this.trails.set(playerId, (trail = []))
    trail.push({ position: { ...position } })
    if (trail.length > MAX_TRAIL_POINTS) {
      const dropped = trail.shift()
      if (dropped?.attacks) {
        for (const attack of dropped.attacks) attack.onStart?.()
      }
    }
  }

  // Initialize remote player state with position and rotation
  initPlayer(playerId: number, position: Position, rotation: number) {
    this.resetPlayback(playerId)
    this.dashes.delete(playerId)
    this.trails.delete(playerId)
    this.targetPositions.set(playerId, { ...position })
    this.targetRotations.set(playerId, rotation)
    this.targetSprinting.delete(playerId)
    this.seedHitCounter(playerId)
    this.players.set(playerId, {
      position: { ...position },
      state: 'idle',
      speed: 0,
      rotation,
    })
    // A world snapshot can deliver the cast before the player.
    this.applyFishingPose(playerId)
  }

  applyFishingPose(playerId: number) {
    const pose = fishingPose(playerId)
    if (!pose) return
    this.setAuthoritativePose(playerId, pose.origin, pose.rotation)
    this.handleInteraction(playerId, FishingAnimationName.CAST, 0)
  }

  private enqueueAttack(playerId: number, attack: QueuedAttack) {
    let queue = this.attackQueue.get(playerId)
    if (!queue) {
      queue = []
      this.attackQueue.set(playerId, queue)
    }
    pushBoundedAttack(queue, attack)
  }

  private shiftQueuedAttack(playerId: number): QueuedAttack | undefined {
    const queue = this.attackQueue.get(playerId)
    if (!queue || queue.length === 0) return undefined
    const next = queue.shift()
    if (queue.length === 0) this.attackQueue.delete(playerId)
    return next
  }

  private hasPendingMove(playerId: number, player: PlayerState): boolean {
    if (this.trails.has(playerId)) return true
    const movement = this.movementData.get(playerId)
    if (movement && movement.currentSpeed > 0.01) return true
    const target = this.targetPositions.get(playerId)
    return (
      target !== undefined &&
      movedFar(player.position, target, MOVEMENT_CONFIG.arrivalThreshold)
    )
  }

  private resetPlayback(playerId: number) {
    this.clearWatchPath(playerId)
    const queue = this.attackQueue.get(playerId)
    if (queue) {
      this.attackQueue.delete(playerId)
      for (const attack of queue) attack.onStart?.()
    }
    const trail = this.trails.get(playerId)
    if (trail) {
      for (const point of trail) {
        if (!point.attacks) continue
        const attacks = point.attacks
        point.attacks = undefined
        for (const attack of attacks) attack.onStart?.()
      }
    }
  }

  // Clean up data for players that have left
  removePlayer(playerId: number) {
    this.resetPlayback(playerId)
    this.dashes.delete(playerId)
    this.players.delete(playerId)
    this.movementData.delete(playerId)
    this.targetPositions.delete(playerId)
    this.targetRotations.delete(playerId)
    this.targetSprinting.delete(playerId)
    this.trails.delete(playerId)
    this.attackStartTimes.delete(playerId)
    this.hitCounters.delete(playerId)
  }

  // Reset all data
  reset() {
    this.watched = null
    this.players.clear()
    this.movementData.clear()
    this.targetPositions.clear()
    this.targetRotations.clear()
    this.targetSprinting.clear()
    this.attackQueue.clear()
    this.trails.clear()
    this.dashes.clear()
    this.attackStartTimes.clear()
    this.hitCounters.clear()
  }

  /** Seed the key so per-player reads never fall back to the map-wide signal.
   *  Never overwrites: a reset count would read as a hit and fire the flinch. */
  private seedHitCounter(playerId: number) {
    if (!this.hitCounters.has(playerId)) this.hitCounters.set(playerId, 0)
  }

  /** Bump the flinch counter for a remote taking a blow. */
  handleHit(playerId: number) {
    if (!this.players.has(playerId)) return
    this.hitCounters.set(playerId, (this.hitCounters.get(playerId) ?? 0) + 1)
  }

  handleDead(playerId: number) {
    this.resetPlayback(playerId)
    this.targetSprinting.delete(playerId)
    const player = this.players.get(playerId)
    if (!player) return

    this.attackStartTimes.delete(playerId)
    this.players.set(playerId, {
      ...player,
      state: 'dead',
      speed: 0,
    })
  }

  handleRespawn(playerId: number, position: Position, rotation: number) {
    this.resetPlayback(playerId)
    this.dashes.delete(playerId)
    this.trails.delete(playerId)
    this.movementData.delete(playerId)
    this.attackStartTimes.delete(playerId)
    this.targetPositions.set(playerId, { ...position })
    this.targetRotations.set(playerId, rotation)
    this.targetSprinting.delete(playerId)
    this.players.set(playerId, {
      position: { ...position },
      state: 'idle',
      speed: 0,
      rotation,
    })
  }

  dashPlayer(charge: PlayerCharge) {
    const id = charge.player_id
    this.resetPlayback(id)
    this.trails.delete(id)
    this.attackStartTimes.delete(id)
    this.movementData.delete(id)
    this.targetPositions.set(id, { ...charge.position })
    this.targetRotations.set(id, charge.rotation)
    this.targetSprinting.add(id)
    const player = this.players.get(id)
    if (!player) return
    this.dashes.set(id, {
      from: { ...player.position },
      to: { ...charge.position },
      rotation: charge.rotation,
      startedAt: performance.now(),
      durationMs: charge.duration_ms,
    })
  }

  private advanceDash(
    playerId: number,
    dash: ChargeDash,
    now: number,
    other: { floorLevel?: number; mount?: MountKind | null } | undefined
  ) {
    const { position, speed, done } = chargeDashPose(dash, now)
    position.x = wrapWorldX(position.x)
    position.y = this.groundY(
      other?.mount ?? null,
      other?.floorLevel ?? 0,
      position,
      position.y
    )
    if (done) {
      this.dashes.delete(playerId)
      this.targetSprinting.delete(playerId)
    }
    this.players.set(playerId, {
      position,
      state: done ? 'idle' : 'moving',
      speed,
      rotation: dash.rotation,
      movementMode: done ? undefined : 'run',
    })
  }

  teleportPlayer(playerId: number, position: Position, rotation: number) {
    this.resetPlayback(playerId)
    this.dashes.delete(playerId)
    this.trails.delete(playerId)
    this.targetPositions.set(playerId, { ...position })
    this.targetRotations.set(playerId, rotation)
    this.seedHitCounter(playerId)
    this.targetSprinting.delete(playerId)
    this.movementData.delete(playerId)
    this.players.set(playerId, {
      position: { ...position },
      state: 'idle',
      speed: 0,
      rotation,
    })
  }

  handleInteraction(
    playerId: number,
    anim: string,
    offsetY: number,
    rotation?: number
  ) {
    const player = this.players.get(playerId)
    if (!player) return

    this.clearWatchPath(playerId)
    const newState: PlayerState = {
      ...player,
      state: 'interact',
      speed: 0,
      movementMode: undefined,
      interactionAnim: anim,
      interactionCounter: (player.interactionCounter ?? 0) + 1,
      interactOffsetY: offsetY,
    }
    if (rotation !== undefined) {
      newState.rotation = rotation
      this.targetRotations.set(playerId, rotation)
    }
    this.players.set(playerId, newState)
  }

  setAuthoritativePose(playerId: number, position: Position, rotation: number) {
    const player = this.players.get(playerId)
    if (!player) return
    this.resetPlayback(playerId)
    this.trails.delete(playerId)
    this.movementData.delete(playerId)
    this.targetSprinting.delete(playerId)
    this.targetPositions.set(playerId, { ...position })
    this.targetRotations.set(playerId, rotation)
    this.players.set(playerId, {
      ...player,
      position: { ...position },
      rotation,
      speed: 0,
    })
  }

  /** A remote's one-shot interact clip ended. A finished fishing cast hands
   *  over to the looping fishing idle; anything else drops back to idle. */
  handleInteractionFinished(playerId: number) {
    const player = this.players.get(playerId)
    if (player?.state !== 'interact') return
    if (player.interactionAnim === FishingAnimationName.CAST) {
      this.handleInteraction(playerId, FishingAnimationName.IDLE, 0)
    } else {
      this.handleStopInteraction(playerId)
    }
  }

  handleStopInteraction(playerId: number) {
    const player = this.players.get(playerId)
    if (!player || player.state !== 'interact') return

    // A seated player stands up first; that clip's finish lands back here.
    if (player.interactionAnim === SitAnimationName.SIT) {
      this.handleInteraction(
        playerId,
        SitAnimationName.SIT_TO_STAND,
        player.interactOffsetY ?? 0
      )
      return
    }

    this.players.set(playerId, {
      ...player,
      state: 'idle',
      interactionAnim: undefined,
      interactOffsetY: undefined,
    })
  }

  handleAttack(playerId: number, onStart?: () => void): boolean {
    const player = this.players.get(playerId)
    if (!player) return false

    this.clearWatchPath(playerId)
    const attack: QueuedAttack = {
      onStart,
      rotation: this.targetRotations.get(playerId),
    }

    const trail = this.trails.get(playerId)
    if (trail && trail.length > 0) {
      const tail = trail[trail.length - 1]
      pushBoundedAttack((tail.attacks ??= []), attack)
      return true
    }

    if (
      this.hasPendingMove(playerId, player) ||
      player.state === 'attack' ||
      this.attackQueue.has(playerId)
    ) {
      this.enqueueAttack(playerId, attack)
    } else {
      this.executeAttack(playerId, attack)
    }
    return true
  }

  setTargetPosition(
    playerId: number,
    targetPosition: Position,
    rotation: number,
    sprinting = false
  ) {
    if (this.watched?.id === playerId) this.watched.sprinting = sprinting
    const player = this.players.get(playerId)
    const pinAttackTrail =
      player !== undefined &&
      !FROZEN_STATES.has(player.state) &&
      !this.trails.has(playerId) &&
      this.attackQueue.has(playerId)
    const clearingSprint = !sprinting && this.targetSprinting.has(playerId)
    const prevTarget =
      pinAttackTrail || clearingSprint
        ? this.targetPositions.get(playerId)
        : undefined
    const positionChanged =
      !prevTarget || movedFar(prevTarget, targetPosition, 0.01)
    if (player) {
      // If a move arrives while attacks are queued at the previous walk target,
      // pin that target into the trail first so those swings play at their own
      // spot before walking on.
      if (pinAttackTrail && prevTarget && positionChanged) {
        const attacks = this.attackQueue.get(playerId)!
        this.attackQueue.delete(playerId)
        this.trails.set(playerId, [{ position: { ...prevTarget }, attacks }])
      }

      if (FROZEN_STATES.has(player.state) || this.trails.has(playerId)) {
        this.extendTrail(playerId, player.position, targetPosition)
      }
    }

    // The picker's own client drops the crouch the moment it moves, so a move
    // that actually goes somewhere ends it here too — otherwise the remote
    // stays frozen for the rest of a clip the picker already abandoned. Held
    // poses (bench, forge) are left to their StopInteraction. The distance
    // gate ignores the resting flush sent when the walk to the item ends.
    if (
      player?.state === 'interact' &&
      player.interactionAnim === 'pickup' &&
      movedFar(player.position, targetPosition)
    ) {
      this.handleStopInteraction(playerId)
    }

    this.targetPositions.set(playerId, { ...targetPosition })
    this.targetRotations.set(playerId, rotation)
    if (sprinting) {
      this.targetSprinting.add(playerId)
    } else if (clearingSprint && positionChanged) {
      this.targetSprinting.delete(playerId)
    }
  }

  private executeAttack(
    playerId: number,
    attack?: QueuedAttack,
    arrivedPos?: Position,
    fallbackRotation?: number
  ) {
    const player = this.players.get(playerId)
    if (!player) {
      attack?.onStart?.()
      return
    }

    const rotation =
      attack?.rotation ??
      this.targetRotations.get(playerId) ??
      fallbackRotation ??
      player.rotation

    // Set state to attack and record start time for update() to check
    this.players.set(playerId, {
      ...player,
      ...(arrivedPos
        ? { position: arrivedPos, speed: 0, movementMode: undefined }
        : {}),
      state: 'attack',
      rotation,
      attackCounter: (player.attackCounter ?? 0) + 1,
    })
    this.attackStartTimes.set(playerId, performance.now())
    attack?.onStart?.()
  }
}

export const remotePlayerManager = hmrSingleton(
  'remotePlayerManager',
  () => new PlayerStateManager()
)

import type { ClickIntent } from '../../../managers/inputHandler'
import type { WallDirection } from '../../../utils/house-geometry'
import type {
  MovementState,
  PlayerState,
  Position,
} from '../../../utils/movementUtils'
import {
  buildIdleAfterInteract,
  buildInteractState,
  buildPickupState,
} from '../player-state-builders'

type InteractIntent = Extract<ClickIntent, { type: 'interact_object' }>

interface BeginObjectInteractionInput {
  intent: InteractIntent
  previousPlayerState: PlayerState
  cancelCombat: () => void
}

export interface BeginObjectInteractionOutcome {
  playerRotation: number
  nextPlayerState: PlayerState
}

export function beginObjectInteraction({
  intent,
  previousPlayerState,
  cancelCombat,
}: BeginObjectInteractionInput): BeginObjectInteractionOutcome {
  cancelCombat()

  return {
    playerRotation: intent.rotation,
    nextPlayerState: buildInteractState(
      previousPlayerState,
      intent.position,
      intent.rotation,
      intent.interaction,
      intent.interactOffset?.y ?? 0
    ),
  }
}

export function exitObjectInteraction(
  previousPlayerState: PlayerState
): PlayerState {
  return buildIdleAfterInteract(previousPlayerState)
}

// ───────────────────────────────────────────────────────────────────────────
// Pickup enter transition
// ───────────────────────────────────────────────────────────────────────────

interface BeginPickupInput {
  instanceId: number
  previousPlayerState: PlayerState
  hasGroundItem: (instanceId: number) => boolean
  beginPickup: (instanceId: number) => void
  cancelCombat: () => void
}

export type BeginPickupOutcome =
  | { kind: 'ignored' }
  | {
      kind: 'started'
      pendingPickupInstanceId: number
      isMoving: false
      movementTarget: Position | null
      movementState: MovementState | null
      currentSpeed: 0
      nextPlayerState: PlayerState
    }

export function beginPickupInteraction({
  instanceId,
  previousPlayerState,
  hasGroundItem,
  beginPickup,
  cancelCombat,
}: BeginPickupInput): BeginPickupOutcome {
  if (previousPlayerState.state === 'dead') return { kind: 'ignored' }
  if (!hasGroundItem(instanceId)) return { kind: 'ignored' }

  beginPickup(instanceId)
  cancelCombat()

  return {
    kind: 'started',
    pendingPickupInstanceId: instanceId,
    isMoving: false,
    movementTarget: null,
    movementState: null,
    currentSpeed: 0,
    nextPlayerState: buildPickupState(previousPlayerState),
  }
}

// ───────────────────────────────────────────────────────────────────────────
// Pickup grab / finish / exit
// ───────────────────────────────────────────────────────────────────────────

export function shouldFinishPendingPickup(
  pendingPickupInstanceId: number | null,
  playerState: PlayerState
): boolean {
  return (
    pendingPickupInstanceId !== null &&
    (playerState.state !== 'interact' ||
      playerState.interactionAnim !== 'pickup')
  )
}

export function finishPendingPickup(
  pendingPickupInstanceId: number | null,
  finishPickup: (instanceId: number) => void
): number | null {
  if (pendingPickupInstanceId === null) return null
  finishPickup(pendingPickupInstanceId)
  return null
}

interface PickupGrabActions {
  setInHand: (instanceId: number) => void
  remove: (instanceId: number) => void
  sendPickupItem: (instanceId: number) => void
  sendPickupNearbyItems: () => void
}

export function handlePickupGrab(
  pendingPickupInstanceId: number | null,
  actions: PickupGrabActions,
  pickupNearby = false
): void {
  if (pendingPickupInstanceId === null) return
  actions.setInHand(pendingPickupInstanceId)
  if (pendingPickupInstanceId < 0) {
    actions.remove(pendingPickupInstanceId)
    return
  }
  if (pickupNearby) actions.sendPickupNearbyItems()
  else actions.sendPickupItem(pendingPickupInstanceId)
}

export type ExitPickupInteractionOutcome =
  | { kind: 'ignored' }
  | { kind: 'exited'; nextPlayerState: PlayerState }

export function exitPickupInteraction(
  previousPlayerState: PlayerState
): ExitPickupInteractionOutcome {
  if (
    previousPlayerState.state !== 'interact' ||
    previousPlayerState.interactionAnim !== 'pickup'
  ) {
    return { kind: 'ignored' }
  }

  return {
    kind: 'exited',
    nextPlayerState: buildIdleAfterInteract(previousPlayerState),
  }
}

// ───────────────────────────────────────────────────────────────────────────
// Interact key (E) — door toggle on nearby door
// ───────────────────────────────────────────────────────────────────────────

interface DoorToggleTarget {
  houseId: string
  roomIndex: number
  wallDir: WallDirection
  segmentIndex: number
}

interface HandleInteractKeyInput {
  currentPlayer: {
    health: number
    position: Position
  } | null
  consumeInteract: () => boolean
  findNearestDoor: (
    x: number,
    z: number,
    y: number,
    range: number
  ) => DoorToggleTarget | null
  /** Placed-object door within reach, tried when no house door is. */
  toggleNearestObjectDoor?: (position: Position, range: number) => boolean
  /** Runs when no door is in reach; returns whether an item action ran. */
  pickupNearby?: () => boolean
  sendToggleDoor: (
    houseId: string,
    roomIndex: number,
    wallDir: WallDirection,
    segmentIndex: number
  ) => void
}

export function handleInteractKey({
  currentPlayer,
  consumeInteract,
  findNearestDoor,
  sendToggleDoor,
  toggleNearestObjectDoor,
  pickupNearby,
}: HandleInteractKeyInput): boolean {
  if (!currentPlayer || currentPlayer.health <= 0) return false
  if (!consumeInteract()) return false

  const door = findNearestDoor(
    currentPlayer.position.x,
    currentPlayer.position.z,
    currentPlayer.position.y,
    2.0
  )
  if (!door) {
    if (toggleNearestObjectDoor?.(currentPlayer.position, 2.0)) return true
    return pickupNearby?.() ?? false
  }

  sendToggleDoor(door.houseId, door.roomIndex, door.wallDir, door.segmentIndex)
  return true
}

// ───────────────────────────────────────────────────────────────────────────
// Interaction exit classification (what, if anything, to exit before moving)
// ───────────────────────────────────────────────────────────────────────────

export type InteractionExitKind = 'none' | 'pickup' | 'object'

export function getInteractionExitKind(
  playerState: PlayerState
): InteractionExitKind {
  if (playerState.state !== 'interact') return 'none'
  return playerState.interactionAnim === 'pickup' ? 'pickup' : 'object'
}

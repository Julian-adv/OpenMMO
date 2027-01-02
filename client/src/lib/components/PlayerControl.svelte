<script lang="ts">
  import type { PlayerCharge, PlayerInteraction } from '../network/networkTypes'
  import {
    holdBackwardStopPosition,
    ServerMovement,
  } from './player-control/server-movement'
  import { MonsterChase } from './player-control/monster-chase'
  import {
    registerWatchClickHandler,
    setWatchMarker,
    watchMode,
    watchedPlayerId,
  } from '../stores/watchStore'
  import { syncOwnFloor, ownPlayerFloor } from '../network/ownFloor'
  import { translate } from '../i18n'
  import { onDestroy, onMount } from 'svelte'
  import { GUARD_CAPTAIN, openImpound } from '../stores/impoundStore'
  import { isMaidManager, npcNameById } from '../data/traderDefs'
  import { BLESSER } from '../stores/bookmarkStore'
  import {
    followTarget,
    stopFollowing,
    toggleFollow,
  } from '../stores/followStore'
  import { watchDuty } from '../stores/watchDutyStore'
  import {
    inspectionTargeting,
    cancelInspection,
    takeInspectionTarget,
  } from '../stores/inspectionStore'
  import {
    myFishing,
    fishingTargeting,
    cancelFishingTargeting,
  } from '../stores/fishingStore'
  import { landscapingMode } from '../stores/landscapingStore'
  import { partyRoster, canInviteToParty } from '../stores/partyStore'
  import {
    estateFurnitureEditorActive,
    estateFurniturePlacementMode,
    estateFurnitureSelectionMode,
  } from '../stores/estateFurniturePlacementStore'
  import { useThrelte } from '@threlte/core'
  import * as THREE from 'three'
  import {
    gameStore,
    hoverTarget,
    addChatMessage,
    localHeldInPlace,
    reportSkillFailure,
    type LocalPlayer,
  } from '../stores/gameStore'
  import { travelDestination } from '../stores/travelStore'
  import {
    planTravelLeg,
    travelDistance,
    type TravelDestination,
  } from '../utils/autoTravel'
  import { networkManager } from '../network/socket'
  import { reportAttackRejected } from '../network/messageHandlers'
  import { monsterManager } from '../managers/monsterManager'
  import { remotePlayerManager } from '../managers/remotePlayerManager'
  import {
    groundItemManager,
    type GroundItemData,
  } from '../managers/groundItemManager'
  import { combatController } from '../managers/combatController'
  import {
    daggerSkillState,
    daggerSkillCasts,
    clearDaggerCast,
  } from '../stores/daggerSkillStore'
  import { DAGGER_SKILL } from '../data/daggerSkill'
  import {
    abilityEquipmentAllowed,
    AUSCULTATION,
    FISHING,
    isAbilityAvailable,
    VALHALLA_CHARGE,
  } from '../data/abilities'
  import { beginAbility, isAbilityPending } from '../stores/abilityStore'
  import {
    cancelChargeTargeting,
    chargeDashPose,
    chargeTargeting,
    type ChargeDash,
  } from '../stores/chargeStrikeStore'
  import { kickCamera } from '../effects/camera-kick'
  import {
    playPropSound,
    preloadFishingSounds,
    preloadBowSounds,
    preloadLevelUpSound,
    preloadPropSounds,
    preloadMonsterSounds,
    preloadPlayerDeathSounds,
    preloadPlayerHurtSounds,
    preloadSwordHitSound,
    preloadSwordMissSound,
  } from '../managers/sfxManager'
  import { preloadMonsterSkillSounds } from '../effects/monster-skills'
  import {
    inputHandler,
    hoverTargetKey,
    pickNextMonsterTarget,
    type ClickIntent,
    type HoverTarget,
  } from '../managers/inputHandler'
  import { getNpcCapabilities } from '../data/traderDefs'
  import { tipHatManager } from '../managers/tipHatManager'
  import { mealManager } from '../managers/mealManager'
  import { replacedMealBuff } from '../data/debuffPresentation'
  import { activeDebuffs } from '../stores/debuffStore'
  import { staggerRadius, staggerTarget } from './player-control/stagger'
  import { tipHatDialog } from '../stores/tipHatStore'
  import {
    npcContextMenu,
    requestChatFocus,
    type NpcMenuEntry,
  } from '../stores/npcMenuStore'
  import {
    mapEditorMode,
    housingEditorMode,
    cameraRotationEnabled,
    teleportLoading,
  } from '../stores/debugStore'
  import {
    canCarryOne,
    localTorchEquipped,
    inventoryStore,
    outOfAmmo,
  } from '../stores/inventoryStore'
  import { hungerState, SPRINT_MIN_SATIATION } from '../stores/hungerStore'
  import { skillsStore } from '../stores/skillsStore'
  import {
    getItemDef,
    GROUND_BUNDLE_ID,
    isRangedWeapon,
    weaponAttackIntervalMs,
    weaponRangeMeters,
    coversEyes,
  } from '../data/itemDefs'
  import { type Position, type PlayerState } from '../utils/movementUtils'
  import { isMounted } from '../utils/mounts'
  import type { TerrainHeightManager } from '../managers/terrainHeightManager'
  import {
    playerInsideHouseId,
    playerVisualFloorLevel,
  } from '../stores/housingStore'
  import { currentDungeonDepth } from '../stores/dungeonStore'
  import {
    dungeonManager,
    type PendingPropAction,
  } from '../managers/dungeonManager'
  import { housingManager } from '../managers/housingManager'
  import {
    doorwaySides,
    findNearestObjectDoor,
    objectDoorwayOf,
  } from '../stores/objectDoorStore'
  import { dungeonDoorId, houseDoorId } from '../network/doorId'
  import {
    wallApproachPositions,
    type ClosedHouseDoor,
  } from '../managers/housing-queries'
  import {
    MINING_SWING_IMPACT_MS,
    MINING_SWING_MS,
    PROP_SWING_IMPACT_MS,
  } from '../data/combatTiming'
  import { noteMiningSwing, PICKAXE_ITEMS } from '../stores/miningStore'
  import {
    DUNGEON_DOOR_APPROACH,
    HOUSE_DOOR_APPROACH,
    NPC_TRADE_APPROACH,
    approachForInteraction,
    PICKUP_APPROACH,
    PROP_APPROACH,
    CART_PUSH_APPROACH,
    LIFT_APPROACH,
    LIFT_LEVER_REACH,
    CRYSTAL_REACH,
    ALTAR_APPROACH,
    OBJECT_DOOR_APPROACH,
    STALL_TRADE_APPROACH,
    TIP_HAT_APPROACH,
  } from '../data/approachRanges'
  import {
    fishing_is_stern_cast,
    max_cast_distance_m,
    passability_goal_floor_at,
  } from '../wasm/onlinerpg_shared'
  import { derived, get } from 'svelte/store'
  import { sprintRequested } from '../stores/movementSettings'
  import { getCameraYaw } from '../utils/camera-view'
  import { createPlayerPhysics } from './player-control/player-physics'
  import { subscribePlayerNetworkEvents } from './player-control/player-network-events'
  import type {
    PlayerControlEvent,
    PlayerControlUpdateOptions,
  } from './player-control/events'
  import {
    projectPlayerState,
    projectStoppedPlayerState,
    shouldEmitProjectedPlayerState,
  } from './player-control/fsm/projection'
  import { prepareMoveRequest } from './player-control/fsm/move-request'
  import { KeyboardDirectionSender } from './player-control/keyboard-direction'
  import {
    dispatchPlayerControlEvent as dispatchQueuedPlayerControlEvent,
    createCanvasIntentEvent,
    type PlayerControlEventActions,
  } from './player-control/fsm/events'
  import { worldView } from '../network/worldView'
  import {
    transitionToDeadState,
    transitionToRespawnedState,
  } from './player-control/fsm/lifecycle'
  import {
    exitPickupInteraction as buildExitPickupInteraction,
    handlePickupGrab,
    beginPickupInteraction,
    beginObjectInteraction,
    exitObjectInteraction as buildExitObjectInteraction,
    handleInteractKey,
    getInteractionExitKind,
  } from './player-control/fsm/interaction'
  import {
    planApproach,
    resolveApproach,
    type ApproachSpec,
    type PendingApproach,
    type RouteQuality,
  } from './player-control/fsm/approach'

  import {
    beginAttack,
    ensureAttackState,
    transitionAttackToIdle,
  } from './player-control/fsm/combat'
  import {
    buildAttackState,
    buildInteractState,
  } from './player-control/player-state-builders'
  import type {
    MovingControlState,
    PickingUpControlState,
    PlayerControlStateName,
  } from './player-control/fsm/control-state'
  import { createLocalPlayerControlMachine } from './player-control/fsm/state-definitions'
  import { shortestWrappedDeltaX, wrapWorldX } from '../terrain/world-wrap'
  import {
    familyInfo,
    FAMILY_RANK_HEAD,
    MERGER_OFFICIANT,
    mergerPledgeOpen,
  } from '../stores/familyStore'
  import {
    emoteRequest,
    emoteStopRequest,
    localEmoteAnim,
    HELD_EMOTE_ANIMS,
    isEmoteAnim,
    isSelfEndingEmote,
    REFUSE_PICKUP_ANIM,
  } from '../stores/emoteStore'
  import { respawnPoseRequest } from '../stores/respawnPoseStore'
  import {
    AID_COT,
    accountCharacterIds,
    SHELTER_ACCESS,
    shelterAccessKey,
  } from '../stores/respawnStore'
  import { estateChests } from '../stores/estateFurnitureStore'
  import { openPawnshop } from '../stores/pawnshopStore'
  import { objectManager } from '../managers/objectManager'
  import { SitAnimationName } from '../types/animations'

  interface Props {
    onStateChange: (state: PlayerState) => void
    camera: THREE.Camera
    heightManager: TerrainHeightManager
    groundMeshes: THREE.Object3D[]
    groundItemMeshes: THREE.Object3D[]
    tipHatMeshes: THREE.Object3D[]
    stallMeshes: THREE.Object3D[]
    mealMeshes: THREE.Object3D[]
    monsterMeshes: THREE.Group[]
    /** Invisible bind-pose boxes, one per monster — the 20 Hz hover raycast
     *  tests these instead of the skinned triangles. */
    monsterHoverMeshes: THREE.Group[]
    npcMeshes?: THREE.Object3D[]
    playerMeshes?: THREE.Object3D[]
    /** Invisible boxes, one per remote player, for the hover raycast. */
    playerHoverMeshes?: THREE.Object3D[]
    doorMeshes: THREE.Object3D[]
    objectMeshes: THREE.Object3D[]
    propMeshes: THREE.Object3D[]
    attackCooldown?: number
    /** Baked water surface height at a world XZ (for fishing cast detection). */
    waterSurfaceAt?: (x: number, z: number) => number
  }

  let {
    onStateChange,
    camera,
    heightManager,
    groundMeshes,
    groundItemMeshes,
    tipHatMeshes,
    stallMeshes,
    mealMeshes,
    monsterMeshes,
    monsterHoverMeshes,
    npcMeshes = [],
    playerMeshes = [],
    playerHoverMeshes = [],
    doorMeshes,
    objectMeshes,
    propMeshes,
    attackCooldown,
    waterSurfaceAt,
  }: Props = $props()

  let currentPlayer = $state<LocalPlayer | null>(null)
  let officialPosition: Position | null = null
  const serverMovement = new ServerMovement(
    () => networkManager.nextMoveRequestId(),
    (goal) =>
      networkManager.sendMoveGoal(
        goal,
        currentPlayer
          ? [currentPlayer.position.x, currentPlayer.position.z]
          : null
      ),
    (requestId) => networkManager.sendMoveStop(requestId),
    (input) => networkManager.sendMoveDirection(input)
  )

  const { renderer } = useThrelte()

  const { isMovementBlocked } = createPlayerPhysics({
    getPassabilityFloor: currentPassabilityFloor,
  })

  let clickSprinting = false
  let autoTravelTarget: TravelDestination | null = null
  let travelPlayerId: number | null = null
  let travelProgressPosition: TravelDestination | null = null
  let travelStalledMs = 0
  let travelPlanCooldownMs = 0

  function cancelAutoTravel(message?: string) {
    if (!autoTravelTarget) return
    travelDestination.set(null)
    if (message) addChatMessage({ text: message, sender: 'system' })
  }

  /** How close a follower keeps, and how far the leader moves before the
   *  follower sets out again. */
  const FOLLOW_GAP_M = 2.5
  const FOLLOW_REPLAN_M = 1.5
  /** Beyond this the follower sprints to catch up; inside it they keep the
   *  leader's own pace, walking or sprinting as the leader does. */
  const FOLLOW_SPRINT_GAP_M = 8
  /** Frames out of sight before a follow gives up (about three seconds). */
  const FOLLOW_LOST_FRAMES = 180
  let followed: { id: number; name: string } | null = null
  let followedTo: { x: number; z: number } | null = null
  let followLostFrames = 0
  onDestroy(
    followTarget.subscribe((target) => {
      followed = target
      followedTo = null
      followLostFrames = 0
    })
  )

  function updateFollow() {
    const target = followed
    if (!target) return
    if (!currentPlayer || currentPlayer.health <= 0)
      return stopFollowing('follow.stopped')
    const leader = remotePlayerManager.players.get(target.id)
    if (!leader) {
      followLostFrames += 1
      if (followLostFrames > FOLLOW_LOST_FRAMES) stopFollowing('follow.lost')
      return
    }
    followLostFrames = 0
    const here = currentPlayer.position
    const there = leader.position
    const dx = here.x - there.x
    const dz = here.z - there.z
    const gap = Math.hypot(dx, dz)
    if (gap <= FOLLOW_GAP_M) return
    if (
      followedTo &&
      Math.hypot(followedTo.x - there.x, followedTo.z - there.z) <
        FOLLOW_REPLAN_M
    )
      return
    followedTo = { x: there.x, z: there.z }
    const short = (FOLLOW_GAP_M - 0.5) / gap
    handleClickToMove(
      { x: there.x + dx * short, y: there.y, z: there.z + dz * short },
      {
        following: true,
        sprinting:
          gap > FOLLOW_SPRINT_GAP_M ||
          remotePlayerManager.isSprinting(target.id),
      }
    )
  }

  function updateAutoTravel(deltaTime: number) {
    if (!autoTravelTarget) return
    if (
      !currentPlayer ||
      currentPlayer.health <= 0 ||
      $currentDungeonDepth > 0 ||
      $playerVisualFloorLevel > 0 ||
      $playerInsideHouseId !== null ||
      inputHandler.hasKeysPressed
    ) {
      cancelAutoTravel()
      return
    }
    if (getInteractionExitKind(playerState) !== 'none') return
    travelPlanCooldownMs = Math.max(0, travelPlanCooldownMs - deltaTime)
    const position = currentPlayer.position
    if (
      !travelProgressPosition ||
      travelDistance(travelProgressPosition, position) > 0.5
    ) {
      travelProgressPosition = { x: position.x, z: position.z }
      travelStalledMs = 0
    } else {
      travelStalledMs += Math.min(deltaTime, 100)
    }
    if (travelStalledMs > 15_000) {
      cancelAutoTravel(translate('travel.unavailable'))
      return
    }
    if (serverMovement.active || travelPlanCooldownMs > 0) return
    travelPlanCooldownMs = 500
    const leg = planTravelLeg(position, autoTravelTarget, (x, z) =>
      heightManager.hasHeightData(x, z)
    )
    if (leg.kind === 'waiting') return
    if (leg.kind === 'arrived') {
      cancelAutoTravel(translate('travel.arrived'))
      return
    }
    if (leg.kind === 'blocked') {
      cancelAutoTravel(translate('travel.noRoute'))
      return
    }
    startServerMove({ ...leg.target, y: position.y }, null, true)
  }

  function sprintAvailable(): boolean {
    return ($hungerState?.satiation ?? 0) > SPRINT_MIN_SATIATION
  }

  function isSprintingNow(): boolean {
    if (!sprintAvailable()) return false
    const state = playerControlMachine?.stateName
    const moving = state === 'moving'
    // Combat chase runs (see getMovementMode) — at sprint speed, or a fleeing
    // monster outruns the player. Same satiation gate and cost as sprint.
    if (combatController.isInCombat && moving) return true
    if (clickSprinting && moving) return true
    return inputHandler.isSprintRequested && inputHandler.hasKeysPressed
  }

  // Character rotation and current speed
  let playerRotation = $state(0)
  let currentSpeed = $state(0)

  const STAND_UP_DURATION = 300 // ms, matches animation crossfade duration
  let standUpTimer: ReturnType<typeof setTimeout> | null = null

  function clearStandUpTimer() {
    if (!standUpTimer) return
    clearTimeout(standUpTimer)
    standUpTimer = null
  }

  let pendingExit: (() => void) | null = null
  let interactionRevision = 0

  // Prop-break swing: when the player reaches a clicked barrel/crate, swing the
  // sword once and break it at the contact frame, then drop back to idle after
  // the follow-through.
  const PROP_SWING_RETURN_MS = 1000
  let propSwingCounter = 0
  let propBreakTimer: ReturnType<typeof setTimeout> | null = null
  let propSwingIdleTimer: ReturnType<typeof setTimeout> | null = null
  let doorInteractionRetryTimer: ReturnType<typeof setTimeout> | null = null

  function clearDoorInteractionRetry() {
    if (!doorInteractionRetryTimer) return
    clearTimeout(doorInteractionRetryTimer)
    doorInteractionRetryTimer = null
  }

  /** Drop timers and input left over from before a teleport. */
  function abandonLocalActions() {
    clearStandUpTimer()
    clearPropSwingTimers()
    clearDoorInteractionRetry()
    inputHandler.clearTransientInput()
    currentSpeed = 0
    clickSprinting = false
  }

  let miningSwingTimer: ReturnType<typeof setInterval> | null = null
  onDestroy(networkManager.miningEnded.on(stopMining))

  function clearPropSwingTimers() {
    if (propBreakTimer) {
      clearTimeout(propBreakTimer)
      propBreakTimer = null
    }
    if (propSwingIdleTimer) {
      clearTimeout(propSwingIdleTimer)
      propSwingIdleTimer = null
    }
  }

  function enqueuePlayerControlEvent(event: PlayerControlEvent) {
    playerControlMachine.enqueueEvent(event)
  }

  function finishPendingPickup() {
    const p = pickingUpState()
    if (p) groundItemManager.finishPickup(p.pendingPickupInstanceId)
  }

  function exitPickupInteraction() {
    const transition = buildExitPickupInteraction(playerState)
    if (transition.kind === 'ignored') {
      if (playerControlMachine.stateName === 'picking_up') transitionTo('idle')
      return
    }

    setPlayerState(transition.nextPlayerState)
    transitionTo('idle')
  }

  function onInteractionFinished() {
    // A one-shot emote ends itself; notify so the server drops the stored
    // pose and remotes clear it. Held poses (bench, forge) stay until the
    // player moves, and pickup has its own exit below.
    if (playerState.state !== 'interact') return exitPickupInteraction()
    const anim = playerState.interactionAnim ?? ''
    if (isSelfEndingEmote(anim)) {
      exitObjectInteraction()
    } else if (anim === SitAnimationName.SIT_TO_STAND) {
      const exit = pendingExit
      pendingExit = null
      completeObjectExit(true)
      exit?.()
    } else {
      exitPickupInteraction()
    }
  }

  function onPickupGrab() {
    const p = pickingUpState()
    if (!p) return
    handlePickupGrab(
      p.pendingPickupInstanceId,
      {
        setInHand: (id) => groundItemManager.setInHand(id),
        remove: (id) => groundItemManager.remove(id),
        sendPickupItem: (id) => networkManager.sendPickupItem(id),
        sendPickupNearbyItems: () => networkManager.sendPickupNearbyItems(),
      },
      p.pickupNearby
    )
  }

  function exitObjectInteraction(notify = true, then?: () => void) {
    interactionRevision++
    const anim =
      playerState.state === 'interact' ? playerState.interactionAnim : undefined
    if (anim === SitAnimationName.SIT_TO_STAND) {
      pendingExit = then ?? null
      return
    }
    if (notify && anim === SitAnimationName.SIT) {
      setPlayerState(
        buildInteractState(
          playerState,
          playerState.position,
          playerState.rotation,
          SitAnimationName.SIT_TO_STAND,
          playerState.interactOffsetY ?? 0
        )
      )
      pendingExit = then ?? null
      return
    }
    completeObjectExit(notify)
    then?.()
  }

  function completeObjectExit(notify: boolean) {
    setPlayerState(buildExitObjectInteraction(playerState))
    transitionTo('idle')
    if (notify) networkManager.sendStopInteraction()
  }

  function stopMovement() {
    const approach = movingState()?.approach ?? null
    serverMovement.clear()
    clearStandUpTimer()
    currentSpeed = 0
    clickSprinting = false
    // Resolve the walk-up action after entering idle.
    transitionTo('idle')
    updatePlayerState()
    if (
      approach &&
      currentPlayer &&
      currentPlayer.health > 0 &&
      resolveApproach(
        approach,
        currentPlayer.position,
        get(currentDungeonDepth)
      )
    ) {
      approach.act()
    }
  }

  // Explicitly drive the machine's owned state to a data-less state. The machine
  // no longer derives its state name from flags — callers transition at the real
  // decision points. Stateful transitions (moving/picking_up) carry their data.
  function transitionTo(
    name: Exclude<PlayerControlStateName, 'moving' | 'picking_up'>
  ) {
    playerControlMachine.transition({ name })
  }

  // `isMoving` is no longer a stored flag: being in motion IS being in the
  // moving/keyboard_moving state. Derive it from the machine's owned state.
  function isMovingNow(): boolean {
    const name = playerControlMachine.stateName
    return (name === 'moving' || name === 'keyboard_moving') && currentSpeed > 0
  }

  // Narrowed views of the machine's owned state, for reading/mutating the data
  // the active state holds. Null when not in that state.
  function movingState(): MovingControlState | null {
    const s = playerControlMachine.state
    return s.name === 'moving' ? s : null
  }
  function pickingUpState(): PickingUpControlState | null {
    const s = playerControlMachine.state
    return s.name === 'picking_up' ? s : null
  }

  function stopAndFace(rotation: number) {
    if (serverHoldsPosition()) return
    serverMovement.clear()
    networkManager.sendPlayerFace(rotation)
  }

  const keyboardSender = new KeyboardDirectionSender(
    (input) => serverMovement.direction(input),
    () => serverMovement.clear()
  )

  function writePlayerPosition(position: Position, rotation: number) {
    const wrappedX = wrapWorldX(position.x)
    gameStore.update((state) => {
      if (state.currentPlayer) {
        state.currentPlayer.position.set(wrappedX, position.y, position.z)
        state.currentPlayer.rotation = rotation
      }
      return state
    })
  }

  // Current player state
  let playerState = $state<PlayerState>({
    state: 'idle',
    speed: 0,
    rotation: 0,
    position: { x: 0, y: 0, z: 0 },
  })

  /** Turn to face a world point (rotation only; nothing is emitted). */
  function faceTowards(x: number, z: number) {
    if (!currentPlayer) return
    const dx = shortestWrappedDeltaX(currentPlayer.position.x, x)
    const dz = z - currentPlayer.position.z
    if (dx !== 0 || dz !== 0) playerRotation = Math.atan2(dx, dz)
  }

  // The panel highlight is a projection of the real state, not a flag set on
  // enter/exit: death, attacks, fishing, and bench-sitting all leave an emote
  // without passing any single exit function.
  let lastEmoteSync: string | null = null
  function syncLocalEmote(next: PlayerState) {
    const anim =
      next.state === 'interact' && isEmoteAnim(next.interactionAnim ?? '')
        ? (next.interactionAnim ?? null)
        : null
    if (anim === lastEmoteSync) return
    lastEmoteSync = anim
    localEmoteAnim.set(anim)
  }

  function setPlayerState(next: PlayerState) {
    playerState = next
    onStateChange(next)
    syncLocalEmote(next)
  }

  function applyStoppedPlayerPosition(position: Position, rotation: number) {
    const nextState = projectStoppedPlayerState(playerState, position, rotation)
    playerRotation = nextState.rotation
    currentSpeed = 0
    writePlayerPosition(position, playerRotation)
    setPlayerState(nextState)
  }

  onDestroy(
    gameStore.subscribe((state) => {
      const previousPlayerId = currentPlayer?.id ?? null
      currentPlayer = state.currentPlayer
      if (!currentPlayer) return

      const position = {
        x: currentPlayer.position.x,
        y: currentPlayer.position.y,
        z: currentPlayer.position.z,
      }
      if (currentPlayer.id === previousPlayerId) {
        playerState.position = position
        return
      }

      if (previousPlayerId !== null) {
        serverMovement.clear(false)
        transitionTo(currentPlayer.health > 0 ? 'idle' : 'dead')
      }
      officialPosition = { ...position }
      playerRotation = currentPlayer.rotation
      currentSpeed = 0
      setPlayerState({
        state: currentPlayer.health > 0 ? 'idle' : 'dead',
        speed: 0,
        rotation: currentPlayer.rotation,
        position,
      })
    })
  )

  // Update player state and notify parent
  function updatePlayerState(totalDistance?: number) {
    const currentPosition = currentPlayer
      ? {
          x: currentPlayer.position.x,
          y: currentPlayer.position.y,
          z: currentPlayer.position.z,
        }
      : playerState.position

    const newState = projectPlayerState({
      currentPosition,
      isMoving: isMovingNow(),
      currentSpeed,
      playerRotation,
      totalDistance,
      hasTorch: $localTorchEquipped,
      isInCombat: combatController.isInCombat,
      attackCounter: combatController.attackCounter,
      isSprinting: serverMovement.stopping
        ? playerState.movementMode === 'run'
        : isSprintingNow(),
      previousState: playerState,
      searchElapsedMs:
        playerControlMachine.stateName === 'moving' &&
        currentPlayer &&
        !isMounted(currentPlayer)
          ? serverMovement.searchElapsedMs
          : null,
    })

    // Only update if state actually changed
    if (shouldEmitProjectedPlayerState(playerState, newState)) {
      playerState = newState
      onStateChange(newState)
      syncLocalEmote(newState)
    }
  }

  // Matches the server's items.json reach check.
  function equippedAttackRange(): number {
    const range = weaponRangeMeters(
      $inventoryStore.equipped.main_hand?.item_def_id
    )
    const blind =
      coversEyes($inventoryStore.equipped.head?.item_def_id) &&
      !$skillsStore.learned.includes('telepathy')
    return blind ? Math.min(range, weaponRangeMeters(null)) : range
  }

  const HEAD_ON_STOP_LEAD_M = 0.15
  const CHASE_STOP_INSET_M = 0.25

  function chaseStopRangeMeters(): number {
    return Math.max(
      0.5,
      combatController.effectiveReach(equippedAttackRange()) -
        CHASE_STOP_INSET_M
    )
  }

  function attackCooldownMs(): number {
    return (
      (weaponAttackIntervalMs(
        $inventoryStore.equipped.main_hand?.item_def_id
      ) ?? (attackCooldown ? attackCooldown * 1000 : 1500)) /
      ($hungerState?.attackMult ?? 1)
    )
  }

  function attackLineBlocked(
    from: TravelDestination,
    to: Position,
    floor: number
  ) {
    return housingManager.attackLineBlocked(
      from.x,
      from.z,
      to.x,
      to.z,
      floor,
      isRangedWeapon($inventoryStore.equipped.main_hand?.item_def_id)
    )
  }

  // The server already ends the attack for these actions.
  function clearCombat() {
    chase.clear()
    combatController.cancelCombat({ notifyServer: false })
  }

  function refuseWithoutAmmo(): boolean {
    if (!outOfAmmo($inventoryStore)) return false
    combatController.cancelCombat()
    transitionToIdle()
    reportAttackRejected('out_of_ammo')
    return true
  }

  function attackMonster(monsterId: string) {
    const monster = monsterManager.monsters.get(monsterId)
    if (!currentPlayer || !monster || monsterManager.isGone(monsterId)) return
    const from = currentPlayer.position
    const aim = monsterManager.engagePosition(monster, from)
    const action = combatController.clickAction(
      monsterId,
      travelDistance(from, aim),
      attackLineBlocked(from, aim, currentPassabilityFloor()),
      equippedAttackRange(),
      attackCooldownMs()
    )
    if (action === 'keep') return
    if (action !== 'chase') {
      initiateAttack(monsterId, action === 'restart')
      return
    }
    if (refuseWithoutAmmo()) return
    if (!combatController.isInCombat) chase.clear()
    combatController.beginCombat(monsterId, false)
    handleClickToMove(aim, { preserveCombatTarget: true })
  }

  let lastQueuedDaggerSkill = false

  function startCombatAttack(monsterId: string) {
    const canUseDaggerSkill =
      isAbilityAvailable(DAGGER_SKILL.clip, currentPlayer?.characterClass) &&
      abilityEquipmentAllowed(DAGGER_SKILL.clip, $inventoryStore.equipped)
    const daggerSkill = canUseDaggerSkill && get(daggerSkillState).queued
    lastQueuedDaggerSkill = daggerSkill
    networkManager.startPlayerAttack(
      monsterId,
      combatController.attackRequestId,
      daggerSkill
    )
    if (!canUseDaggerSkill)
      daggerSkillState.update((state) => ({ ...state, queued: false }))
  }

  function initiateAttack(monsterId: string, restart = false) {
    if (refuseWithoutAmmo()) return
    cancelAutoTravel()

    const monsterInfo = monsterManager.monsters.get(monsterId)

    if (monsterInfo) {
      faceTowards(monsterInfo.position.x, monsterInfo.position.z)
    }

    const wasMoving = serverMovement.active
    const result = beginAttack({
      monsterId,
      monsterInfo,
      currentPosition: currentPlayer
        ? {
            x: currentPlayer.position.x,
            y: currentPlayer.position.y,
            z: currentPlayer.position.z,
          }
        : null,
      playerRotation,
      previousPlayerState: playerState,
      beginCombat: (id, inRange) =>
        restart
          ? combatController.restartCombat(id)
          : combatController.beginCombat(id, inRange),
      stopAndFace,
      startPlayerAttack: startCombatAttack,
    })

    if (result.kind === 'ignored_unattackable_target') return
    chase.clear()
    if (wasMoving) combatController.holdInitialStopLead()

    currentSpeed = 0
    setPlayerState(result.nextPlayerState)
    transitionTo('attacking')
  }

  // Transition from attack to idle state
  function transitionToIdle() {
    const transition = transitionAttackToIdle(playerState)
    if (transition.kind === 'ignored') return
    setPlayerState(transition.nextPlayerState)
    transitionTo('idle')
  }

  function transitionToDead() {
    cancelAutoTravel()
    const transition = transitionToDeadState(playerState)
    if (transition.kind === 'ignored_already_dead') return

    combatController.cancelCombat()
    inputHandler.clearTransientInput()
    currentSpeed = transition.runtime.currentSpeed

    setPlayerState(transition.nextPlayerState)
    transitionTo('dead')
  }

  function transitionToRespawned() {
    cancelAutoTravel()
    if (!currentPlayer) return

    const transition = transitionToRespawnedState(playerState, {
      x: currentPlayer.position.x,
      y: currentPlayer.position.y,
      z: currentPlayer.position.z,
    })
    combatController.cancelCombat()
    inputHandler.clearTransientInput()
    clearStandUpTimer()
    pendingExit = null
    clearPropSwingTimers()
    currentSpeed = transition.runtime.currentSpeed
    playerRotation = transition.runtime.playerRotation

    setPlayerState(transition.nextPlayerState)
    transitionTo('idle')
  }

  /** Consume interaction and pickup shortcuts each frame. */
  function checkInteraction() {
    if (inputHandler.consumePickup()) pickupNearbyItems()
    handleInteractKey({
      currentPlayer,
      consumeInteract: () => {
        const consumed = inputHandler.consumeInteract()
        if (consumed) cancelAutoTravel()
        return consumed
      },
      findNearestDoor: (x, z, y, range) =>
        housingManager.findNearestDoor(x, z, y, range),
      toggleNearestObjectDoor: (position, range) => {
        const door = findNearestObjectDoor(position, range)
        if (door == null) return false
        networkManager.sendToggleDoor(door)
        return true
      },
      pickupNearby: pickupNearbyItems,
      sendToggleDoor: (houseId, roomIndex, wallDir, segmentIndex) =>
        networkManager.sendToggleDoor(
          houseDoorId(houseId, roomIndex, wallDir, segmentIndex)
        ),
    })
  }

  const chase = new MonsterChase()
  let chargeDash: ChargeDash | null = null

  function serverHoldsPosition() {
    return $localHeldInPlace || chargeDash !== null
  }

  /** The server moved us: drop every local plan to walk somewhere. */
  function dropLocalMovement() {
    playerControlMachine.clearQueuedEvents()
    chase.clear()
    abandonLocalActions()
    pendingExit = null
    serverMovement.clear(false)
    keyboardSender.reset()
    cancelAutoTravel()
    if (playerControlMachine.stateName === 'picking_up') {
      exitPickupInteraction()
    } else if (
      playerControlMachine.stateName === 'moving' ||
      playerControlMachine.stateName === 'keyboard_moving'
    ) {
      transitionTo('idle')
    }
  }

  function beginChargeDash(charge: PlayerCharge) {
    dropLocalMovement()
    officialPosition = { ...charge.position }
    chargeDash = {
      from: charge.from,
      to: charge.position,
      rotation: charge.rotation,
      startedAt: performance.now(),
      durationMs: charge.duration_ms,
    }
    combatController.restartCombat(charge.monster_id)
    startCombatAttack(charge.monster_id)
  }

  function advanceChargeDash(dash: ChargeDash) {
    if (!currentPlayer || currentPlayer.health <= 0) {
      chargeDash = null
      return
    }
    const { position, speed, done } = chargeDashPose(dash, performance.now())
    playerRotation = dash.rotation
    currentSpeed = speed
    writePlayerPosition(position, dash.rotation)
    if (!done) {
      setPlayerState({
        ...playerState,
        state: 'moving',
        speed,
        rotation: dash.rotation,
        movementMode: 'run',
      })
      return
    }
    chargeDash = null
    kickCamera(dash.rotation)
    setPlayerState(
      buildAttackState(
        playerState,
        dash.rotation,
        combatController.attackCounter
      )
    )
    transitionTo('attacking')
  }

  function updatePlayerMovement(deltaTime: number) {
    if (!currentPlayer) return
    if (currentPlayer.health <= 0) {
      transitionToDead()
      return
    }
    if (playerState.state === 'dead') {
      transitionToRespawned()
      return
    }
    updateAutoTravel(deltaTime)
    updateFollow()
    const pose = serverMovement.sample((from, to) =>
      isMovementBlocked(from.x, from.z, to.x, to.z, from.y)
    )
    if (pose) {
      if (
        playerControlMachine.stateName === 'attacking' ||
        playerControlMachine.stateName === 'picking_up'
      ) {
        applyStoppedPlayerPosition(pose.position, pose.rotation)
      } else {
        playerRotation = pose.rotation
        currentSpeed = pose.speed
        writePlayerPosition(pose.position, pose.rotation)
        if (
          !serverMovement.active &&
          !serverMovement.stopping &&
          playerControlMachine.stateName === 'keyboard_moving'
        )
          transitionTo('idle')
        updatePlayerState()
      }
    }
    const targetId = combatController.targetMonsterId
    if (!targetId || !officialPosition) return
    const playerPos =
      (serverMovement.active || serverMovement.stopping) && pose
        ? pose.position
        : serverMovement.awaitingStop
          ? currentPlayer.position
          : officialPosition
    const monster = monsterManager.monsters.get(targetId)
    const target = monster && monsterManager.engagePosition(monster, playerPos)
    const blocked =
      !!target &&
      attackLineBlocked(playerPos, target, currentPassabilityFloor())
    const headOn =
      serverMovement.active &&
      pose &&
      pose.speed > 0 &&
      monster?.state === 'run' &&
      !monster.standingStill &&
      monster.chaseAim?.playerId === currentPlayer.id
    const result = combatController.update(
      deltaTime,
      playerPos,
      monster,
      target,
      serverMovement.active,
      attackCooldownMs(),
      playerState.state,
      blocked,
      equippedAttackRange(),
      headOn ? HEAD_ON_STOP_LEAD_M : 0
    )
    switch (result.action) {
      case 'idle':
        chase.clear()
        stopMovement()
        transitionToIdle()
        break
      case 'reached_attack_range':
        initiateAttack(targetId)
        break
      case 'chasing':
        if (result.newTarget && !isAbilityPending(VALHALLA_CHARGE.id)) {
          startServerMove(result.newTarget, null, true, {
            preserveCombatTarget: true,
          })
        }
        break
      case 'attacking': {
        playerRotation = result.rotation
        const transition = ensureAttackState(
          playerState,
          result.rotation,
          combatController.attackCounter
        )
        if (transition.kind === 'attack')
          setPlayerState(transition.nextPlayerState)
        transitionTo('attacking')
        break
      }
      case 'attack_cycle':
        playerRotation = result.rotation
        networkManager.sendPlayerFace(playerRotation)
        setPlayerState(
          buildAttackState(
            playerState,
            playerRotation,
            combatController.attackCounter
          )
        )
        transitionTo('attacking')
        break
    }
  }

  function updateKeyboardMovement(_deltaTime: number) {
    const input = inputHandler.getMovementInput()
    if (
      !currentPlayer ||
      currentPlayer.health <= 0 ||
      !worldView.covers(currentPlayer.position.x, currentPlayer.position.z)
    ) {
      keyboardSender.clear()
      if (serverMovement.stopping) serverMovement.clear()
      return
    }
    if (!input) {
      if (playerControlMachine.stateName === 'keyboard_moving') {
        keyboardSender.reset()
        serverMovement.stopDirection()
        if (!serverMovement.stopping) {
          currentSpeed = 0
          transitionTo('idle')
          updatePlayerState()
        }
      } else {
        keyboardSender.clear()
      }
      return
    }
    cancelAutoTravel()
    clearDoorInteractionRetry()
    const interaction = getInteractionExitKind(playerState)
    if (interaction === 'pickup') exitPickupInteraction()
    if (interaction === 'object') {
      exitObjectInteraction()
      return
    }
    clearCombat()
    if (playerControlMachine.stateName !== 'keyboard_moving')
      transitionTo('keyboard_moving')
    keyboardSender.update(
      input,
      getCameraYaw(),
      sprintAvailable() && inputHandler.isSprintRequested
    )
  }

  function startServerMove(
    target: Position,
    approach: PendingApproach | null,
    sprinting: boolean,
    { stopAtEntrance = false, preserveCombatTarget = false } = {}
  ) {
    let chaseRequest = null
    if (preserveCombatTarget) {
      const monsterId = combatController.targetMonsterId
      if (!monsterId || !currentPlayer) return
      const floor = currentPassabilityFloor()
      const plan = chase.plan({
        monsterId,
        from: currentPlayer.position,
        aim: target,
        stopRange: chaseStopRangeMeters(),
        active: serverMovement.active,
        routeQuality,
        lineBlocked: (p) => attackLineBlocked(p, target, floor),
        now: performance.now(),
      })
      if (plan.kind === 'wait') return
      if (plan.kind === 'blocked') {
        combatController.cancelCombat()
        stopMovement()
        reportSkillFailure(translate('travel.blocked'), 'combat')
        return
      }
      chaseRequest = { monsterId, stopRange: plan.stopRange }
      target = plan.target
    } else {
      clearCombat()
    }
    interactionRevision++
    keyboardSender.reset()
    clickSprinting = sprinting
    playerControlMachine.transition({ name: 'moving', approach })
    settlingCartPush = null
    serverMovement.request(
      target.x,
      target.z,
      sprinting,
      stopAtEntrance,
      target.y,
      chaseRequest
    )
    updatePlayerState()
  }

  function createMoveRequestActions(
    clickPosition: Position,
    options: {
      approach?: PendingApproach | null
      sprinting?: boolean
      stopAtHouseEntrance?: boolean
      preserveCombatTarget?: boolean
    }
  ) {
    return {
      exitPickupAndRetry: () => {
        exitPickupInteraction()
        handleClickToMove(clickPosition, options)
      },
      exitObjectAndDelay: () => {
        exitObjectInteraction(true, () => {
          clearStandUpTimer()
          standUpTimer = setTimeout(() => {
            standUpTimer = null
            enqueuePlayerControlEvent({
              type: 'delayed_request_move',
              position: { ...clickPosition },
              approach: options.approach ?? null,
              sprinting: options.sprinting,
              stopAtHouseEntrance: options.stopAtHouseEntrance,
              preserveCombatTarget: options.preserveCombatTarget,
            })
          }, STAND_UP_DURATION)
        })
      },
    }
  }

  function currentPassabilityFloor(): number {
    const floor = get(ownPlayerFloor)
    return floor < 0 ? dungeonManager.passabilityFloor(-floor) : floor
  }

  function handleClickToMove(
    clickPosition: Position,
    options: {
      approach?: PendingApproach | null
      sprinting?: boolean
      stopAtHouseEntrance?: boolean
      preserveCombatTarget?: boolean
      /** A step of the follow itself; any other move ends the follow. */
      following?: boolean
    } = {}
  ) {
    if (!options.following) stopFollowing()
    cancelAutoTravel()
    // Any fresh movement cancels a pending prop action (approachProp re-arms
    // it after its own walk-up call below).
    dungeonManager.clearPendingProp()
    // Approach moves (chase, walk-up) carry no modifier: follow the preference.
    clickSprinting =
      (options.sprinting ?? sprintRequested(false)) && sprintAvailable()
    const freeMove = !options.approach && !options.preserveCombatTarget
    if (freeMove) {
      const radius = staggerRadius(get(activeDebuffs), Date.now())
      if (radius > 0) clickPosition = staggerTarget(clickPosition, radius)
    }
    if (
      !currentPlayer ||
      !Number.isFinite(clickPosition.x) ||
      !Number.isFinite(clickPosition.z)
    )
      return
    if (
      freeMove &&
      !(
        options.stopAtHouseEntrance &&
        housingManager.findHouseAtPoint(
          clickPosition.x,
          clickPosition.y,
          clickPosition.z
        )
      ) &&
      routeQuality(clickPosition) === 'none'
    )
      return
    if (
      !prepareMoveRequest(
        {
          currentPlayerHealth: currentPlayer.health,
          interactionExit: getInteractionExitKind(playerState),
          hasCurrentPlayer: true,
          hasKeyboardInput: inputHandler.hasKeysPressed,
        },
        createMoveRequestActions(clickPosition, options)
      )
    )
      return
    startServerMove(clickPosition, options.approach ?? null, clickSprinting, {
      stopAtEntrance: options.stopAtHouseEntrance,
      preserveCombatTarget: options.preserveCombatTarget,
    })
  }

  function enterInteraction(
    intent: Extract<ClickIntent, { type: 'interact_object' }>,
    claim = true
  ) {
    interactionRevision++
    cancelAutoTravel()
    currentSpeed = 0
    pendingExit = null
    clearStandUpTimer()
    if (claim) {
      clearCombat()
      serverMovement.clear()
      keyboardSender.reset()
      transitionTo('idle')
      updatePlayerState()
      networkManager.sendInteractObject(intent.objectType, intent.objectId)
      return
    }
    const result = beginObjectInteraction({
      intent,
      previousPlayerState: playerState,
      cancelCombat: clearCombat,
    })
    playerRotation = result.playerRotation
    setPlayerState(result.nextPlayerState)
    transitionTo('object_interacting')
  }

  async function applyServerInteraction(interaction: PlayerInteraction) {
    const revision = ++interactionRevision
    if (!currentPlayer || currentPlayer.id !== interaction.player_id) return
    officialPosition = { ...interaction.position }
    syncOwnFloor(
      interaction.floor_level,
      interaction.position.x,
      interaction.position.z
    )
    playerRotation = interaction.rotation
    writePlayerPosition(interaction.position, interaction.rotation)
    if (!interaction.object_type) {
      if (
        playerState.state === 'interact' &&
        playerState.interactionAnim !== SitAnimationName.SIT_TO_STAND
      )
        completeObjectExit(false)
      return
    }
    if (
      interaction.object_id === null ||
      serverMovement.active ||
      inputHandler.hasKeysPressed
    )
      return
    const { anim, interactOffset } = await objectManager.resolvePose(
      interaction.object_type,
      interaction.position.x,
      interaction.position.z,
      interaction.object_id
    )
    if (
      revision !== interactionRevision ||
      serverMovement.active ||
      inputHandler.hasKeysPressed ||
      currentPlayer?.id !== interaction.player_id ||
      currentPlayer.health <= 0 ||
      serverHoldsPosition()
    )
      return
    enterInteraction(
      {
        type: 'interact_object',
        objectId: interaction.object_id,
        objectType: interaction.object_type,
        interaction: anim,
        position: interaction.position,
        rotation: interaction.rotation,
        interactOffset,
      },
      false
    )
  }

  /** Lie down on the bed the server respawned us on. */
  async function enterRespawnPose(objectType: string, objectId: number | null) {
    cancelAutoTravel()
    if (!currentPlayer) return
    const { x, z } = currentPlayer.position
    const { anim, interactOffset, placement, rotation } =
      await objectManager.resolvePose(objectType, x, z, objectId)
    if (!placement || rotation === undefined || !currentPlayer) return
    enterInteraction(
      {
        type: 'interact_object',
        objectId: placement.id,
        objectType,
        interaction: anim,
        position: { ...currentPlayer.position },
        rotation: currentPlayer.rotation,
        interactOffset,
      },
      false
    )
  }

  /** Enter an emote clip in place. Unlike enterInteraction there is no object
   *  to face, snap to, or claim, and the server already heard about it through
   *  the chat command — so no sendInteractObject here. */
  function startEmote(anim: string) {
    cancelAutoTravel()
    if (!currentPlayer) return

    // Leftover deceleration would let the movement tick's resetStoppedSpeed
    // project the fresh interact state back to idle one frame later.
    currentSpeed = 0
    pendingExit = null

    const result = beginObjectInteraction({
      intent: {
        type: 'interact_object',
        objectId: 0,
        objectType: anim,
        interaction: anim,
        position: {
          x: currentPlayer.position.x,
          y: currentPlayer.position.y,
          z: currentPlayer.position.z,
        },
        rotation: playerRotation,
      },
      previousPlayerState: playerState,
      cancelCombat: clearCombat,
    })

    setPlayerState(result.nextPlayerState)
    transitionTo('object_interacting')
  }

  $effect(() => {
    const anim = $emoteRequest
    if (!anim) return
    emoteRequest.set(null)
    startEmote(anim)
  })

  $effect(() => {
    const request = $respawnPoseRequest
    if (!request) return
    respawnPoseRequest.set(null)
    void enterRespawnPose(request.objectType, request.objectId)
  })

  $effect(() => {
    if (!$emoteStopRequest) return
    emoteStopRequest.set(false)
    // Only a performance ends here — the tune running out or Escape. By now
    // the player may have sat down on something, and that pose is not ours
    // to cancel.
    if (
      playerState.state === 'interact' &&
      HELD_EMOTE_ANIMS.has(playerState.interactionAnim ?? '')
    ) {
      exitObjectInteraction()
    }
  })

  function pickupNearbyItems(): boolean {
    if (
      !currentPlayer ||
      currentPlayer.health <= 0 ||
      playerState.state === 'interact' ||
      isMounted(currentPlayer) ||
      get(myFishing).phase !== 'idle'
    )
      return false

    let bundle: { id: number; distanceSq: number } | null = null
    let nearestId: number | null = null
    let nearestDistanceSq = Infinity
    let refused: { item: GroundItemData; reason: string } | null = null
    const floorLevel = get(ownPlayerFloor)
    for (const item of groundItemManager.items.values()) {
      if (item.instanceId < 0 || item.inHand || item.floorLevel !== floorLevel)
        continue
      const dx = shortestWrappedDeltaX(
        currentPlayer.position.x,
        item.position.x
      )
      const dz = item.position.z - currentPlayer.position.z
      const distanceSq = dx * dx + dz * dz
      if (distanceSq > 4) continue
      if (item.itemDefId === GROUND_BUNDLE_ID) {
        if (!bundle || distanceSq < bundle.distanceSq)
          bundle = { id: item.instanceId, distanceSq }
        continue
      }
      // The server takes every nearby item it can, so one it would not hand
      // over is refused only when nothing in reach is ours to take.
      const reason = pickupRefusal(item)
      if (reason) {
        refused ??= { item, reason }
        continue
      }
      if (distanceSq < nearestDistanceSq) {
        nearestId = item.instanceId
        nearestDistanceSq = distanceSq
      }
    }
    if (nearestId !== null) {
      enterPickup(nearestId, true)
      return true
    }
    if (bundle) {
      enterPickup(bundle.id)
      return true
    }
    if (refused) {
      refusePickup(refused.item, refused.reason)
      return true
    }
    return false
  }

  function sharesLootWith(playerId: number): boolean {
    const roster = get(partyRoster)
    return !!roster?.lootShared && roster.members.some((m) => m.id === playerId)
  }

  /** Why the server would not hand this item over, or null when it would. */
  function pickupRefusal(item: GroundItemData): string | null {
    if (item.itemDefId === GROUND_BUNDLE_ID) return null
    const claimedBy = item.claimedBy
    if (
      claimedBy != null &&
      claimedBy !== currentPlayer?.id &&
      !sharesLootWith(claimedBy)
    ) {
      const owner = ownerName(claimedBy)
      return owner
        ? translate('server.lootReserved', { name: owner })
        : translate('server.lootReservedAway')
    }
    return canCarryOne(item.itemDefId) ? null : translate('server.tooHeavy')
  }

  function refusePickup(item: GroundItemData, reason: string) {
    refuseAt(item.position, reason)
  }

  function refuseAt(position: Position, reason: string) {
    cancelAutoTravel()
    addChatMessage({ text: reason, sender: 'system' })
    if (playerState.state === 'interact' || isMounted(currentPlayer)) return
    faceTowards(position.x, position.z)
    stopAndFace(playerRotation)
    // Through the server so nearby players see it; the echo starts it here.
    networkManager.sendChatMessage(`/emote ${REFUSE_PICKUP_ANIM}`)
  }

  function enterPickup(instanceId: number, pickupNearby = false) {
    cancelAutoTravel()
    // Face the item: an in-reach click never walks, and a blocked walk-up
    // stops facing its travel direction.
    const item = groundItemManager.items.get(instanceId)
    if (item) faceTowards(item.position.x, item.position.z)

    if (item?.itemDefId === GROUND_BUNDLE_ID) {
      stopAndFace(playerRotation)
      networkManager.sendOpenBundle(instanceId)
      return
    }

    const result = beginPickupInteraction({
      instanceId,
      previousPlayerState: { ...playerState, rotation: playerRotation },
      hasGroundItem: () => item !== undefined,
      beginPickup: (id) => groundItemManager.beginPickup(id),
      cancelCombat: clearCombat,
    })

    if (result.kind === 'ignored') return

    // The picking_up state OWNS the instance id being grabbed; entering it drops
    // any moving data (the far-pickup approach that led here).
    currentSpeed = 0
    if (currentPlayer) stopAndFace(playerRotation) // others see the facing
    networkManager.sendPickupStarted()
    setPlayerState(result.nextPlayerState)
    playerControlMachine.transition({
      name: 'picking_up',
      pendingPickupInstanceId: result.pendingPickupInstanceId,
      pickupNearby,
    })
  }

  function routeQuality(target: Position): RouteQuality {
    if (!Number.isFinite(target.x) || !Number.isFinite(target.z)) return 'none'
    return housingManager.isCircleBlocked(
      target.x,
      target.z,
      0.05,
      passability_goal_floor_at(
        target.x,
        target.z,
        target.y,
        target.y,
        currentPassabilityFloor()
      ),
      target.y
    )
      ? 'none'
      : 'found'
  }

  /** `canActNow` is false while an interaction animation still has to be
   *  exited — the walk-up runs the exit, then fires the action on arrival. */
  function approachAndAct(
    spec: ApproachSpec,
    act: () => void,
    canActNow = true,
    canAct?: PendingApproach['canAct']
  ) {
    if (!currentPlayer || currentPlayer.health <= 0) return 'ignored'

    const plan = planApproach(
      currentPlayer.position,
      spec,
      routeQuality,
      canActNow,
      canAct
    )
    if (plan.kind === 'unreachable') return 'unreachable'
    if (plan.kind === 'act_now') {
      act()
      return 'act_now'
    }

    handleClickToMove(plan.target, {
      approach: { spec, depth: get(currentDungeonDepth), canAct, act },
    })
    return 'walk'
  }

  function pickupItem(
    intent: Extract<ClickIntent, { type: 'pickup_ground_item' }>
  ) {
    if (playerState.state === 'dead') return
    const item = groundItemManager.items.get(intent.instanceId)
    const reason = item && pickupRefusal(item)
    if (item && reason) {
      refusePickup(item, reason)
      return
    }
    // Let the walk-up exit any active interaction before starting a pickup.
    approachAndAct(
      { position: item?.position ?? intent.position, ...PICKUP_APPROACH },
      () => enterPickup(intent.instanceId),
      getInteractionExitKind(playerState) === 'none'
    )
  }

  function openDoorThenRetry(door: ClosedHouseDoor, retryAction: () => void) {
    clearDoorInteractionRetry()
    networkManager.sendToggleDoor(
      houseDoorId(door.houseId, door.roomIndex, door.wallDir, door.segmentIndex)
    )

    let attempts = 0
    const retry = () => {
      doorInteractionRetryTimer = null
      if (housingManager.isDoorOpen(door)) {
        retryAction()
        return
      }
      attempts++
      if (attempts < 20) doorInteractionRetryTimer = setTimeout(retry, 100)
    }
    doorInteractionRetryTimer = setTimeout(retry, 100)
  }

  function approachDoorThenRetry(
    door: ClosedHouseDoor,
    retryAction: () => void
  ) {
    if (!currentPlayer) return
    approachAndAct(
      {
        position: { ...door.position, y: currentPlayer.position.y },
        ...HOUSE_DOOR_APPROACH,
      },
      () => openDoorThenRetry(door, retryAction)
    )
  }

  function interactObject(
    intent: Extract<ClickIntent, { type: 'interact_object' }>,
    forceWalk = false
  ) {
    if (!currentPlayer) return
    const player = currentPlayer
    const floor = currentPassabilityFloor()
    const door = housingManager.findClosedDoorOnSegment(
      player.position.x,
      player.position.z,
      intent.position.x,
      intent.position.z,
      floor
    )
    if (door) {
      approachDoorThenRetry(door, () => interactObject(intent, true))
      return
    }

    const canAct = (position: Pick<Position, 'x' | 'z'>) =>
      !housingManager.isHouseWallBlockingSegment(
        position.x,
        position.z,
        intent.position.x,
        intent.position.z,
        floor
      )
    const spec = {
      position: intent.position,
      ...approachForInteraction(intent.interaction),
    }
    const approach = approachAndAct(
      spec,
      () => enterInteraction(intent),
      !forceWalk && canAct(player.position),
      canAct
    )
    return approach
  }

  function toggleDoor(intent: Extract<ClickIntent, { type: 'toggle_door' }>) {
    const toggle = () =>
      networkManager.sendToggleDoor(
        houseDoorId(
          intent.houseId,
          intent.roomIndex,
          intent.wallDir,
          intent.segmentIndex
        )
      )
    if (intent.isWindow && currentPlayer) {
      const player = currentPlayer
      const floor = currentPassabilityFloor()
      const dx = shortestWrappedDeltaX(player.position.x, intent.position.x)
      const dz = intent.position.z - player.position.z
      if (
        Math.hypot(dx, dz) <= HOUSE_DOOR_APPROACH.range &&
        !housingManager.isHouseWallBlockingSegment(
          player.position.x,
          player.position.z,
          intent.position.x,
          intent.position.z,
          floor
        )
      ) {
        toggle()
        return
      }
      const targets = wallApproachPositions(
        intent.position,
        player.position,
        intent.wallDir,
        HOUSE_DOOR_APPROACH.stopShort
      )
      for (const target of targets) {
        const position = { ...target, y: player.position.y }
        if (routeQuality(position) !== 'found') continue
        approachAndAct({ position, range: 0.35, stopShort: 0 }, toggle)
        return
      }

      return
    }
    approachAndAct(
      { position: intent.position, ...HOUSE_DOOR_APPROACH },
      toggle
    )
  }

  function toggleDungeonDoor(
    intent: Extract<ClickIntent, { type: 'toggle_dungeon_door' }>
  ) {
    approachAndAct(
      { position: intent.position, ...DUNGEON_DOOR_APPROACH },
      () => {
        const id = dungeonManager.dungeonId
        if (id) {
          networkManager.sendToggleDoor(
            dungeonDoorId(id, intent.depth, intent.doorId)
          )
        }
      }
    )
  }

  function visitShelter(
    intent: Extract<ClickIntent, { type: 'interact_npc' }>
  ) {
    approachAndAct({ position: intent.position, ...NPC_TRADE_APPROACH }, () =>
      networkManager.sendChatMessage('/pet')
    )
  }

  function visitPawnshop(
    intent: Extract<ClickIntent, { type: 'interact_npc' }>
  ) {
    approachAndAct({ position: intent.position, ...NPC_TRADE_APPROACH }, () =>
      openPawnshop(intent.playerId)
    )
  }

  function viewInnBill(intent: Extract<ClickIntent, { type: 'interact_npc' }>) {
    approachAndAct({ position: intent.position, ...NPC_TRADE_APPROACH }, () =>
      networkManager.sendViewInnBill(intent.playerId)
    )
  }

  function tradeWithNpc(
    intent: Extract<ClickIntent, { type: 'interact_npc' }>
  ) {
    approachAndAct({ position: intent.position, ...NPC_TRADE_APPROACH }, () =>
      networkManager.sendOpenShop(intent.playerId)
    )
  }

  function tipHat(intent: Extract<ClickIntent, { type: 'tip_hat' }>) {
    approachAndAct({ position: intent.position, ...TIP_HAT_APPROACH }, () => {
      const hat = tipHatManager.hats.get(intent.hatId)
      if (hat)
        tipHatDialog.set({
          hatId: hat.id,
          ownerName: hat.owner_name,
          acceptsSongRequests: hat.accepts_song_requests,
        })
    })
  }

  /** No walk-up: the server checks that we sit at the plate's chair. */
  function eatMeal(intent: Extract<ClickIntent, { type: 'meal' }>) {
    const meal = mealManager.meals.get(intent.mealId)
    if (!meal || meal.eaten) return
    const buff = replacedMealBuff(
      getItemDef(meal.item_def_id)?.useDebuff,
      get(activeDebuffs),
      Date.now()
    )
    if (buff && meal.for_player === get(gameStore).currentPlayer?.id) {
      mealManager.confirmation.set({ mealId: meal.id, buffId: buff.id })
      return
    }
    networkManager.sendEatMeal(meal.id)
  }

  function inspectAltar(intent: Extract<ClickIntent, { type: 'altar' }>) {
    approachAndAct({ position: intent.position, ...ALTAR_APPROACH }, () =>
      networkManager.sendInspectAltar(intent.objectId)
    )
  }

  function openNoticeBoard(
    intent: Extract<ClickIntent, { type: 'notice_board' }>
  ) {
    approachAndAct({ position: intent.position, ...ALTAR_APPROACH }, () =>
      networkManager.sendOpenNoticeBoard({
        Village: { object_id: intent.objectId },
      })
    )
  }
  function toggleObjectDoor(
    intent: Extract<ClickIntent, { type: 'object_door' }>
  ) {
    const door = objectDoorwayOf(intent.objectId, intent.door)
    if (!door || !currentPlayer) return
    // The nearer side may lie beyond the wall the door is in.
    const sides = doorwaySides(door, currentPlayer.position)
    const position =
      sides.find((side) => routeQuality(side) === 'found') ?? sides[0]
    approachAndAct({ position, ...OBJECT_DOOR_APPROACH }, () =>
      networkManager.sendToggleDoor(door.door)
    )
  }
  function useWatchRack(intent: Extract<ClickIntent, { type: 'watch_rack' }>) {
    approachAndAct({ position: intent.position, ...ALTAR_APPROACH }, () =>
      networkManager.sendWatchRackOpen(intent.objectId)
    )
  }
  function openMailbox(intent: Extract<ClickIntent, { type: 'mailbox' }>) {
    approachAndAct({ position: intent.position, ...ALTAR_APPROACH }, () =>
      networkManager.sendOpenMailbox({
        Village: { object_id: intent.objectId },
      })
    )
  }

  /** Step up to the table; the server decides shop front or stall panel. */
  function tradeAtStall(intent: Extract<ClickIntent, { type: 'stall' }>) {
    approachAndAct({ position: intent.position, ...STALL_TRADE_APPROACH }, () =>
      networkManager.sendOpenStall(intent.stallId)
    )
  }

  /** Shared walk-up for a clicked interactive prop: move to within reach if
   *  needed (it's a solid pillar, so stop just short), then arm `setPending` so
   *  the dungeon layer fires the break/open once the player is in range. */
  function approachProp(
    intent: { depth: number; propId: number; position: Position },
    action: PendingPropAction['action']
  ) {
    if (!currentPlayer) return
    const plan = planApproach(
      currentPlayer.position,
      {
        position: intent.position,
        ...(action === 'push' ? CART_PUSH_APPROACH : PROP_APPROACH),
      },
      routeQuality
    )
    if (plan.kind === 'unreachable') return
    if (plan.kind === 'walk') {
      handleClickToMove(plan.target)
    }
    dungeonManager.setPendingProp({
      action,
      depth: intent.depth,
      propId: intent.propId,
      x: intent.position.x,
      z: intent.position.z,
    })
  }

  /** Click a barrel/crate: walk up, then arm the break. The dungeon layer fires
   *  it via the server once the player is in range. */
  function breakProp(intent: Extract<ClickIntent, { type: 'break_prop' }>) {
    approachProp(intent, 'break')
  }

  /** Click a chest: walk up, then arm the open. The dungeon layer sends the open
   *  via the server once in range; every client (the opener included) plays the
   *  lid animation on the broadcast. */
  function openProp(intent: Extract<ClickIntent, { type: 'open_prop' }>) {
    // Already open — nothing to do (avoid a pointless walk-up).
    if (dungeonManager.isPropOpened(intent.depth, intent.propId)) return
    approachProp(intent, 'open')
  }

  /** Click an ore heap or crystal: walk up, then arm the mining. Without a
   *  pickaxe, shake the head instead. */
  function mineProp(intent: Extract<ClickIntent, { type: 'mine_prop' }>) {
    if (!holdsPickaxe()) {
      refuseAt(intent.position, translate('system.noPickaxe'))
      return
    }
    approachProp(intent, 'mine')
  }

  /** From a rail cart's center to the cell just past its end. */
  const CART_END_REACH = 1.5

  /** Click a rail cart: walk to the end nearer the player, then push. */
  function pushCart(intent: Extract<ClickIntent, { type: 'push_cart' }>) {
    if (!currentPlayer) return
    const { x, z } = intent.position
    const me = currentPlayer.position
    const side = intent.alongX
      ? Math.sign(shortestWrappedDeltaX(x, me.x)) || 1
      : Math.sign(me.z - z) || 1
    approachProp(
      {
        ...intent,
        position: {
          ...intent.position,
          x: intent.alongX ? x + side * CART_END_REACH : x,
          z: intent.alongX ? z : z + side * CART_END_REACH,
        },
      },
      'push'
    )
  }

  /** Click a lift's lever: step onto the car if it is here, else go to the
   *  lever to call it, then pull. */
  function pullLift(intent: Extract<ClickIntent, { type: 'pull_lift' }>) {
    if (!currentPlayer) return
    const depth = get(currentDungeonDepth)
    const layout = dungeonManager.layoutAt(depth)
    const upper = depth === intent.depth
    const lift = (upper ? layout?.downShaft : layout?.upShaft)?.lift
    const state = dungeonManager.liftState(intent.depth)
    if (!lift || (state !== 'Upper' && state !== 'Lower')) return
    const carHere = (state === 'Upper') === upper
    const [x, z] = carHere ? lift.boarding : lift.landing
    const ready = (at: Pick<Position, 'x' | 'z'>) =>
      (!carHere || dungeonManager.liftAt(depth, at.x, at.z) !== null) &&
      Math.hypot(
        shortestWrappedDeltaX(intent.position.x, at.x),
        at.z - intent.position.z
      ) <= LIFT_LEVER_REACH
    const pull = () => {
      if (!currentPlayer) return
      if (!serverMovement.active) {
        faceTowards(intent.position.x, intent.position.z)
        turnInPlace(playerRotation)
      }
      networkManager.sendPullDungeonLift(intent.entranceId, intent.depth)
    }
    if (
      ready(currentPlayer.position) &&
      getInteractionExitKind(playerState) === 'none'
    ) {
      if (serverMovement.active) stopMovement()
      pull()
      return
    }
    approachAndAct(
      {
        position: dungeonManager.cellCenter(depth, { x, z }),
        ...LIFT_APPROACH,
      },
      pull,
      false,
      ready
    )
  }

  /** Click a teleport crystal: walk within reach, then use it. */
  function useCrystal(intent: Extract<ClickIntent, { type: 'use_crystal' }>) {
    if (!currentPlayer) return
    const depth = get(currentDungeonDepth)
    const layout = dungeonManager.layoutAt(depth)
    const shaft = depth === intent.depth ? layout?.downShaft : layout?.upShaft
    if (!shaft?.crystal) return
    const [x, z] = shaft.crystal.landing
    const ready = (at: Pick<Position, 'x' | 'z'>) =>
      Math.hypot(
        shortestWrappedDeltaX(intent.position.x, at.x),
        at.z - intent.position.z
      ) <= CRYSTAL_REACH
    const use = () =>
      networkManager.sendUseDungeonCrystal(intent.entranceId, intent.depth)
    if (
      ready(currentPlayer.position) &&
      getInteractionExitKind(playerState) === 'none'
    ) {
      if (serverMovement.active) stopMovement()
      use()
      return
    }
    approachAndAct(
      {
        position: dungeonManager.cellCenter(depth, { x, z }),
        ...LIFT_APPROACH,
      },
      use,
      false,
      ready
    )
  }

  /** Face `rotation` while standing, on screen and for others. */
  function turnInPlace(rotation: number) {
    playerRotation = rotation
    setPlayerState({ ...playerState, rotation })
    stopAndFace(rotation)
  }

  /** A push held until the walk onto the cart's end settles, so the arrival
   *  facing does not overwrite the turn toward the cart. */
  let settlingCartPush: Parameters<typeof pushCartNow> | null = null

  /** At the cart's end: face it and ask the server to push. */
  export function pushCartNow(
    entranceId: string,
    depth: number,
    propId: number,
    x: number,
    z: number
  ) {
    if (!currentPlayer) return
    if (serverMovement.active) {
      settlingCartPush = [entranceId, depth, propId, x, z]
      return
    }
    faceTowards(x, z)
    currentSpeed = 0
    turnInPlace(playerRotation)
    networkManager.sendPushDungeonCart(entranceId, depth, propId)
  }

  function holdsPickaxe() {
    const inv = get(inventoryStore)
    return [...inv.bag, ...Object.values(inv.equipped)].some(
      (i) => !!i && PICKAXE_ITEMS.includes(i.item_def_id)
    )
  }

  /** Swing the pickaxe while the server's mining cast runs, until it ends. */
  export function startMining(
    entranceId: string,
    depth: number,
    propId: number,
    x: number,
    z: number
  ) {
    if (!currentPlayer) return
    const playerId = currentPlayer.id
    const swingSound = () => {
      noteMiningSwing(playerId)
      playPropSound('pickaxe', MINING_SWING_IMPACT_MS)
    }
    stopMining()
    beginPropSwing(x, z)
    swingSound()
    networkManager.sendMineDungeonProp(entranceId, depth, propId)
    miningSwingTimer = setInterval(() => {
      swingAtProp()
      swingSound()
    }, MINING_SWING_MS)
  }

  function beginPropSwing(x: number, z: number) {
    combatController.cancelCombat()
    clearPropSwingTimers()
    faceTowards(x, z)
    currentSpeed = 0
    swingAtProp()
    stopAndFace(playerRotation) // others see the facing
  }

  /** A separate counter replays each prop swing outside monster combat. */
  function swingAtProp() {
    propSwingCounter += 1
    setPlayerState(
      buildAttackState(playerState, playerRotation, propSwingCounter)
    )
    transitionTo('attacking')
  }

  /** Stop swinging; the swing under way finishes `swingLeftMs` later. */
  function stopMining(swingLeftMs = 0) {
    if (!miningSwingTimer) return
    clearInterval(miningSwingTimer)
    miningSwingTimer = null
    idleAfterSwing(swingLeftMs)
  }

  function idleAfterSwing(ms: number) {
    propSwingIdleTimer = setTimeout(() => {
      propSwingIdleTimer = null
      if (playerState.state === 'attack') transitionToIdle()
    }, ms)
  }

  /** The player has walked up to a clicked barrel/crate: swing the sword once
   *  and break it at the contact frame. Called from the dungeon layer the frame
   *  the player comes into range (see GameSceneDungeonLayer onPropReady). */
  export function swingAndBreakProp(
    entranceId: string,
    depth: number,
    propId: number,
    x: number,
    z: number
  ) {
    if (!currentPlayer) return
    // Don't interrupt an in-flight swing (the layer can fire across frames).
    if (playerState.state === 'attack' && propBreakTimer) return
    beginPropSwing(x, z)
    networkManager.sendBreakDungeonProp(entranceId, depth, propId)

    propBreakTimer = setTimeout(() => {
      propBreakTimer = null
    }, PROP_SWING_IMPACT_MS)
    idleAfterSwing(PROP_SWING_RETURN_MS)
  }

  function hoveredMonsterAttackIntent(): ClickIntent | null {
    const hover = get(hoverTarget)
    if (hover?.kind !== 'monster' || isMonsterGone(hover.monsterId)) return null
    if (!monsterManager.monsters.has(hover.monsterId)) return null
    return { type: 'attack_monster', monsterId: hover.monsterId }
  }

  // Same coherence for NPCs: a click in the sticky margin interacts instead
  // of walking. Non-NPC players stay left-click inert by design, so hovering
  // one never overrides a click.
  function hoveredNpcInteractIntent(): ClickIntent | null {
    const hover = get(hoverTarget)
    if (hover?.kind !== 'player' || !currentPlayer) return null
    if (!get(gameStore).otherPlayers.get(hover.playerId)?.isOfficialNpc)
      return null
    const npcPos = remotePlayerManager.players.get(hover.playerId)?.position
    if (!npcPos) return null
    const p = currentPlayer.position
    return {
      type: 'interact_npc',
      playerId: hover.playerId,
      position: {
        x: p.x + shortestWrappedDeltaX(p.x, npcPos.x),
        y: npcPos.y,
        z: npcPos.z,
      },
    }
  }

  function processClickIntent(
    event: MouseEvent,
    movementOnly = false,
    options?: { skipMonsters?: boolean; rect?: DOMRect }
  ): ClickIntent {
    const groundOnly =
      get(landscapingMode) !== null || get(estateFurnitureEditorActive)
    const targetingWater = get(fishingTargeting)
    const intent = inputHandler.processCanvasClick(
      event,
      {
        groundOnly,
        movementOnly,
        fishingTargeting: targetingWater,
        camera,
        monsterMeshes: options?.skipMonsters ? [] : monsterMeshes,
        npcMeshes,
        doorMeshes,
        objectMeshes,
        propMeshes,
        groundItemMeshes,
        tipHatMeshes,
        stallMeshes,
        mealMeshes,
        groundMeshes,
        playerPosition: {
          x: currentPlayer!.position.x,
          y: currentPlayer!.position.y,
          z: currentPlayer!.position.z,
        },
        playerVisualFloorLevel: get(playerVisualFloorLevel),
        resolveHousingStairTarget: (floorLevel, x, y, z, stairFloor) =>
          housingManager.stairLandingTargetAt(floorLevel, x, y, z, stairFloor),
        isMonsterGone,
        canCastFishing:
          !movementOnly &&
          abilityEquipmentAllowed(FISHING.id, get(inventoryStore).equipped) &&
          currentPassabilityFloor() === 0,
        waterSurfaceAt,
      },
      options?.rect ?? renderer.domElement.getBoundingClientRect()
    )
    if (
      !movementOnly &&
      !groundOnly &&
      !targetingWater &&
      (intent.type === 'move_to_ground' || intent.type === 'none')
    ) {
      return (
        (options?.skipMonsters ? null : hoveredMonsterAttackIntent()) ??
        hoveredNpcInteractIntent() ??
        intent
      )
    }
    return intent
  }

  /** Right-click on an NPC: open the context menu with the interactions the
   *  NPC's data supports (doc/ECONOMY.md "거래 진입 UI"). Right-click on a
   *  player offers to report the picture on their cape, which is the only
   *  brake on what people print (doc/CAPE_CUSTOMIZATION.md). */
  function handleNpcContextMenu(event: MouseEvent, rect?: DOMRect) {
    if (!currentPlayer || currentPlayer.health <= 0) return
    const intent = processClickIntent(event, false, {
      skipMonsters: true,
      rect,
    })
    if (intent.type === 'interact_object' && intent.objectType === AID_COT) {
      const cot = get(estateChests).get(intent.objectId)
      if (cot && get(accountCharacterIds).includes(cot.owner_id)) {
        const current = cot.shelter ?? 'Estate'
        npcContextMenu.set({
          npcName: translate('shelter.menuTitle'),
          screenX: event.clientX,
          screenY: event.clientY,
          entries: SHELTER_ACCESS.map((access) => ({
            label: `${access === current ? '✓ ' : ''}${translate(shelterAccessKey(access))}`,
            action: () => networkManager.sendSetShelterAccess(cot.id, access),
          })),
        })
        return
      }
    }
    if (intent.type === 'interact_npc') {
      const npc = get(gameStore).otherPlayers.get(intent.playerId)
      if (npc?.isOfficialNpc) {
        const caps = getNpcCapabilities(npc.name)
        const entries = [
          { label: translate('menu.talk'), action: () => requestChatFocus() },
        ]
        if (npc.name === npcNameById('pet_keeper'))
          entries.push({
            label: translate('pet.title'),
            action: () => visitShelter(intent),
          })
        if (npc.name === npcNameById('pawnbroker'))
          entries.push({
            label: translate('pawnshop.title'),
            action: () => visitPawnshop(intent),
          })
        if (npc.name === npcNameById('chef')) {
          entries.push({
            label: translate('trade.payInnBill'),
            action: () => viewInnBill(intent),
          })
        }
        if (caps.trade) {
          entries.push({
            label: translate('trade.title'),
            action: () => tradeWithNpc(intent),
          })
        }
        if (
          npc.name === MERGER_OFFICIANT &&
          get(familyInfo)?.my_rank === FAMILY_RANK_HEAD
        ) {
          entries.push({
            label: translate('family.pledge'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => mergerPledgeOpen.set(true)
              ),
          })
        }
        if (npc.name === BLESSER) {
          entries.push({
            label: translate('bless.menu'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => networkManager.sendAskBlessing(intent.playerId)
              ),
          })
        }
        if (isMaidManager(npc.name)) {
          entries.push({
            label: translate('maid.menu'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => networkManager.sendMaidDeskVisit(intent.playerId)
              ),
          })
          entries.push({
            label: translate('mercenary.menu'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => networkManager.sendMercenaryDeskVisit(intent.playerId)
              ),
          })
        }
        if (npc.name === GUARD_CAPTAIN) {
          entries.push({
            label: translate('impound.menu'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => openImpound(intent.playerId)
              ),
          })
          entries.push({
            label: translate('watch.menu'),
            action: () =>
              approachAndAct(
                { position: intent.position, ...NPC_TRADE_APPROACH },
                () => networkManager.sendWatchShiftVisit(intent.playerId)
              ),
          })
        }
        // A day recruit keeps beside the watch sergeant.
        if (npc.rank === 'sergeant' && get(watchDuty)) {
          const following = get(followTarget)?.id === intent.playerId
          entries.push({
            label: translate(following ? 'follow.stop' : 'follow.start'),
            action: () => toggleFollow(intent.playerId, npc.name),
          })
        }
        npcContextMenu.set({
          npcName: npc.name,
          screenX: event.clientX,
          screenY: event.clientY,
          entries,
        })
        return
      }
    }

    const playerId = inputHandler.pickPlayer(event, camera, playerMeshes, rect)
    if (playerId === null) return
    const player = get(gameStore).otherPlayers.get(playerId)
    if (!player || player.isOfficialNpc) return
    const entries: NpcMenuEntry[] = []
    if (canInviteToParty(get(partyRoster), currentPlayer?.id, playerId)) {
      entries.push({
        label: translate('friends.inviteParty'),
        action: () => networkManager.sendPartyInvite(player.name),
      })
    }
    if (player.gear.back_texture) {
      entries.push({
        label: translate('menu.reportCape'),
        action: () => networkManager.sendReportCapeTexture(playerId),
      })
    }
    if (entries.length === 0) return
    npcContextMenu.set({
      npcName: player.name,
      screenX: event.clientX,
      screenY: event.clientY,
      entries,
    })
  }

  /** The monster or player under a targeting click. */
  function actorAt(event: MouseEvent, playerMeshes: THREE.Object3D[]) {
    return inputHandler.processHover(event, {
      camera,
      objectMeshes: [],
      tipHatMeshes: [],
      stallMeshes: [],
      mealMeshes: [],
      propMeshes: [],
      groundItemMeshes: [],
      monsterMeshes: monsterHoverMeshes,
      playerMeshes,
      isHoverable,
      ownerName,
    })
  }

  let lastWatchMarkerAt = -Infinity

  function placeWatchMarker(event: MouseEvent) {
    if (!currentPlayer) return
    const now = performance.now()
    if (now - lastWatchMarkerAt < 1000) return
    const intent = processClickIntent(event, true)
    if (intent.type !== 'move_to_ground') return
    const { x, y, z } = intent.position
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z))
      return
    const currentFloor = get(ownPlayerFloor)
    const floorLevel =
      currentFloor < 0
        ? currentFloor
        : passability_goal_floor_at(x, z, y, y, currentFloor)
    if (!networkManager.sendWatchMarker(x, y, z, floorLevel)) return
    lastWatchMarkerAt = now
    setWatchMarker(x, y, z, floorLevel)
  }

  function handleRightClickTargetSwitch(
    event: MouseEvent,
    rect: DOMRect
  ): boolean {
    if (
      !currentPlayer ||
      currentPlayer.health <= 0 ||
      get(fishingTargeting) ||
      (monsterMeshes.length === 0 && monsterHoverMeshes.length === 0)
    )
      return false
    const candidates = inputHandler.pickMonsters(
      event,
      {
        camera,
        monsterMeshes,
        monsterHoverMeshes,
        isMonsterGone,
      },
      rect
    )
    const chosen = pickNextMonsterTarget(
      candidates,
      combatController.targetMonsterId
    )
    if (!chosen) return false

    npcContextMenu.set(null)
    cancelPendingHover()
    lastHoverRaycast = performance.now()
    setHoverTarget({ kind: 'monster', monsterId: chosen.monsterId })
    enqueuePlayerControlEvent({
      type: 'canvas_intent',
      intent: chosen,
      editorMode: false,
    })
    return true
  }

  function handleCanvasClickIntent(event: MouseEvent) {
    if (serverHoldsPosition()) return
    if (get(inspectionTargeting)) {
      if (event.button !== 0) return
      const hover = actorAt(event, playerHoverMeshes)
      const target = takeInspectionTarget(
        hover?.kind === 'monster'
          ? { kind: 'monster', monster_id: hover.monsterId }
          : hover?.kind === 'player'
            ? { kind: 'player', player_id: hover.playerId }
            : null,
        get(inventoryStore).equipped
      )
      if (target)
        networkManager.sendUseAbility(
          AUSCULTATION.id,
          target.kind === 'monster' ? target.monster_id : null,
          target.kind === 'player' ? target.player_id : null
        )
      return
    }
    if (get(chargeTargeting)) {
      if (event.button !== 0) return
      const hover = actorAt(event, [])
      if (hover?.kind !== 'monster') return
      cancelChargeTargeting()
      if (beginAbility(VALHALLA_CHARGE.id))
        networkManager.sendUseAbility(VALHALLA_CHARGE.id, hover.monsterId)
      return
    }
    if (event.button === 0 && $cameraRotationEnabled && !get(fishingTargeting))
      return
    const editorMode =
      $mapEditorMode ||
      $housingEditorMode ||
      get(landscapingMode) !== null ||
      get(estateFurnitureEditorActive)
    if (event.button === 2 && !editorMode) {
      const rect = renderer.domElement.getBoundingClientRect()
      if (handleRightClickTargetSwitch(event, rect)) return
      handleNpcContextMenu(event, rect)
      return
    }
    const playerControlEvent = createCanvasIntentEvent({
      event,
      editorMode,
      currentPlayer,
      processIntent: () => processClickIntent(event),
    })
    if (!playerControlEvent) return
    if (
      get(fishingTargeting) &&
      playerControlEvent.type === 'canvas_intent' &&
      playerControlEvent.intent.type === 'none'
    ) {
      reportSkillFailure(
        translate('fishing.clickWater', { distance: max_cast_distance_m() })
      )
      return
    }

    enqueuePlayerControlEvent(playerControlEvent)
    return (
      !editorMode &&
      playerControlEvent.type === 'canvas_intent' &&
      playerControlEvent.intent.type === 'move_to_ground'
    )
  }

  function handleCanvasDragMove(event: MouseEvent) {
    if (
      serverHoldsPosition() ||
      !currentPlayer ||
      currentPlayer.health <= 0 ||
      $cameraRotationEnabled ||
      $mapEditorMode ||
      $housingEditorMode ||
      get(landscapingMode) !== null ||
      get(estateFurnitureEditorActive) ||
      get(inspectionTargeting) ||
      get(fishingTargeting) ||
      get(chargeTargeting) ||
      inputHandler.hasKeysPressed
    )
      return
    const intent = processClickIntent(event, true)
    if (intent.type === 'move_to_ground') {
      enqueuePlayerControlEvent({
        type: 'canvas_intent',
        intent,
        editorMode: false,
      })
    }
  }

  function createPlayerControlEventActions(): PlayerControlEventActions {
    return {
      attackMonster,
      toggleDoor,
      toggleDungeonDoor,
      interactObject,
      pickupItem,
      interactNpc: (intent) => {
        const npc = get(gameStore).otherPlayers.get(intent.playerId)
        if (!npc?.isOfficialNpc) return
        // Click default per NPC kind: merchants open their shop, everyone
        // else starts a conversation. Right-click offers both explicitly.
        if (isMaidManager(npc.name)) {
          approachAndAct(
            { position: intent.position, ...NPC_TRADE_APPROACH },
            () => networkManager.sendMaidDeskVisit(intent.playerId)
          )
          return
        }
        const caps = getNpcCapabilities(npc.name)
        if (npc.name === npcNameById('pawnbroker')) {
          visitPawnshop(intent)
          return
        }
        if (npc.name === npcNameById('chef')) {
          viewInnBill(intent)
          return
        }
        if (caps.defaultAction === 'trade') {
          tradeWithNpc(intent)
        } else {
          requestChatFocus()
        }
      },
      tipHat,
      tradeAtStall,
      eatMeal,
      inspectAltar,
      openNoticeBoard,
      openMailbox,
      useWatchRack,
      toggleObjectDoor,
      breakProp,
      mineProp,
      pushCart,
      pullLift,
      useCrystal,
      openProp,
      moveToGround: (position, sprinting) => {
        const snapped = dungeonManager.snapDescentWallClick(
          position.x,
          position.z,
          position.y
        )
        const target = snapped ?? position
        handleClickToMove(target, {
          sprinting,
          stopAtHouseEntrance: true,
        })
      },
      castFishing: (intent) => {
        if (!currentPlayer || currentPlayer.health <= 0) return
        const boating = currentPlayer.mount === 'rowboat'
        if (
          boating &&
          !fishing_is_stern_cast(
            shortestWrappedDeltaX(currentPlayer.position.x, intent.position.x),
            intent.position.z - currentPlayer.position.z,
            playerRotation
          )
        ) {
          addChatMessage({
            text: translate('fishing.behindBoat'),
            sender: 'system',
          })
          return
        }
        cancelFishingTargeting()
        // Movement would cancel the cast on the next waypoint send.
        clearCombat()
        stopMovement()
        if (!boating) faceTowards(intent.position.x, intent.position.z)
        // Sync heading before the server validates the cast direction.
        turnInPlace(playerRotation)
        networkManager.sendFishingCast(intent.position)
      },
      requestMove: handleClickToMove,
      onInteractionFinished,
      onPickupGrab,
      onInteractionRejected: () => {
        if (playerState.state === 'interact') exitObjectInteraction(false)
      },
    }
  }

  function dispatchPlayerControlEvent(event: PlayerControlEvent) {
    if (serverHoldsPosition() && event.type === 'canvas_intent') return
    // A fresh click supersedes the armed walk-up action, even one that starts
    // no movement of its own (a cast, an in-reach interaction). A click that
    // hit nothing at all shouldn't cancel the walk the player is already on.
    if (event.type === 'canvas_intent' && event.intent.type !== 'none') {
      cancelAutoTravel()
      clearDoorInteractionRetry()
      const m = movingState()
      if (m) m.approach = null
    }
    dispatchQueuedPlayerControlEvent(event, createPlayerControlEventActions())
  }

  const playerControlMachine = createLocalPlayerControlMachine({
    dispatchEvent: dispatchPlayerControlEvent,
    stateActions: {
      onInteractionFinished,
      onPickupGrab,
      onInteractionRejected: () => {
        if (playerState.state === 'interact') exitObjectInteraction(false)
      },
      handleInteractKey: checkInteraction,
      handleKeyboard: updateKeyboardMovement,
      tick: updatePlayerMovement,
      onServerMoveExit: () => serverMovement.clear(),
      onPickupExit: finishPendingPickup,
    },
  })

  let watchedId: number | null = null
  let watchedFloor: number | undefined
  let syncedFloor: number | undefined
  if (watchMode) {
    onDestroy(watchedPlayerId.subscribe((id) => (watchedId = id)))
    onDestroy(
      gameStore.subscribe((state) => {
        watchedFloor =
          watchedId === null
            ? undefined
            : state.otherPlayers.get(watchedId)?.floorLevel
      })
    )
  }

  /** Watching: the camera, terrain and floor follow the watched character as
   *  it is drawn among the other players; nothing here acts. */
  function followWatchedPlayer() {
    if (watchedId === null || !currentPlayer) return
    const pose = remotePlayerManager.players.get(watchedId)
    if (!pose) return
    const { x, y, z } = pose.position
    const here = currentPlayer.position
    if (
      here.x !== x ||
      here.y !== y ||
      here.z !== z ||
      currentPlayer.rotation !== pose.rotation
    )
      writePlayerPosition(pose.position, pose.rotation)
    if (watchedFloor === undefined || watchedFloor === syncedFloor) return
    syncedFloor = watchedFloor
    syncOwnFloor(watchedFloor, x, z)
  }

  export function updatePlayerControl(
    deltaTime: number,
    options: PlayerControlUpdateOptions
  ) {
    stepPlayerControl(deltaTime, options)
    rideLift()
  }

  /** Keep the player's feet on a lift's car; the server's Y has none. */
  function rideLift() {
    const depth = get(currentDungeonDepth)
    if (!currentPlayer || depth < 1) return
    const { x, y, z } = currentPlayer.position
    const liftY = dungeonManager.liftGroundAt(depth, x, z)
    if (liftY !== null && Math.abs(liftY - y) > 1e-4)
      writePlayerPosition({ x, y: liftY, z }, currentPlayer.rotation)
  }

  function stepPlayerControl(
    deltaTime: number,
    options: PlayerControlUpdateOptions
  ) {
    if (watchMode) {
      followWatchedPlayer()
      return
    }
    if ($localHeldInPlace) return
    if (chargeDash) {
      advanceChargeDash(chargeDash)
      return
    }
    if (options.editorMode) {
      if (serverMovement.active || serverMovement.stopping) stopMovement()
      cancelAutoTravel()
      keyboardSender.clear()
    }
    const skillState = get(daggerSkillState)
    const hasDagger = abilityEquipmentAllowed(
      DAGGER_SKILL.clip,
      $inventoryStore.equipped
    )
    if (
      options.editorMode ||
      !currentPlayer ||
      !isAbilityAvailable(DAGGER_SKILL.clip, currentPlayer.characterClass) ||
      currentPlayer.health <= 0 ||
      !hasDagger ||
      isMounted(currentPlayer)
    ) {
      if (skillState.queued)
        daggerSkillState.update((state) => ({ ...state, queued: false }))
      if (currentPlayer && get(daggerSkillCasts).has(currentPlayer.id))
        clearDaggerCast(currentPlayer.id)
    }
    playerControlMachine.update(deltaTime, options)
  }

  // Hover overlays: signpost speech bubble, ground-item, prop and monster names.
  // Driven by pointermove (event-based, not per-frame) and raycast only against
  // those groups, throttled to ~20 Hz — negligible cost.
  let lastHoverRaycast = 0
  let lastHoverKey: string | null = null
  let hoverTrailing: ReturnType<typeof setTimeout> | null = null
  let pendingHoverEvent: MouseEvent | null = null

  const isMonsterGone = (id: string) => monsterManager.isGone(id)

  // An item being picked up is hidden through its parent's `visible`, which
  // raycasts ignore — so a hit on one that is gone or already in hand doesn't
  // count. A corpse likewise names nothing; both let the ray look past them.
  function isHoverable(target: HoverTarget): boolean {
    if (target.kind === 'groundItem') {
      const item = groundItemManager.items.get(target.instanceId)
      return !!item && !item.inHand
    }
    if (target.kind === 'monster') return !isMonsterGone(target.monsterId)
    if (target.kind === 'player') {
      const player = get(gameStore).otherPlayers.get(target.playerId)
      return !!player && player.health > 0
    }
    return true
  }

  /** Display name for a player id (stall owner labels), self included. */
  function ownerName(playerId: number): string | null {
    const state = get(gameStore)
    if (state.currentPlayer?.id === playerId) {
      return state.currentPlayer.name ?? null
    }
    return state.otherPlayers.get(playerId)?.name ?? null
  }

  function cancelPendingHover() {
    if (hoverTrailing) {
      clearTimeout(hoverTrailing)
      hoverTrailing = null
    }
    pendingHoverEvent = null
  }

  function setHoverTarget(target: HoverTarget | null) {
    const key = hoverTargetKey(target)
    if (key === lastHoverKey) return
    lastHoverKey = key
    hoverTarget.set(target)
  }

  function runHover(event: MouseEvent) {
    if (get(landscapingMode) || get(estateFurnitureEditorActive)) {
      clearHover()
      return
    }
    lastHoverRaycast = performance.now()
    const target = inputHandler.processHover(event, {
      camera,
      objectMeshes,
      tipHatMeshes,
      stallMeshes,
      mealMeshes,
      propMeshes,
      groundItemMeshes,
      monsterMeshes: monsterHoverMeshes,
      playerMeshes: playerHoverMeshes,
      isHoverable,
      ownerName,
    })
    setHoverTarget(target)
  }

  function handlePointerHover(event: MouseEvent) {
    pendingHoverEvent = event
    const dt = performance.now() - lastHoverRaycast
    if (dt >= 50) {
      if (hoverTrailing) {
        clearTimeout(hoverTrailing)
        hoverTrailing = null
      }
      runHover(event)
    } else if (!hoverTrailing) {
      // Trailing edge: process the final position after the throttle window so a
      // quick flick off a signpost (then stop, without leaving the canvas)
      // doesn't strand the bubble over empty ground.
      hoverTrailing = setTimeout(() => {
        hoverTrailing = null
        if (pendingHoverEvent) runHover(pendingHoverEvent)
      }, 50 - dt)
    }
  }

  function clearHover() {
    cancelPendingHover()
    setHoverTarget(null)
  }

  // Crossing a dungeon boundary swaps the visible entity layers wholesale;
  // a resting cursor would otherwise keep a stale snapshot hover. Subscribed
  // below the hover state it clears: subscribe fires its callback right here,
  // and the `let`s above are TDZ until their declarations run.
  onDestroy(currentDungeonDepth.subscribe(() => clearHover()))

  onMount(() => {
    const unsubscribeAttackStop = combatController.attackStopRequested.on(
      (requestId) => networkManager.stopPlayerAttack(requestId)
    )
    const unsubscribeDaggerQueue = daggerSkillState.subscribe(({ queued }) => {
      if (queued === lastQueuedDaggerSkill) return
      lastQueuedDaggerSkill = queued
      if (combatController.attackRequested)
        networkManager.setPlayerAttackSkill(
          combatController.attackRequestId,
          queued
        )
    })
    const unsubscribeHeldInPlace = localHeldInPlace.subscribe((held) => {
      if (!held) return
      cancelAutoTravel()
      combatController.cancelCombat()
      abandonLocalActions()
      keyboardSender.clear()
      transitionTo('idle')
      updatePlayerState()
    })
    const canvasCursor = renderer.domElement.style.cursor
    const unsubscribeTargeting = derived(
      [inspectionTargeting, fishingTargeting, chargeTargeting],
      ([inspecting, fishing, charging]) =>
        inspecting || fishing ? 'stop' : charging ? 'aim' : null
    ).subscribe((mode) => {
      renderer.domElement.style.cursor = mode ? 'crosshair' : canvasCursor
      if (mode !== 'stop' || !currentPlayer) return
      cancelAutoTravel()
      combatController.cancelCombat()
      clearPropSwingTimers()
      const movement = movingState()
      if (movement) movement.approach = null
      stopMovement()
      stopAndFace(playerRotation)
    })
    const unsubscribeTravel = travelDestination.subscribe((destination) => {
      const wasTravelling = autoTravelTarget !== null
      autoTravelTarget = destination
      travelPlayerId = destination ? (currentPlayer?.id ?? null) : null
      travelProgressPosition = null
      travelStalledMs = 0
      travelPlanCooldownMs = 0
      if (wasTravelling || (destination && isMovingNow())) {
        const m = movingState()
        if (m) m.approach = null
        stopMovement()
        if (currentPlayer && currentPlayer.health > 0 && !get(teleportLoading))
          stopAndFace(playerRotation)
      }
      if (!destination) return
      clearStandUpTimer()
      clearPropSwingTimers()
      clearDoorInteractionRetry()
      dungeonManager.clearPendingProp()
      const interaction = getInteractionExitKind(playerState)
      if (interaction === 'pickup') exitPickupInteraction()
      if (interaction === 'object') exitObjectInteraction()
      updateAutoTravel(0)
      combatController.cancelCombat()
    })
    const unsubscribeTeleport = teleportLoading.subscribe((loading) => {
      if (loading) {
        serverMovement.clear(false)
        if (playerControlMachine.stateName === 'picking_up')
          exitPickupInteraction()
        else if (playerControlMachine.stateName === 'moving')
          transitionTo('idle')
        cancelAutoTravel()
      }
    })
    const unsubscribeTravelPlayer = gameStore.subscribe((state) => {
      if (
        !state.isConnected ||
        !state.currentPlayer ||
        state.currentPlayer.id !== travelPlayerId ||
        state.currentPlayer.health <= 0
      )
        cancelAutoTravel()
    })
    const enterPlacementMode = (mode: unknown) => {
      if (!mode) return
      cancelAutoTravel()
      clearStandUpTimer()
      clearPropSwingTimers()
      currentSpeed = 0
      clickSprinting = false
      transitionTo('idle')
      updatePlayerState()
    }
    const unsubscribeLandscapingMode =
      landscapingMode.subscribe(enterPlacementMode)
    const unsubscribeFurnitureMode =
      estateFurniturePlacementMode.subscribe(enterPlacementMode)
    const unsubscribeFurnitureSelection =
      estateFurnitureSelectionMode.subscribe(enterPlacementMode)
    preloadSwordHitSound()
    preloadSwordMissSound()
    preloadMonsterSounds()
    preloadMonsterSkillSounds()
    preloadPlayerHurtSounds()
    preloadPlayerDeathSounds()
    preloadPropSounds()
    preloadLevelUpSound()
    preloadBowSounds()
    preloadFishingSounds()

    const removeWatchClickHandler = watchMode
      ? registerWatchClickHandler(placeWatchMarker)
      : () => {}
    const removeInputListeners = inputHandler.setupEventListeners(
      renderer.domElement,
      handleCanvasClickIntent,
      handleCanvasDragMove,
      () => keyboardSender.clear()
    )

    const canvas = renderer.domElement
    // Ignore pointerleave caused by OrbitControls capturing on the wrapper.
    const handlePointerLeave = (e: PointerEvent) => {
      if (e.relatedTarget instanceof Node && e.relatedTarget.contains(canvas))
        return
      clearHover()
    }
    canvas.addEventListener('pointermove', handlePointerHover)
    canvas.addEventListener('pointerleave', handlePointerLeave)

    const unsubscribeMovePath = networkManager.movePath.on((path) => {
      if (
        !currentPlayer ||
        currentPlayer.health <= 0 ||
        serverHoldsPosition()
      ) {
        serverMovement.clear(false)
        return
      }
      if (!serverMovement.acceptPath(path, currentPlayer.position)) return
      officialPosition = { ...path.position }
      syncOwnFloor(path.floor_level, path.position.x, path.position.z)
    })
    const unsubscribeMoveProgress = networkManager.moveProgress.on(
      (progress) => {
        if (
          !currentPlayer ||
          currentPlayer.health <= 0 ||
          serverHoldsPosition()
        ) {
          serverMovement.clear(false)
          return
        }
        if (progress.status === 'stopped' && serverMovement.awaitingStop) {
          const attacking = playerControlMachine.stateName === 'attacking'
          const stoppedPosition = attacking
            ? holdBackwardStopPosition(
                currentPlayer.position,
                progress.position,
                playerRotation
              )
            : progress.position
          if (
            serverMovement.acceptStopped(
              stoppedPosition === progress.position
                ? progress
                : { ...progress, position: stoppedPosition },
              {
                position: currentPlayer.position,
                rotation: playerRotation,
                speed: currentSpeed,
              },
              attacking
            )
          ) {
            officialPosition = { ...progress.position }
            if (
              !serverMovement.active &&
              playerControlMachine.stateName !== 'object_interacting'
            ) {
              syncOwnFloor(
                progress.floor_level,
                progress.position.x,
                progress.position.z
              )
              if (serverMovement.stopping) return
              applyStoppedPlayerPosition(stoppedPosition, progress.rotation)
            }
            return
          }
        }
        if (!serverMovement.acceptProgress(progress)) return
        officialPosition = { ...progress.position }
        syncOwnFloor(
          progress.floor_level,
          progress.position.x,
          progress.position.z
        )
        if (
          serverMovement.isCurrentRequest(progress.request_id) &&
          progress.status !== 'moving' &&
          progress.status !== 'searching'
        ) {
          const chaseTargetId = combatController.targetMonsterId
          if (
            progress.status === 'arrived' &&
            chaseTargetId &&
            !movingState()?.approach
          ) {
            const arrivedPos = holdBackwardStopPosition(
              currentPlayer.position,
              progress.position,
              playerRotation
            )
            writePlayerPosition(arrivedPos, progress.rotation)
            playerRotation = progress.rotation
            serverMovement.finish()
            combatController.holdInitialStopLead()
            initiateAttack(chaseTargetId)
            return
          }
          if (!['arrived', 'partial', 'blocked'].includes(progress.status)) {
            const movement = movingState()
            if (movement) movement.approach = null
          }
          writePlayerPosition(progress.position, progress.rotation)
          playerRotation = progress.rotation
          if (progress.status !== 'arrived' && progress.status !== 'stopped')
            cancelAutoTravel(translate('travel.blocked'))
          if (progress.status === 'rejected') serverMovement.clear()
          else serverMovement.finish()
          stopMovement()
          const push = settlingCartPush
          settlingCartPush = null
          if (push && progress.status === 'arrived') pushCartNow(...push)
        }
      }
    )
    const unsubscribeMoveConnection = gameStore.subscribe((state) => {
      if (!state.isConnected || !state.currentPlayer) {
        combatController.cancelCombat()
        serverMovement.clear(false)
        keyboardSender.reset()
        inputHandler.clearTransientInput()
      }
    })
    const unsubscribeInteraction = networkManager.interactionChanged.on(
      (interaction) => {
        void applyServerInteraction(interaction)
      }
    )
    const unsubscribeCharged = networkManager.playerCharged.on(beginChargeDash)
    const unsubscribeRelocated = networkManager.playerRelocated.on(
      (position, rotation) => {
        chargeDash = null
        interactionRevision++
        clearCombat()
        dungeonManager.clearPendingProp()
        settlingCartPush = null
        dropLocalMovement()
        officialPosition = { ...position }
        playerRotation = rotation
        writePlayerPosition(position, rotation)
        if (playerControlMachine.stateName === 'attacking') transitionTo('idle')
      }
    )
    const unsubscribeNetworkEvents = subscribePlayerNetworkEvents({
      isCurrentPlayerEligibleForRespawn: () =>
        !!currentPlayer && currentPlayer.health <= 0,
      isCurrentPlayer: (id) => !!currentPlayer && currentPlayer.id === id,
      isInteracting: () => playerState.state === 'interact',
      onRespawned: transitionToRespawned,
      onInteractionRejected: () =>
        enqueuePlayerControlEvent({ type: 'network_interaction_rejected' }),
    })

    return () => {
      combatController.cancelCombat()
      unsubscribeAttackStop()
      unsubscribeDaggerQueue()
      unsubscribeTargeting()
      cancelInspection()
      cancelFishingTargeting()
      cancelChargeTargeting()
      renderer.domElement.style.cursor = canvasCursor
      unsubscribeTravel()
      unsubscribeTeleport()
      unsubscribeHeldInPlace()
      unsubscribeTravelPlayer()
      travelDestination.set(null)
      removeWatchClickHandler()
      removeInputListeners()
      unsubscribeLandscapingMode()
      unsubscribeFurnitureMode()
      unsubscribeFurnitureSelection()
      canvas.removeEventListener('pointermove', handlePointerHover)
      canvas.removeEventListener('pointerleave', handlePointerLeave)
      clearHover()
      serverMovement.clear()
      unsubscribeMovePath()
      unsubscribeMoveProgress()
      unsubscribeMoveConnection()
      interactionRevision++
      unsubscribeInteraction()
      unsubscribeRelocated()
      unsubscribeCharged()
      unsubscribeNetworkEvents()
      playerControlMachine.dispose()
      clearStandUpTimer()
      clearPropSwingTimers()
      clearDoorInteractionRetry()
      // The store outlives this component (character select, logout).
      lastEmoteSync = null
      localEmoteAnim.set(null)
    }
  })
</script>

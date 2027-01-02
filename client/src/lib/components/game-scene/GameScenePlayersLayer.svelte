<script lang="ts">
  import { watchMode } from '../../stores/watchStore'
  import { setupPointShadow } from '../../utils/pointShadow'
  import {
    CRYSTAL_GLOW_SPEED,
    crystalGlowPhase,
  } from '../../effects/crystal-glow'
  import { T } from '@threlte/core'
  import * as THREE from 'three'
  import { get } from 'svelte/store'
  import { onMount } from 'svelte'
  import { warHornBlown } from '../../stores/estateDefenseStore'
  import { SvelteMap } from 'svelte/reactivity'
  import PlayerModel from '../PlayerModel.svelte'
  import ShelterAnimals, { shelterYard } from '../ShelterAnimals.svelte'
  import GameSceneAbilitiesLayer from './GameSceneAbilitiesLayer.svelte'
  import GameSceneEnchantSuccessLayer from './GameSceneEnchantSuccessLayer.svelte'
  import GameSceneLevelUpLayer from './GameSceneLevelUpLayer.svelte'
  import GameSceneMergerLayer from './GameSceneMergerLayer.svelte'
  import GameSceneRageAuraLayer from './GameSceneRageAuraLayer.svelte'
  import GameSceneTeleportLayer from './GameSceneTeleportLayer.svelte'
  import GameSceneEstateDefenseLayer from './GameSceneEstateDefenseLayer.svelte'
  import GameSceneGroundEruptionLayer from './GameSceneGroundEruptionLayer.svelte'
  import { teleportHiddenPlayers } from '../../stores/teleportEffectStore'
  import { serverGameTime } from '../../stores/timeStore'
  import type { EnchantSuccess } from '../../stores/enchantSuccessStore'
  import type { EnchantEffectAnchor } from '../../utils/playerEffectAnchors'
  import {
    applyEnchantLight,
    selectEnchantLight,
    type EnchantLight,
  } from '../../utils/enchantLight'
  import PlayerControl from '../PlayerControl.svelte'
  import type { PlayerControlEvent } from '../player-control/events'
  import type {
    ChatBubble,
    LocalPlayer,
    RemotePlayer,
  } from '../../stores/gameStore'
  import type { PlayerState } from '../../utils/movementUtils'
  import type Monster from '../Monster.svelte'
  import type { TerrainHeightManager } from '../../managers/terrainHeightManager'
  import { remotePlayerManager } from '../../managers/remotePlayerManager'

  import {
    applyTorchFlickerWorld,
    TORCH_BASE_INTENSITY,
    TORCH_BASE_DISTANCE,
    TORCH_BASE_DECAY,
    TORCH_BASE_POSITION,
    TORCH_SHADOW_FAR,
    TORCH_SHADOW_MAP_SIZE,
    TORCH_SHADOW_BIAS,
  } from '../../utils/torchFlicker'
  import {
    playerVisualFloorLevel,
    playerInsideHouseId,
  } from '../../stores/housingStore'
  import {
    currentDungeonDepth,
    currentDungeonId,
    floorStatues,
    sceneFloorLevel,
  } from '../../stores/dungeonStore'
  import { getDungeonEntrance } from '../../data/dungeonDefs'
  import {
    myFishing,
    fishingCatches,
    removeFishingCatch,
  } from '../../stores/fishingStore'
  import { FishingAnimationName } from '../../types/animations'
  import { housingManager } from '../../managers/housingManager'
  import { campfireManager } from '../../managers/campfireManager'
  import {
    shortestWrappedDeltaX,
    unwrapWorldXNear,
  } from '../../terrain/world-wrap'
  import { OFFSCREEN_Y } from '../../utils/house-geo-utils'
  import {
    isTorchItemDefId,
    localHeadLight,
    localTorchEquipped,
  } from '../../stores/inventoryStore'
  import { givesLight } from '../../data/itemDefs'
  import { LIGHT_WAKE, LIGHT_FADE } from '../../effects/radiance'

  const TORCH_OFFSET = new THREE.Vector3(
    TORCH_BASE_POSITION.x,
    TORCH_BASE_POSITION.y,
    TORCH_BASE_POSITION.z
  )
  const Y_AXIS = new THREE.Vector3(0, 1, 0)

  interface Props {
    camera: THREE.OrthographicCamera | undefined
    cameraInitialized: boolean
    currentPlayer: LocalPlayer | null
    otherPlayers: Map<number, RemotePlayer>
    remotePlayers: Map<number, PlayerState>
    chatBubbles: Map<number, ChatBubble>
    currentPlayerState: PlayerState
    terrainMeshes: (THREE.Mesh | undefined)[]
    housingGroup: THREE.Group | null
    dungeonGroup: THREE.Group | null
    doorMeshes: THREE.Object3D[]
    objectMeshes: THREE.Object3D[]
    propMeshes: THREE.Object3D[]
    groundItemMeshes: THREE.Object3D[]
    tipHatMeshes: THREE.Object3D[]
    stallMeshes: THREE.Object3D[]
    mealMeshes: THREE.Object3D[]
    monsterModels: (Monster | undefined)[]
    playerAttackDuration: number
    heightManager: TerrainHeightManager
    /** Baked water surface height at a world XZ (for fishing cast detection). */
    waterSurfaceAt?: (x: number, z: number) => number
    waterFoamMap?: THREE.Texture | null
    waterSunDirection?: THREE.Vector3 | null
    onStateChange: (newState: PlayerState) => void
    onPlayerControlEvent?: (event: PlayerControlEvent) => void
    onAttackDuration: (duration: number) => void
    onCurrentPlayerDyingFinished?: () => void
    isCurrentPlayerLoading?: boolean
    torchEffectsDisabled?: boolean
    playerControl?: PlayerControl
    currentPlayerModel?: PlayerModel | null
    otherPlayerModels?: (PlayerModel | undefined)[]
    torchLightCastsShadow?: boolean
    torchShadowMapSize?: number
    /** Per-frame provider of the current dungeon floor's wall-torch flame
     *  world-positions (empty when not underground). Pulled fresh each frame —
     *  the array is swapped on floor rebuild, so it must not be cached. */
    wallTorchPositions?: () => THREE.Vector3[]
    /** Per-frame provider of the dungeon floor's crystal glow positions. */
    crystalGlowPositions?: () => THREE.Vector3[]
    treeLightPositions?: () => THREE.Vector3[]
    /** World light positions of burning hearths (placed furniture). */
    hearthFirePositions?: () => THREE.Vector3[]
    /** Flame world-positions of wall torches placed in houses. */
    houseTorchPositions?: () => THREE.Vector3[]
    /** Outdoor wall torches and dungeon entrance braziers. */
    surfaceTorchPositions?: (rangeSq: number) => THREE.Vector3[]
  }

  let {
    camera,
    cameraInitialized,
    currentPlayer,
    otherPlayers,
    remotePlayers,
    chatBubbles,
    currentPlayerState,
    terrainMeshes,
    housingGroup,
    dungeonGroup,
    doorMeshes,
    objectMeshes,
    propMeshes,
    groundItemMeshes,
    tipHatMeshes,
    stallMeshes,
    mealMeshes,
    monsterModels,
    playerAttackDuration,
    heightManager,
    waterSurfaceAt,
    waterFoamMap = null,
    waterSunDirection = null,
    onStateChange,
    onPlayerControlEvent,
    onAttackDuration,
    onCurrentPlayerDyingFinished,
    isCurrentPlayerLoading = $bindable(false),
    torchEffectsDisabled = false,
    playerControl = $bindable<PlayerControl>(),
    currentPlayerModel = $bindable<PlayerModel | null>(null),
    otherPlayerModels = $bindable<(PlayerModel | undefined)[]>([]),
    torchLightCastsShadow = true,
    torchShadowMapSize = TORCH_SHADOW_MAP_SIZE,
    wallTorchPositions,
    crystalGlowPositions,
    treeLightPositions,
    hearthFirePositions,
    houseTorchPositions,
    surfaceTorchPositions,
  }: Props = $props()

  // Sync attack animation duration to remote player manager
  $effect(() => {
    remotePlayerManager.attackAnimationDuration = playerAttackDuration
  })

  // Local-player fishing stance: overrides only the 'idle' state, so
  // movement/attack win and the PlayerControl FSM stays untouched.
  let fishingCastDone = $state(false)
  $effect(() => {
    if ($myFishing.phase === 'casting') fishingCastDone = false
  })
  const localCatch = $derived(
    currentPlayer ? $fishingCatches.get(currentPlayer.id) : undefined
  )
  $effect(() => {
    for (const [id] of $fishingCatches) {
      const local = id === currentPlayer?.id
      const state = local ? currentPlayerState : remotePlayers.get(id)
      const health = local
        ? currentPlayer?.health
        : otherPlayers.get(id)?.health
      if (!state || state.state !== 'idle' || !health || health <= 0) {
        removeFishingCatch(id)
      }
    }
  })
  const fishingOverrideActive = $derived(
    ($myFishing.phase !== 'idle' || localCatch !== undefined) &&
      currentPlayerState.state === 'idle'
  )
  const effectivePlayerState = $derived(
    fishingOverrideActive ? 'interact' : currentPlayerState.state
  )
  const effectiveInteractionAnim = $derived(
    fishingOverrideActive
      ? $myFishing.phase === 'casting' && !fishingCastDone
        ? FishingAnimationName.CAST
        : FishingAnimationName.IDLE
      : currentPlayerState.interactionAnim
  )
  const effectiveInteractionCounter = $derived(
    fishingOverrideActive ? undefined : currentPlayerState.interactionCounter
  )

  // Visual floor: matches what remotes report, so a player on the stairs isn't
  // hidden from the floor they're still on. See playerVisualFloorLevel.
  let localFloorLevel = $derived($playerVisualFloorLevel)
  let localHouseId = $derived($playerInsideHouseId)
  let localDungeonDepth = $derived($currentDungeonDepth)
  let isUnderground = $derived(localDungeonDepth >= 1)
  const inCrystalCave = $derived(
    getDungeonEntrance($currentDungeonId)?.layoutStyle === 'crystal'
  )
  let nearShelter = $state(false)

  function isRemotePlayerVisible(
    remoteFloorLevel: number,
    pos: { x: number; y: number; z: number }
  ): boolean {
    // Dungeon: only players on the same depth are visible; from the
    // surface, underground players are hidden (and vice versa).
    if (localDungeonDepth >= 1) {
      return remoteFloorLevel === -localDungeonDepth
    }
    if (remoteFloorLevel < 0) return false
    const remoteHouse = housingManager.findHouseAtPoint(pos.x, pos.y, pos.z)
    if (localHouseId) {
      return (
        remoteFloorLevel === localFloorLevel && remoteHouse?.id === localHouseId
      )
    }
    return remoteHouse == null
  }

  let remoteVisibility = $derived.by(() => {
    const map = new SvelteMap<number, boolean>()
    for (const [id, player] of otherPlayers) {
      const rp = remotePlayers.get(id)
      map.set(
        id,
        rp ? isRemotePlayerVisible(player.floorLevel, rp.position) : false
      )
    }
    return map
  })

  let remoteModels = $derived(
    new SvelteMap(
      [...otherPlayers.keys()].map((id, index) => [
        id,
        otherPlayerModels[index],
      ])
    )
  )

  const modelFor = (id: number) =>
    id === currentPlayer?.id ? currentPlayerModel : remoteModels.get(id)

  onMount(() =>
    warHornBlown.on((id, gain) => void modelFor(id)?.playWarHorn(gain))
  )

  function getAbilityAnchor(
    id: number,
    shield: boolean,
    target: THREE.Vector3
  ) {
    const local = id === currentPlayer?.id
    if (
      local
        ? !currentPlayer || currentPlayer.health <= 0
        : !remoteVisibility.get(id) || (otherPlayers.get(id)?.health ?? 0) <= 0
    )
      return false
    const model = modelFor(id)
    if (!model) return false
    if (shield) return model.getShieldAnchor(target)
    const root = model.getModelGroup()
    if (!root) return false
    root.getWorldPosition(target)
    return true
  }

  function getEnchantAnchor(
    event: EnchantSuccess,
    target: EnchantEffectAnchor
  ) {
    const local = event.playerId === currentPlayer?.id
    if (!local && !remoteVisibility.get(event.playerId)) return false
    return (
      modelFor(event.playerId)?.getEnchantAnchor(event.weapon, target) ?? false
    )
  }

  function setEnchantPose(playerId: number, until: number, weapon: boolean) {
    modelFor(playerId)?.setEnchantPoseUntil(until, weapon)
  }

  const effectLights: EnchantLight[] = []

  function effectLight() {
    if (!currentPlayer) return null
    effectLights.length = 0
    const enchant = enchantLayer?.getLight()
    if (enchant) effectLights.push(enchant)
    const levelUp = levelUpLayer?.getLight()
    if (levelUp) effectLights.push(levelUp)
    return selectEnchantLight(
      effectLights,
      currentPlayer.id,
      currentPlayer.position
    )
  }

  let enchantLayer: GameSceneEnchantSuccessLayer | undefined
  let levelUpLayer: GameSceneLevelUpLayer | undefined
  let mergerLayer: GameSceneMergerLayer | undefined
  let rageAuraLayer: GameSceneRageAuraLayer | undefined
  let teleportLayer: GameSceneTeleportLayer | undefined
  let estateDefenseLayer: GameSceneEstateDefenseLayer | undefined
  let groundEruptionLayer: GameSceneGroundEruptionLayer | undefined
  // One shadow light: enchantment, fire, local light, then nearby light.
  let unifiedTorchLight = $state<THREE.PointLight | undefined>(undefined)

  let unifiedTorchFlickerTime = 0
  // Radiance and light-giving headgear share the steady overhead light.
  const radianceStrengths = new SvelteMap<number, number>()

  function glowing(player: LocalPlayer | RemotePlayer) {
    return (
      !!player.radianceOn ||
      (player.id === currentPlayer?.id
        ? $localHeadLight
        : givesLight((player as RemotePlayer).gear.armor?.head))
    )
  }

  function updateRadianceStrength(
    player: LocalPlayer | RemotePlayer,
    dt: number
  ) {
    const previous = radianceStrengths.get(player.id) ?? 0
    const next =
      player.health <= 0
        ? 0
        : glowing(player)
          ? Math.min(1, previous + dt / LIGHT_WAKE)
          : Math.max(0, previous - dt / LIGHT_FADE)
    if (next > 0) radianceStrengths.set(player.id, next)
    else radianceStrengths.delete(player.id)
  }
  const _unifiedTorchTmp = new THREE.Vector3()
  const _torchOffsetTmp = new THREE.Vector3()

  // Wall-torch light pool: N shadowless PointLights parked on the nearest wall
  // torches (dungeon floors, house interiors). Always mounted so the scene's
  // PointLight count never changes — mounting on house entry caused a visible
  // pipeline-recompile stall. Unused slots idle at intensity 0. Shadows stay on
  // the single unified light, which skips the torch it already occupies.
  const WALL_TORCH_POOL_SIZE = 6
  /** Wall torches glow a touch dimmer than a held/player torch. */
  const WALL_TORCH_INTENSITY_SCALE = 0.65
  /** Beyond this (world metres) a pooled wall torch is left dark — keeps the
   *  shadowless glow from bleeding through walls into far rooms. */
  const WALL_TORCH_POOL_RANGE = 14
  const WALL_TORCH_POOL_RANGE_SQ = WALL_TORCH_POOL_RANGE * WALL_TORCH_POOL_RANGE
  const wallTorchSlots = Array.from({ length: WALL_TORCH_POOL_SIZE })
  let wallTorchLights = $state<(THREE.PointLight | undefined)[]>([])
  const wallTorchFlickerTimes = wallTorchSlots.map((_, i) => i * 0.7)
  /** Scratch reused each frame to rank wall torches by distance to the player. */
  const _wallTorchRanking: { idx: number; dist: number }[] = []
  let wallTorchPoolIdle = false

  // Glow pool: shadowless lights on the nearest crystal clusters underground
  // and on winter trees at night, always mounted like the wall-torch pool.
  const GLOW_POOL_SIZE = 2
  interface GlowStyle {
    color: THREE.Color
    intensity: number
    distance: number
    rangeSq: number
    speed: number
    /** Share of the intensity that pulses. */
    pulse: number
  }
  const CRYSTAL_GLOW: GlowStyle = {
    color: new THREE.Color('#4a78ff'),
    intensity: 6,
    distance: 7,
    rangeSq: 12 * 12,
    speed: CRYSTAL_GLOW_SPEED,
    pulse: 0.2,
  }
  const CAVE_CRYSTAL_GLOW: GlowStyle = {
    color: new THREE.Color('#c470f4'),
    intensity: 30,
    distance: 24,
    rangeSq: 24 * 24,
    speed: CRYSTAL_GLOW_SPEED,
    pulse: 0.15,
  }
  const TREE_GLOW: GlowStyle = {
    color: new THREE.Color('#ffb866'),
    intensity: 14,
    distance: 12,
    rangeSq: 45 * 45,
    speed: 0.9,
    pulse: 0.08,
  }
  const glowSlots = Array.from({ length: GLOW_POOL_SIZE })
  let glowLights = $state<(THREE.PointLight | undefined)[]>([])
  const _glowRanking: { idx: number; dist: number }[] = []
  let glowTime = 0
  let glowIdle = false
  const NO_POSITIONS: THREE.Vector3[] = []

  // The bearer's y already resolves house/dungeon floors, so don't resample terrain
  function setTorchTargetFromPose(
    x: number,
    z: number,
    y: number,
    rotation: number
  ): THREE.Vector3 {
    _torchOffsetTmp.copy(TORCH_OFFSET).applyAxisAngle(Y_AXIS, rotation)
    return _unifiedTorchTmp.set(
      x + _torchOffsetTmp.x,
      y + _torchOffsetTmp.y,
      z + _torchOffsetTmp.z
    )
  }

  /** Height above the fire bed where the campfire's light sits. */
  const CAMPFIRE_LIGHT_HEIGHT = 1.0
  /** A campfire further than this is left to the torches. */
  const CAMPFIRE_LIGHT_RANGE = 14
  const CAMPFIRE_LIGHT_RANGE_SQ = CAMPFIRE_LIGHT_RANGE * CAMPFIRE_LIGHT_RANGE
  /** A fire throws more light than a torch in hand. */
  const CAMPFIRE_INTENSITY_SCALE = 1.25
  const _fireLightTmp = new THREE.Vector3()

  /** Light position of the closest burning fire (campfire or hearth) within
   *  range. Surface only — the campfire layer hides underground. */
  function nearestFireLight(playerPos: {
    x: number
    z: number
  }): THREE.Vector3 | null {
    if (isUnderground) return null
    let bestDist = CAMPFIRE_LIGHT_RANGE_SQ
    let found = false
    for (const fire of campfireManager.fires.values()) {
      const dx = shortestWrappedDeltaX(playerPos.x, fire.x)
      const dz = fire.z - playerPos.z
      const dist = dx * dx + dz * dz
      if (dist < bestDist) {
        bestDist = dist
        found = true
        _fireLightTmp.set(fire.x, fire.y + CAMPFIRE_LIGHT_HEIGHT, fire.z)
      }
    }
    for (const fire of hearthFirePositions?.() ?? []) {
      const dx = shortestWrappedDeltaX(playerPos.x, fire.x)
      const dz = fire.z - playerPos.z
      const dist = dx * dx + dz * dz
      if (dist < bestDist) {
        bestDist = dist
        found = true
        _fireLightTmp.copy(fire)
      }
    }
    return found ? _fireLightTmp : null
  }

  /** Pick the unified shadow light's target. Returns the world position, the
   *  intensity it should burn at, and — when it landed on a wall torch — that
   *  torch's index (so the pool can skip it). */
  function computeUnifiedTorchTarget(wallPositions: THREE.Vector3[]): {
    target: THREE.Vector3
    wallIdx: number
    scale: number
    radiance?: boolean
  } | null {
    if (torchEffectsDisabled) return null
    if (!currentPlayer) return null
    // A campfire outshines any torch, held or not: the one light goes to the
    // fire while the player is near it.
    const fire = nearestFireLight(currentPlayer.position)
    if (fire) {
      return {
        target: _unifiedTorchTmp.set(
          unwrapWorldXNear(currentPlayer.position.x, fire.x),
          fire.y,
          fire.z
        ),
        wallIdx: -1,
        scale: CAMPFIRE_INTENSITY_SCALE,
      }
    }
    const localTorch = get(localTorchEquipped)
    const localRadiance = radianceStrengths.get(currentPlayer.id) ?? 0
    if (localTorch || localRadiance > 0) {
      const p = currentPlayer.position
      const radiance =
        glowing(currentPlayer) || (!localTorch && localRadiance > 0)
      return {
        target: radiance
          ? _unifiedTorchTmp.set(p.x, p.y + TORCH_BASE_POSITION.y, p.z)
          : setTorchTargetFromPose(p.x, p.z, p.y, currentPlayer.rotation),
        wallIdx: -1,
        scale: localTorch ? 1 : localRadiance,
        radiance,
      }
    }
    // No lit player torch: the nearest lit source — remote torch or wall torch,
    // ranked together by distance — takes the shadow-casting light.
    const playerPos = currentPlayer.position
    let bestDist = Infinity
    let bestRp: PlayerState | null = null
    let bestWallIdx = -1
    let bestRadiance = false
    let bestScale = 1
    for (const [id, player] of otherPlayers) {
      const rp = remotePlayers.get(id)
      const radiance = radianceStrengths.get(id) ?? 0
      const torch = isTorchItemDefId(player.gear.off_hand)
      if ((!torch && radiance <= 0) || !rp || !remoteVisibility.get(id))
        continue
      const dx = shortestWrappedDeltaX(playerPos.x, rp.position.x)
      const dz = rp.position.z - playerPos.z
      const dist = dx * dx + dz * dz
      if (dist < bestDist) {
        bestDist = dist
        bestRp = rp
        bestWallIdx = -1
        bestRadiance = glowing(player) || (!torch && radiance > 0)
        bestScale = torch ? 1 : radiance
      }
    }
    for (let i = 0; i < wallPositions.length; i++) {
      const w = wallPositions[i]
      const dx = w.x - playerPos.x
      const dz = w.z - playerPos.z
      const dist = dx * dx + dz * dz
      if (dist < bestDist) {
        bestDist = dist
        bestRp = null
        bestWallIdx = i
      }
    }
    if (bestWallIdx >= 0) {
      return {
        target: _unifiedTorchTmp.copy(wallPositions[bestWallIdx]),
        wallIdx: bestWallIdx,
        scale: WALL_TORCH_INTENSITY_SCALE,
      }
    }
    if (bestRp) {
      const displayX = unwrapWorldXNear(playerPos.x, bestRp.position.x)
      return {
        target: bestRadiance
          ? _unifiedTorchTmp.set(
              displayX,
              bestRp.position.y + TORCH_BASE_POSITION.y,
              bestRp.position.z
            )
          : setTorchTargetFromPose(
              displayX,
              bestRp.position.z,
              bestRp.position.y,
              bestRp.rotation
            ),
        wallIdx: -1,
        scale: bestScale,
        radiance: bestRadiance,
      }
    }
    return null
  }

  /** Park the pool's lights on the nearest wall torches (skipping `occupiedIdx`,
   *  already lit by the unified shadow light), idling the leftover slots. */
  function updateWallTorchPool(
    deltaTime: number,
    wallPositions: THREE.Vector3[],
    occupiedIdx: number
  ) {
    if (wallTorchLights.length === 0) return
    if (wallPositions.length === 0 && wallTorchPoolIdle) return
    wallTorchPoolIdle = wallPositions.length === 0
    rankNearest(
      wallPositions,
      WALL_TORCH_POOL_RANGE_SQ,
      _wallTorchRanking,
      occupiedIdx
    )
    for (let slot = 0; slot < wallTorchLights.length; slot++) {
      const light = wallTorchLights[slot]
      if (!light) continue
      const ranked = _wallTorchRanking[slot]
      if (ranked) {
        const w = wallPositions[ranked.idx]
        wallTorchFlickerTimes[slot] = applyTorchFlickerWorld(
          light,
          wallTorchFlickerTimes[slot],
          deltaTime,
          w.x,
          w.y,
          w.z,
          WALL_TORCH_INTENSITY_SCALE
        )
      } else {
        light.intensity = 0
      }
    }
  }

  /** Fill `out` with the positions within `rangeSq` of the player, nearest
   *  first, skipping `skipIdx`. */
  function rankNearest(
    positions: THREE.Vector3[],
    rangeSq: number,
    out: { idx: number; dist: number }[],
    skipIdx = -1
  ) {
    out.length = 0
    const playerPos = currentPlayer?.position
    if (!playerPos) return
    for (let i = 0; i < positions.length; i++) {
      if (i === skipIdx) continue
      const dx = positions[i].x - playerPos.x
      const dz = positions[i].z - playerPos.z
      const dist = dx * dx + dz * dz
      if (dist <= rangeSq) out.push({ idx: i, dist })
    }
    out.sort((a, b) => a.dist - b.dist)
  }

  /** Park the glow lights on the nearest sources with a slow pulse like
   *  their shimmer. */
  function updateGlowPool(
    deltaTime: number,
    positions: THREE.Vector3[],
    style: GlowStyle
  ) {
    if (positions.length === 0 && glowIdle) return
    glowIdle = positions.length === 0
    glowTime += deltaTime
    rankNearest(positions, style.rangeSq, _glowRanking)
    for (let slot = 0; slot < glowLights.length; slot++) {
      const light = glowLights[slot]
      if (!light) continue
      const ranked = _glowRanking[slot]
      if (!ranked) {
        light.intensity = 0
        continue
      }
      const p = positions[ranked.idx]
      light.position.copy(p)
      light.color.copy(style.color)
      light.distance = style.distance
      light.intensity =
        style.intensity *
        (1 -
          style.pulse +
          style.pulse * Math.sin(glowTime * style.speed + crystalGlowPhase(p)))
    }
  }

  const STATUE_NAME_RANGE = 5
  let statueModels = $state<(PlayerModel | undefined)[]>([])
  let nearStatues = $state<number[]>([])
  let proximityFrame = 0

  // Refresh nearby scenery and late-loading statue gear.
  export function updateNearbyModels() {
    if (proximityFrame++ % 10 !== 0) return
    for (const model of statueModels) model?.update(0)
    const here = currentPlayer?.position
    nearShelter =
      !!here &&
      !isUnderground &&
      Math.abs(here.x - shelterYard.x) < 60 &&
      Math.abs(here.z - shelterYard.z) < 60
    const near = (here ? ($floorStatues?.statues ?? []) : [])
      .filter(
        (statue) =>
          Math.hypot(
            shortestWrappedDeltaX(here!.x, statue.position.x),
            here!.z - statue.position.z
          ) < STATUE_NAME_RANGE
      )
      .map((statue) => statue.id)
    if (near.join() !== nearStatues.join()) nearStatues = near
  }

  export function updateUnifiedTorchFlicker(deltaTime: number) {
    teleportLayer?.update()
    estateDefenseLayer?.update()
    groundEruptionLayer?.update()
    enchantLayer?.update()
    levelUpLayer?.update()
    mergerLayer?.update()
    rageAuraLayer?.update(deltaTime)
    if (currentPlayer) updateRadianceStrength(currentPlayer, deltaTime)
    for (const player of otherPlayers.values())
      updateRadianceStrength(player, deltaTime)
    for (const id of radianceStrengths.keys())
      if (id !== currentPlayer?.id && !otherPlayers.has(id))
        radianceStrengths.delete(id)
    const torchSource = isUnderground
      ? wallTorchPositions
      : localHouseId != null
        ? houseTorchPositions
        : surfaceTorchPositions
    const wallPositions = torchEffectsDisabled
      ? NO_POSITIONS
      : (torchSource?.(WALL_TORCH_POOL_RANGE_SQ) ?? NO_POSITIONS)
    let occupiedWallIdx = -1
    if (
      unifiedTorchLight &&
      !applyEnchantLight(unifiedTorchLight, effectLight())
    ) {
      const result = computeUnifiedTorchTarget(wallPositions)
      if (result) {
        unifiedTorchLight.color.set(result.radiance ? '#fff2cd' : '#ffcc66')
        occupiedWallIdx = result.wallIdx
        unifiedTorchFlickerTime = applyTorchFlickerWorld(
          unifiedTorchLight,
          unifiedTorchFlickerTime,
          deltaTime,
          result.target.x,
          result.target.y,
          result.target.z,
          result.scale
        )
        if (result.radiance)
          unifiedTorchLight.intensity =
            TORCH_BASE_INTENSITY *
            result.scale *
            (1 + Math.sin(unifiedTorchFlickerTime * 2.3) * 0.014)
      } else {
        unifiedTorchLight.intensity = 0
      }
    }
    if (unifiedTorchLight)
      unifiedTorchLight.shadow.autoUpdate = unifiedTorchLight.intensity > 0
    updateWallTorchPool(deltaTime, wallPositions, occupiedWallIdx)
    let glowPositions = NO_POSITIONS
    let glowStyle = CRYSTAL_GLOW
    if (!torchEffectsDisabled && isUnderground) {
      glowPositions = crystalGlowPositions?.() ?? NO_POSITIONS
      if (inCrystalCave) glowStyle = CAVE_CRYSTAL_GLOW
    } else if (
      !torchEffectsDisabled &&
      localHouseId == null &&
      $serverGameTime?.isNight
    ) {
      glowPositions = treeLightPositions?.() ?? NO_POSITIONS
      glowStyle = TREE_GLOW
    }
    updateGlowPool(deltaTime, glowPositions, glowStyle)
  }

  export function getUnifiedTorchLight(): THREE.PointLight | undefined {
    return unifiedTorchLight
  }
</script>

<GameSceneTeleportLayer bind:this={teleportLayer} {currentPlayer} />
<GameSceneEstateDefenseLayer bind:this={estateDefenseLayer} {currentPlayer} />
<GameSceneGroundEruptionLayer bind:this={groundEruptionLayer} {currentPlayer} />
<GameSceneEnchantSuccessLayer
  bind:this={enchantLayer}
  {currentPlayer}
  getAnchor={getEnchantAnchor}
  setPose={setEnchantPose}
/>
<GameSceneLevelUpLayer
  bind:this={levelUpLayer}
  {currentPlayer}
  getAnchor={(id, target) => getAbilityAnchor(id, false, target)}
  setPose={(id, until) => modelFor(id)?.setLevelUpPoseUntil(until)}
/>
<GameSceneMergerLayer bind:this={mergerLayer} {currentPlayer} />
<GameSceneRageAuraLayer
  bind:this={rageAuraLayer}
  {currentPlayer}
  {otherPlayers}
  getAnchor={(id, target) => getAbilityAnchor(id, false, target)}
/>
{#if nearShelter}
  <ShelterAnimals />
{/if}
<GameSceneAbilitiesLayer
  {currentPlayer}
  getAnchor={getAbilityAnchor}
  getRotation={(id) =>
    id === currentPlayer?.id
      ? currentPlayer.rotation
      : (remotePlayers.get(id)?.rotation ?? 0)}
  roar={(id, audible) => modelFor(id)?.playRoar(audible)}
  pray={(id) => modelFor(id)?.playHeal()}
/>

{#if camera && currentPlayer}
  <PlayerControl
    bind:this={playerControl}
    {waterSurfaceAt}
    {onStateChange}
    {camera}
    {heightManager}
    groundMeshes={localDungeonDepth >= 1 && dungeonGroup
      ? [dungeonGroup]
      : [
          ...(terrainMeshes.filter(
            (mesh) => mesh !== undefined
          ) as THREE.Mesh[]),
          ...(housingGroup ? [housingGroup] : []),
        ]}
    monsterMeshes={monsterModels
      .map((model) => model?.getMeshGroup())
      .filter((group) => group !== undefined) as THREE.Group[]}
    monsterHoverMeshes={monsterModels
      .map((model) => model?.getHoverMeshGroup())
      .filter((group) => group !== undefined) as THREE.Group[]}
    npcMeshes={(otherPlayerModels ?? [])
      .map((model) => model?.getModelGroup())
      .filter(
        (group): group is THREE.Group =>
          group !== undefined && group.userData.npcPlayerId != null
      )}
    playerMeshes={(otherPlayerModels ?? [])
      .map((model) => model?.getModelGroup())
      .filter((group): group is THREE.Group => group !== undefined)}
    playerHoverMeshes={(otherPlayerModels ?? [])
      .map((model) => model?.getHoverMeshGroup())
      .filter((group): group is THREE.Group => group !== undefined)}
    {doorMeshes}
    {objectMeshes}
    {propMeshes}
    {groundItemMeshes}
    {tipHatMeshes}
    {stallMeshes}
    {mealMeshes}
    attackCooldown={playerAttackDuration}
  />
{/if}

{#if currentPlayer && cameraInitialized && camera && !watchMode}
  <!-- The face is part of the loaded body, so a new one needs a new model. -->
  {#key currentPlayer.appearance?.face}
    <PlayerModel
      bind:this={currentPlayerModel}
      teleportHidden={$teleportHiddenPlayers.has(currentPlayer.id)}
      position={currentPlayer.position}
      mount={currentPlayer.mount}
      pet={currentPlayer.pet}
      petFetch={currentPlayer.petFetch}
      name={currentPlayer.name}
      title={currentPlayer.title}
      family={currentPlayer.family}
      petrified={currentPlayer.petrified}
      isCurrentPlayer={true}
      floorLevel={$sceneFloorLevel}
      playerState={effectivePlayerState}
      catchPresentation={localCatch}
      interactionAnim={effectiveInteractionAnim}
      interactionCounter={effectiveInteractionCounter}
      danceBeatId={currentPlayer.id}
      interactOffsetY={currentPlayerState.interactOffsetY}
      attackCounter={currentPlayerState.attackCounter}
      hitCounter={currentPlayer.hitCounter}
      speed={currentPlayerState.speed}
      rotation={currentPlayerState.rotation}
      movementMode={currentPlayerState.movementMode}
      {camera}
      chatBubble={chatBubbles.get(currentPlayer.id)}
      characterClass={currentPlayer.characterClass}
      gender={currentPlayer.gender}
      appearance={currentPlayer.appearance}
      health={currentPlayer.health}
      maxHealth={currentPlayer.maxHealth}
      {onAttackDuration}
      onDyingFinished={onCurrentPlayerDyingFinished}
      onInteractionFinished={() => {
        // The finished cast hands over to the looping fishing idle; the event
        // still goes to the FSM, which ignores anims it didn't start.
        if (fishingOverrideActive) fishingCastDone = true
        onPlayerControlEvent?.({ type: 'anim_interaction_finished' })
      }}
      onPickupGrab={() => {
        onPlayerControlEvent?.({ type: 'anim_pickup_grab' })
      }}
      bind:isLoading={isCurrentPlayerLoading}
      lastDamageInfo={currentPlayer.lastDamageInfo}
      lastRegenInfo={currentPlayer.lastRegenInfo}
      lastGoldInfo={currentPlayer.lastGoldInfo}
      {heightManager}
      {waterSurfaceAt}
      {waterFoamMap}
      {waterSunDirection}
      {torchEffectsDisabled}
    />
  {/key}
{/if}

{#if cameraInitialized && camera}
  {#each [...otherPlayers.values()] as player, index (player.id)}
    {@const remotePlayer = remotePlayers.get(player.id)}
    {#if remotePlayer}
      {@const visible = remoteVisibility.get(player.id) ?? false}
      {@const displayX = currentPlayer
        ? unwrapWorldXNear(currentPlayer.position.x, remotePlayer.position.x)
        : remotePlayer.position.x}
      <!-- position.y is ground-resampled per tick by remotePlayerManager -->
      {@const baseY = remotePlayer.position.y}
      {@const caught = $fishingCatches.get(player.id)}
      {@const showingCatch =
        caught !== undefined && remotePlayer.state === 'idle'}
      {#key player.appearance?.face}
        <PlayerModel
          bind:this={otherPlayerModels[index]}
          teleportHidden={$teleportHiddenPlayers.has(player.id)}
          position={new THREE.Vector3(
            displayX,
            visible ? baseY : OFFSCREEN_Y,
            remotePlayer.position.z
          )}
          name={player.name}
          title={player.title}
          family={player.family}
          rank={player.rank}
          petrified={player.petrified}
          isCurrentPlayer={false}
          playerState={showingCatch ? 'interact' : remotePlayer.state}
          interactionAnim={showingCatch
            ? FishingAnimationName.IDLE
            : remotePlayer.interactionAnim}
          catchPresentation={visible ? caught : undefined}
          interactionCounter={remotePlayer.interactionCounter}
          danceBeatId={player.id}
          interactOffsetY={remotePlayer.interactOffsetY}
          attackCounter={remotePlayer.attackCounter}
          hitCounter={remotePlayerManager.hitCounters.get(player.id)}
          speed={remotePlayer.speed}
          rotation={remotePlayer.rotation}
          movementMode={remotePlayer.movementMode}
          {camera}
          chatBubble={chatBubbles.get(player.id)}
          characterClass={player.characterClass}
          gender={player.gender}
          appearance={player.appearance}
          health={player.health}
          maxHealth={player.maxHealth}
          lastDamageInfo={player.lastDamageInfo}
          lastRegenInfo={player.lastRegenInfo}
          mount={player.mount}
          pet={player.pet}
          petFetch={player.petFetch}
          gear={player.gear}
          {torchEffectsDisabled}
          npcPlayerId={player.isOfficialNpc ? player.id : undefined}
          remotePlayerId={player.id}
          floorLevel={player.floorLevel}
          {heightManager}
          {waterSurfaceAt}
          {waterFoamMap}
          {waterSunDirection}
          onInteractionFinished={() =>
            remotePlayerManager.handleInteractionFinished(player.id)}
        />
      {/key}
    {/if}
  {/each}

  {#if $floorStatues && $floorStatues.entranceId === $currentDungeonId && $floorStatues.depth === $currentDungeonDepth}
    {#each $floorStatues.statues as statue, index (statue.id)}
      <PlayerModel
        bind:this={statueModels[index]}
        position={statue.position}
        name={nearStatues.includes(statue.id) ? statue.label : ''}
        petrified
        isCurrentPlayer={false}
        playerState="idle"
        speed={0}
        rotation={statue.rotation}
        {camera}
        characterClass={statue.player.characterClass}
        gender={statue.player.gender}
        appearance={statue.player.appearance}
        health={1}
        maxHealth={0}
        gear={statue.player.gear}
        {torchEffectsDisabled}
        floorLevel={statue.player.floorLevel}
        {heightManager}
        {waterSurfaceAt}
        {waterFoamMap}
        {waterSunDirection}
      />
    {/each}
  {/if}

  <!-- Enchantment takes priority on the existing shadow light. -->
  {#if !torchEffectsDisabled}
    <T.PointLight
      bind:ref={unifiedTorchLight}
      oncreate={setupPointShadow}
      position={[0, 0, 0]}
      color="#ffcc66"
      intensity={0}
      distance={TORCH_BASE_DISTANCE}
      decay={TORCH_BASE_DECAY}
      castShadow={torchLightCastsShadow}
      shadow.autoUpdate={false}
      shadow.mapSize.width={torchShadowMapSize}
      shadow.mapSize.height={torchShadowMapSize}
      shadow.camera.near={1.5}
      shadow.camera.far={TORCH_SHADOW_FAR}
      shadow.bias={TORCH_SHADOW_BIAS}
      shadow.normalBias={0.005}
      shadow.radius={2}
    />

    <!-- Wall-torch glow pool: a fixed N of shadowless point lights, parked on the
         nearest wall torches each frame (see updateWallTorchPool). Always
         mounted so the light count never churns. -->
    {#each wallTorchSlots as _slot, i (i)}
      <T.PointLight
        bind:ref={wallTorchLights[i]}
        position={[0, 0, 0]}
        color="#ffcc66"
        intensity={0}
        distance={TORCH_BASE_DISTANCE}
        decay={TORCH_BASE_DECAY}
        castShadow={false}
      />
    {/each}
    {#each glowSlots as _slot, i (i)}
      <T.PointLight
        bind:ref={glowLights[i]}
        position={[0, 0, 0]}
        intensity={0}
        decay={TORCH_BASE_DECAY}
        castShadow={false}
      />
    {/each}
  {/if}
{/if}

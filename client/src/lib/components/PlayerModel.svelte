<script module lang="ts">
  import * as THREE from 'three'
  import { HOVER_SCALE_IDLE, stickyHoverScale } from '../utils/stickyHover'
  import {
    ensureFemaleSeatedSkirtClips,
    FEMALE_BOOTS_PROPERTY,
    femaleIdleSkirt,
    femaleSeatedSkirtClip,
    hasFemaleSeatedSkirtClips,
    loadFemaleSeatedCrossClips,
    loadFemaleSeatedSkirtClips,
  } from '../utils/femaleCharacter'

  const LOCAL_NAMETAG_RENDER_ORDER = 1000
  const DUNGEON_NAMETAG_RENDER_ORDER = 900
  const LOCAL_NAMETAG_OFFSET_PX = 8

  // Fixed character-sized hover box; every player shares the skeleton, so the
  // never-rendered proxy geometry/material are shared across instances too.
  const HOVER_BOX = { x: 0.9, y: 1.9, z: 0.9 }
  const HOVER_GEOMETRY = new THREE.BoxGeometry(
    HOVER_BOX.x,
    HOVER_BOX.y,
    HOVER_BOX.z
  )
  const HOVER_MATERIAL = new THREE.MeshBasicMaterial()
  const HOVER_SCALE_STICKY = stickyHoverScale(HOVER_BOX)

  // Retargeted clips are shared per character profile, so the additive
  // rebuild runs once per source clip instead of once per player.
  const additiveClipCache = new WeakMap<
    THREE.AnimationClip,
    THREE.AnimationClip
  >()

  function additiveUpperBodyClip(clip: THREE.AnimationClip) {
    const cached = additiveClipCache.get(clip)
    if (cached) return cached
    const additive = clip.clone()
    // Dropping position keeps the recoil in the body instead of shoving it.
    additive.tracks = additive.tracks.filter(
      (track) =>
        !track.name.endsWith('.position') &&
        track.name !== `Hips.${FEMALE_BOOTS_PROPERTY}` &&
        !track.name.startsWith(`${MODULAR_SWORD_ATTACHMENT}.`)
    )
    THREE.AnimationUtils.makeClipAdditive(additive)
    additiveClipCache.set(clip, additive)
    return additive
  }
</script>

<script lang="ts">
  import type { CharacterAppearance } from '../network/networkTypes'
  import { updatePeltPhysics } from '../effects/pelt-rig'
  import { updateValkyrieWings } from '../effects/valkyrie-wings'
  import { createSecondaryMotionScheduler } from '../effects/secondary-motion-scheduler'
  import { t, translate, type MessageKey } from '../i18n'
  import { visibleMana } from '../stores/gameStore'
  import {
    playPetCall,
    playPrimalRoarSound,
    playPropSound,
  } from '../managers/sfxManager'
  import {
    playerHealthDisplay,
    tempHealth,
  } from '../stores/playerHealthDisplay'
  import { RiderMotion } from '../utils/riderMotion'
  import { MovementRotation } from '../utils/movementRotation'
  import { FishingReel } from '../utils/fishingReel'
  import {
    WAR_HORN_CLIP,
    WAR_HORN_MODEL,
    WAR_HORN_PACK,
    WAR_HORN_RAISE_SECONDS,
  } from '../utils/warHorn'
  import { fishingReelStance, type FishingCatch } from '../stores/fishingStore'
  import {
    ENCHANT_WEAPON_ANIMATION,
    ENCHANT_LEFT_WEAPON_ANIMATION,
    ENCHANT_ARMOR_ANIMATION,
    ENCHANT_LEFT_ARMOR_ANIMATION,
    EnchantWeaponGrip,
    getArmorEnchantHold,
    isArmorEnchantHold,
    loadEnchantAnimations,
  } from '../utils/enchantAnimation'
  import { HorseReins } from '../utils/horseReins'
  import {
    HorseMount,
    HORSE_MODEL_PATH,
    RIDING_ANIMATION_PATH,
  } from '../utils/horseMount'
  import { titleColor, titleName } from '../data/titleDefs'
  import { T, useThrelte } from '@threlte/core'
  import TextLabel from './TextLabel.svelte'
  import Nameplate from './Nameplate.svelte'
  import PetBubbleIcon from './PetBubbleIcon.svelte'
  import { petWeightWarning } from '../stores/hungerStore'
  import ResourceBar, { RESOURCE_BAR_HEIGHT } from './ResourceBar.svelte'
  import type { Vector3 } from 'three'
  import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
  import { onDestroy, onMount, untrack } from 'svelte'
  import { BoatMount, ROWBOAT_MODEL_PATH } from '../utils/boatMount'
  import { disposeObjectTree } from '../utils/disposeObjectTree'
  import {
    EXCAVATION_CLIP_PATH,
    EXCAVATION_TOOL_PATH,
    poseExcavationTool,
    excavationFingerGrip,
    applyExcavationGrip,
  } from '../utils/ysoldeExcavation'
  import { BoatWaterEffects } from '../effects/boat-water'
  import { seatedFishingClip } from '../utils/seatedFishing'
  import { createSitSequenceState, stepSitSequence } from '../utils/sitSequence'
  import {
    petHungerKey,
    type MountKind,
    type Pet,
  } from '../network/networkTypes'
  import { shoulderPerch } from '../utils/crowFlight'
  import { groundItemManager } from '../managers/groundItemManager'
  import { PetCompanion } from '../utils/petCompanion'
  import { SvelteMap } from 'svelte/reactivity'
  import { get } from 'svelte/store'
  import { timeScale } from '../stores/timeStore'
  import {
    AnimationIndex,
    AnimationName,
    CLASS_IDLE_CLIP_NAMES,
    FishingAnimationName,
    OffhandAnimationName,
    RangedAnimationName,
    SitAnimationName,
    TORCH_IDLE_CLIP_NAMES,
  } from '../types/animations'
  import {
    computeSoleGroundOffset,
    createCharacterModelRoot,
    findBoneByName,
    getGltfAnimations,
    retargetOrderedCharacterAnimationsForModel,
    retargetAnimationsForCharacterModel,
    selectOrderedCharacterAnimations,
  } from '../utils/characterAnimationUtils'
  import {
    FALLBACK_TORCH_TIP_LOCAL_OFFSET,
    MANDOLIN_ITEM_DEF_ID,
    forearmLength,
    mainHandBoneFor,
    poseMainHandProp,
    poseMusicProp,
    poseOffHandProp,
    resolveTipNode,
  } from '../utils/handProps'
  import {
    CHARACTER_ANIMATION_PACK_PATHS,
    getCharacterModelPath,
    getNpcModelPath,
    getWeaponModelPath,
    isModularFemaleModel,
    isModularModel,
    usesOwnClips,
    YSOLDE_CHARACTER_MODEL_PATH,
  } from '../utils/modelPaths'
  import { glbWarmupKey, loadGLB, retainGLB } from '../utils/gltfCache'
  import { enableCharacterBodyMesh } from '../utils/characterBodyMesh'
  import type { WebGPURenderer } from 'three/webgpu'
  import {
    disposeCharacterSkeletons,
    loadCharacterModel,
    applyCharacterArmor,
    armorAppearanceKey,
    applyCharacterTabard,
    loadCharacterAnimationPack,
    modularSwordAttachment,
    MODULAR_SWORD_ATTACHMENT,
  } from '../utils/characterModel'
  import { warmupPipelines } from '../utils/pipelineWarmup'
  import { yieldForModel } from '../utils/frameYield'
  import { getDaggerComboClip } from '../utils/daggerSkillAnimation'
  import { DaggerBladeTrail } from '../effects/dagger-blade-trail'
  import { DAGGER_SKILL } from '../data/daggerSkill'
  import { daggerSkillCasts } from '../stores/daggerSkillStore'
  import {
    CHARGE_STAB_HOLD_MS,
    CHARGE_STAB_LEAD_MS,
    chargeLandsAt,
  } from '../stores/chargeStrikeStore'
  import { PLAYER_ATTACK_IMPACT_DELAY_MS } from '../data/combatTiming'
  import { currentPlayerPosition, gameStore } from '../stores/gameStore'
  import {
    miningPlayers,
    PICKAXE_ITEM,
    PICKAXE_ITEMS,
  } from '../stores/miningStore'
  import {
    CART_PUSH_CLIP,
    CART_PUSH_PACK,
    cartPushes,
  } from '../stores/cartPushStore'
  import {
    SNOW_DIG_CLIP,
    SNOW_DIG_MS,
    SNOW_DIG_PACK,
    SNOW_SHOVEL_ITEM,
    snowDigs,
  } from '../stores/roadSnowStore'
  import { currentDungeonId, sceneFloorLevel } from '../stores/dungeonStore'
  import { pickRandom } from '../utils/randomUtils'
  import {
    equippedArmor,
    inventoryStore,
    isTorchItemDefId,
  } from '../stores/inventoryStore'
  import { capeColorOf, getItemDef, isRangedWeapon } from '../data/itemDefs'
  import {
    getWeaponAnimation,
    weaponAnimationClipName,
    weaponAnimationFor,
  } from '../data/weaponAnimationDefs'
  import { loadWeaponAnimations } from '../utils/weaponAnimations'
  import {
    createTwoHandedGrip,
    type TwoHandedGrip,
  } from '../utils/twoHandedGrip'
  import { capeDyePreview } from '../stores/capeDyeStore'
  import { capeTexturePreview } from '../stores/capeTextureStore'
  import { familyInfo, hasFamilyEmblem } from '../stores/familyStore'
  import { capeTextureUrl } from '../utils/networkUtils'
  import { isTabard, wornTabard } from '../utils/tabard'
  import { capeCollarBiasOverride, capeEnabled } from '../stores/debugStore'
  import { localPlayerRightHand } from '../stores/playerHandRegistry'
  import {
    PlayerEffectAnchors,
    type EnchantEffectAnchor,
  } from '../utils/playerEffectAnchors'
  import type { WindState } from '../shaders/grass-material'
  import {
    attachCapeFit,
    DEFAULT_COLLAR_TUNING,
    DEFAULT_CAPE_COLOR,
    fitCapeToSkeleton,
    type CapeRig,
  } from '../effects/cape-rig'
  import { OFFSCREEN_Y } from '../utils/house-geo-utils'
  import {
    entityGroundY,
    isEntitySegmentBlocked,
    localPlayerRenderY,
  } from '../managers/entity-ground'

  import type {
    VisibleEquipment,
    CharacterClass,
    Gender,
  } from '../network/networkTypes'
  import {
    type MovementMode,
    type PlayerStateName,
  } from '../utils/movementUtils'
  import { TorchFireParticles } from '../effects/fire-particles'
  import ChatBubble from './ChatBubble.svelte'
  import { DamageTextEmitter } from '../effects/damage-text-pool'
  import type {
    ChatBubble as ChatBubbleData,
    PlayerDamageInfo,
    PlayerGoldInfo,
  } from '../stores/gameStore'
  import {
    addChatMessage,
    hoveredPlayerId,
    localInvisible,
  } from '../stores/gameStore'
  import { Petrify, SeeThrough } from '../effects/see-through'
  import type { TerrainHeightManager } from '../managers/terrainHeightManager'
  import TargetRing from './TargetRing.svelte'
  import {
    DEBUG_ANIM_NAMES,
    EXCAVATE_EMOTE_ANIM,
    HEAL_ANIMATION,
    ROAR_ANIMATION,
    HELD_EMOTE_ANIMS,
    isSelfEndingEmote,
    LOOPING_EMOTE_ANIMS,
    MUSIC_EMOTE_ANIM,
  } from '../stores/emoteStore'
  import { danceAnchors, danceBeatTime } from '../stores/danceBeatStore'
  import { characterNameplatesVisible } from '../stores/nameplateSettings'
  import { billboardScale, billboardZoomT } from '../utils/billboardScale'
  import { playerHitHeight } from '../utils/worldText'

  interface Props {
    teleportHidden?: boolean
    position: Vector3
    name: string
    isCurrentPlayer: boolean
    playerState: PlayerStateName
    interactionAnim?: string
    catchPresentation?: FishingCatch
    interactionCounter?: number
    /** Key into `danceAnchors`. */
    danceBeatId?: number
    mount?: MountKind | null
    pet?: Pet | null
    petFetch?: { x: number; z: number; seq: number; treat?: number }
    interactOffsetY?: number
    attackCounter?: number
    hitCounter?: number
    speed: number
    rotation: number
    movementMode?: MovementMode
    camera: THREE.Camera | undefined
    chatBubble?: ChatBubbleData
    characterClass: CharacterClass
    appearance?: CharacterAppearance
    gender: Gender
    health: number
    maxHealth: number
    onAttackDuration?: (duration: number) => void
    onDyingFinished?: () => void
    onInteractionFinished?: () => void
    onPickupGrab?: () => void
    isLoading?: boolean
    lastDamageInfo?: PlayerDamageInfo
    lastRegenInfo?: PlayerDamageInfo
    lastGoldInfo?: PlayerGoldInfo
    /** Remote players' broadcast gear; the local player renders from
     *  inventory instead. */
    gear?: VisibleEquipment
    torchEffectsDisabled?: boolean
    /** Set for NPC remote players so canvas clicks can resolve this model
     *  back to its player id (read from userData by the input raycast). */
    npcPlayerId?: number
    /** Set for every remote player, NPC or not. Only the right-click menu
     *  reads it, so tagging everyone leaves left-click behaviour alone. */
    remotePlayerId?: number
    /** Shown title id, drawn in smaller text above the name. */
    title?: string | null
    family?: string | null
    rank?: string | null
    /** Stone: grey and frozen in pose (doc/DEBUFF.md `petrifies`). */
    petrified?: boolean
    /** Remote player's floor (negative = dungeon depth), for the hover ring. */
    floorLevel?: number
    heightManager?: TerrainHeightManager | null
    waterSurfaceAt?: (x: number, z: number) => number
    waterFoamMap?: THREE.Texture | null
    waterSunDirection?: THREE.Vector3 | null
  }

  let {
    teleportHidden = false,
    position,
    name,
    isCurrentPlayer,
    playerState,
    interactionAnim,
    catchPresentation,
    interactionCounter,
    danceBeatId,
    mount = null,
    pet = null,
    petFetch,
    interactOffsetY = 0,
    attackCounter,
    hitCounter,
    speed: _speed,
    rotation,
    movementMode,
    camera,
    chatBubble,
    characterClass,
    gender,
    appearance,
    health,
    maxHealth,
    onAttackDuration,
    onDyingFinished,
    onInteractionFinished,
    onPickupGrab,
    isLoading = $bindable(false),
    lastDamageInfo,
    lastRegenInfo,
    lastGoldInfo,
    gear,
    torchEffectsDisabled = false,
    npcPlayerId,
    remotePlayerId,
    title = null,
    family = null,
    rank = null,
    petrified = false,
    floorLevel = 0,
    heightManager = null,
    waterSurfaceAt,
    waterFoamMap = null,
    waterSunDirection = null,
  }: Props = $props()

  const DEFAULT_IDLE_INDICES = [
    AnimationIndex.IDLE1,
    AnimationIndex.IDLE2,
    AnimationIndex.IDLE3,
    AnimationIndex.IDLE4,
    AnimationIndex.IDLE5,
  ]

  let nametagScale = $state(1)
  let nametagHeight = $state(2.7)
  let nametagGroup = $state<THREE.Group | undefined>(undefined)
  const nametagOnTop = $derived(isCurrentPlayer || $currentDungeonId !== null)
  const nametagRenderOrder = $derived(
    isCurrentPlayer
      ? LOCAL_NAMETAG_RENDER_ORDER
      : nametagOnTop
        ? DUNGEON_NAMETAG_RENDER_ORDER
        : 0
  )
  const threlte = useThrelte()
  const { size } = threlte

  async function loadWarmGLB(
    path: string,
    options?: { leased?: boolean }
  ): Promise<GLTF> {
    const gltf = await loadGLB(path, options)
    await warmupPipelines(threlte, glbWarmupKey(path), gltf.scene)
    return gltf
  }
  let animDebugInfo = $state('')

  const damageText = new DamageTextEmitter()
  onDestroy(() => damageText.dispose())

  const displayedPlayerHealth = playerHealthDisplay.displayed
  const displayedHealth = $derived(
    isCurrentPlayer ? ($displayedPlayerHealth ?? health) : health
  )

  let displayedHealthRatio = $derived(
    Math.max(0, Math.min(1, displayedHealth / (maxHealth || 1)))
  )
  // Drawn after HP; may run past the bar's right edge.
  const tempHealthRatio = $derived(
    isCurrentPlayer ? $tempHealth / (maxHealth || 1) : 0
  )

  // Reuse character assets across selection and gameplay.
  let activeGltfData = $state<GLTF | null>(null)
  let locomotionGltfData = $state<GLTF | null>(null)
  let combatMeleeGltfData = $state<GLTF | null>(null)

  // svelte-ignore state_referenced_locally
  const modelPath =
    (npcPlayerId !== undefined ? getNpcModelPath(name) : undefined) ??
    getCharacterModelPath(characterClass, gender)
  const modelPromise = loadCharacterModel(
    modelPath,
    untrack(() => appearance),
    'game'
  ).then((g) => {
    activeGltfData = g
  })
  const locomotionPromise = loadCharacterAnimationPack(
    modelPath,
    CHARACTER_ANIMATION_PACK_PATHS.locomotion
  ).then((g) => {
    locomotionGltfData = g
  })
  const combatMeleePromise = loadCharacterAnimationPack(
    modelPath,
    CHARACTER_ANIMATION_PACK_PATHS.combatMelee
  ).then((g) => {
    combatMeleeGltfData = g
  })
  const glbReady = Promise.all([
    modelPromise,
    locomotionPromise,
    combatMeleePromise,
  ])

  // Animation system - following gpt-all-in-one.html approach
  let mixer = $state<THREE.AnimationMixer | null>(null)
  let currentAction = $state<THREE.AnimationAction | null>(null)
  let modelRoot = $state<THREE.Group | null>(null)
  let horseMount = $state<HorseMount | null>(null)
  let boatMount = $state<BoatMount | null>(null)
  let boatWater = $state<BoatWaterEffects | null>(null)
  let riderGroup = $state<THREE.Group | undefined>()
  let ridingClip: THREE.AnimationClip | null = null
  let riderMotion: RiderMotion | null = null
  let rowingMotion: RiderMotion | null = null
  let horseReins: HorseReins | null = null
  let petCompanion = $state<PetCompanion | null>(null)
  let petLabel = $state<THREE.Group>()
  const petKind = $derived(pet?.kind)
  const shoulder = $derived(
    petKind === 'crow' && modelRoot
      ? findBoneByName(modelRoot, 'LeftArm')
      : undefined
  )
  const perchPosition = new THREE.Vector3()

  $effect(() => {
    if (!petKind) return
    const companion = new PetCompanion(petKind)
    petCompanion = companion
    return () => {
      petCompanion = null
      companion.dispose()
    }
  })

  let treatId: number | undefined
  let lastPetFetchSeq = untrack(() => petFetch?.seq)
  $effect(() => {
    if (!petFetch || petFetch.seq === lastPetFetchSeq) return
    lastPetFetchSeq = petFetch.seq
    if (petFetch.treat != null) treatId = petFetch.treat
    else untrack(() => petCompanion)?.fetch(petFetch.x, petFetch.z)
  })
  const seatPosition = new THREE.Vector3()
  // Boats remain visible during combat and interactions.
  const riding = $derived(
    mount === 'horse' &&
      health > 0 &&
      playerState !== 'attack' &&
      playerState !== 'interact'
  )
  const boating = $derived(mount === 'rowboat' && health > 0)
  const canRow = $derived(
    playerState !== 'attack' && playerState !== 'interact'
  )
  const rowing = $derived(boating && playerState === 'moving')
  const fishingInteraction = $derived(
    playerState === 'interact' &&
      (interactionAnim === FishingAnimationName.CAST ||
        interactionAnim === FishingAnimationName.IDLE)
  )

  $effect(() => {
    if (!boatMount || !waterFoamMap || !waterSurfaceAt) return
    const sampleSurface = waterSurfaceAt
    const terrain = heightManager
    const effects = new BoatWaterEffects(boatMount, waterFoamMap, (x, z) => {
      const y = sampleSurface(x, z)
      return terrain && terrain.getHeightAtWorldPosition(x, z) >= y ? null : y
    })
    boatWater = effects
    return () => {
      effects.dispose()
      boatWater = null
    }
  })

  $effect(() => {
    const root = modelRoot
    if (!boating || !root) return
    let cancelled = false
    let boat: BoatMount | null = null
    const releaseBoat = retainGLB(ROWBOAT_MODEL_PATH)
    // Load the seated pose before choosing the boat's first animation.
    void Promise.all([
      loadGLB(ROWBOAT_MODEL_PATH, { leased: true }),
      loadSocialAnimations(),
    ])
      .then(async ([gltf]) => {
        if (cancelled) return
        boat = new BoatMount(gltf)
        await warmupPipelines(
          threlte,
          glbWarmupKey(ROWBOAT_MODEL_PATH),
          boat.root
        )
        if (cancelled) return
        boatMount = boat
        rowingMotion = new RiderMotion(root)
        lastAnimKey = undefined
        playAnimationForState()
      })
      .catch((error) => console.error('Failed to load rowboat mount', error))
    return () => {
      cancelled = true
      releaseBoat()
      rowingMotion?.restore()
      rowingMotion = null
      if (boat) disposeObjectTree(boat.root)
      boatMount = null
      if (riderGroup) {
        riderGroup.position.set(0, 0, 0)
        riderGroup.quaternion.identity()
      }
      lastAnimKey = undefined
    }
  })

  $effect(() => {
    const root = modelRoot
    if (!riding || !root) return
    let cancelled = false
    let mount: HorseMount | null = null
    const releaseHorse = retainGLB(HORSE_MODEL_PATH)
    void Promise.all([
      loadGLB(HORSE_MODEL_PATH, { leased: true }),
      loadCharacterAnimationPack(modelPath, RIDING_ANIMATION_PATH),
    ])
      .then(async ([horse, rider]) => {
        const clips = isModularModel(modelPath)
          ? rider.animations
          : await retargetAnimationsForCharacterModel(
              root,
              rider.scene,
              getGltfAnimations(rider)
            )
        if (cancelled) return
        mount = new HorseMount(horse)
        await warmupPipelines(
          threlte,
          glbWarmupKey(HORSE_MODEL_PATH),
          mount.root
        )
        if (cancelled) return
        horseMount = mount
        riderMotion = new RiderMotion(root)
        horseReins = new HorseReins(mount.root, root)
        ridingClip = clips.find((clip) => clip.name === 'ride') ?? null
        playAnimationForState()
      })
      .catch((error) => console.error('Failed to load horse mount', error))
    return () => {
      cancelled = true
      releaseHorse()
      mount?.dispose()
      horseReins?.dispose()
      horseReins = null
      riderMotion?.restore()
      riderMotion = null
      horseMount = null
      ridingClip = null
      if (riderGroup) riderGroup.position.set(0, 0, 0)
      lastAnimKey = undefined
    }
  })
  let modelGroup = $state<THREE.Group | undefined>(undefined)
  const movementRotation = new MovementRotation()
  const seeThrough = new SeeThrough()
  onDestroy(() => seeThrough.restore())
  const petrify = new Petrify()
  onDestroy(() => petrify.restore())
  const smoothRotation = $derived(
    isCurrentPlayer &&
      playerState === 'moving' &&
      mount === null &&
      !teleportHidden
  )

  let hoverProxyGroup = $state<THREE.Group | undefined>(undefined)
  const isHoveredPlayer = $derived(
    remotePlayerId !== undefined && $hoveredPlayerId === remotePlayerId
  )
  const showNameplate = $derived(
    $characterNameplatesVisible ||
      isHoveredPlayer ||
      (!isCurrentPlayer && remotePlayerId === undefined)
  )
  const hasNametagContent = $derived(
    showNameplate ||
      isCurrentPlayer ||
      (maxHealth > 0 && health > 0) ||
      Boolean(animDebugInfo)
  )
  // Remote positions are mutated in place (see updatePose), so the ring
  // position is republished from the frame loop while hovered.
  let ringPos = $state<{ x: number; y: number; z: number } | null>(null)

  let clonedScene: THREE.Object3D | null = null
  let effectAnchors: PlayerEffectAnchors | null = null
  let validAnimations = $state<THREE.AnimationClip[]>([])
  const validAnimationsByName = $derived(
    new Map<string, THREE.AnimationClip>(
      validAnimations.map((c) => [c.name, c])
    )
  )
  let offhandClips = new SvelteMap<string, THREE.AnimationClip>()
  let rangedClips = new SvelteMap<string, THREE.AnimationClip>()
  let weaponClips = new Map<string, THREE.AnimationClip>()
  let socialClipsByName = new SvelteMap<string, THREE.AnimationClip>()
  let socialLoadPromise: Promise<void> | null = null
  let lastAnimKey: string | undefined
  let hitAction: THREE.AnimationAction | null = null
  const sitSequence = createSitSequenceState()
  // Avoid using the fallback slash animation as a hit reaction.
  let hitClipLoaded = false
  let combatIdleClipLoaded = false
  const combatIdleClip = () =>
    combatIdleClipLoaded
      ? validAnimations[AnimationIndex.COMBAT_IDLE]
      : undefined
  let lastHitCounter = untrack(() => hitCounter)
  // After all packs load, an unknown `/anim` name is a typo.
  let debugPacksSearched = false
  let dyingFinishedNotified = $state(false)
  let interactionFinishedNotified = $state(false)
  let pickupGrabNotified = $state(false)
  let weaponObject: THREE.Object3D | null = null
  let weaponGrip: TwoHandedGrip | null = null
  let fishingReel: FishingReel | null = null
  onDestroy(() => fishingReel?.dispose())
  let enchantGrip: EnchantWeaponGrip | null = null
  let enchantClips = new Map<string, THREE.AnimationClip>()
  let enchantAction: THREE.AnimationAction | null = null
  let armorEnchantAction: THREE.AnimationAction | null = null
  let enchantPoseUntil = 0
  let enchantWeapon = true
  // A class skill's cast clip (Primal Roar, Healing Prayer).
  let castPose:
    | { clip: string; until: number; swing?: number; cutBySwing: boolean }
    | undefined
  // Swing count when a roar or charge stab took over; the attack stance holds
  // until the next.
  let heldSwingCounter: number | undefined
  // Valhalla Charge thrusts the rogue's dagger stab with whatever is in hand.
  let chargeStabClip: THREE.AnimationClip | undefined
  const OVERLAP_BEFORE_END = 0.3 // Start next animation overlap 0.3 seconds before current ends
  // The roar clip's arms fling wide here.
  const ROAR_CRY_DELAY_MS = 800
  const _nametagPos = new THREE.Vector3()
  const _nametagUp = new THREE.Vector3()

  // The source cast clip keeps rod-jerking flourishes after the swing; cut
  // where the pose meets the idle stance.
  const FISHING_CAST_TRIM_S = 2.5

  function attachWeaponModel(
    gltfScene: THREE.Object3D,
    characterRoot: THREE.Object3D,
    itemDefId: string
  ): void {
    const boneName = mainHandBoneFor(itemDefId)
    const handBone = findBoneByName(characterRoot, boneName)
    if (!handBone) {
      console.warn(`Could not find ${boneName} bone for weapon attachment`)
      return
    }

    weaponObject = gltfScene.clone()
    const socket = modularSwordAttachment(
      characterRoot,
      getItemDef(itemDefId)?.worldModel ?? ''
    )
    if (!socket)
      poseMainHandProp(
        weaponObject,
        itemDefId,
        boneName === 'LeftHand'
          ? forearmLength(characterRoot, boneName, `${modelPath}:${boneName}`)
          : undefined,
        modelPath
      )
    if (itemDefId === 'fishing_rod') {
      rodTipNode = resolveTipNode(
        weaponObject,
        'rod_tip',
        FALLBACK_ROD_TIP_LOCAL_OFFSET
      )
    }
    ;(socket ?? handBone).add(weaponObject)
    if (itemDefId === 'fishing_rod') {
      fishingReel = new FishingReel(characterRoot, weaponObject)
    }
    enchantGrip = new EnchantWeaponGrip(weaponObject)
    const grip = getWeaponAnimation(itemDefId)
    weaponGrip = grip?.offHandGripReach
      ? createTwoHandedGrip(
          characterRoot,
          weaponObject,
          grip.offHandGripReach,
          grip.offHandAhead
        )
      : null
  }

  let rodTipNode: THREE.Object3D | null = null
  const FALLBACK_ROD_TIP_LOCAL_OFFSET = new THREE.Vector3(-0.051, 2.117, -2.128)
  const rodTipScratch = new THREE.Vector3()

  /** World position of the equipped fishing rod's tip, or null when no rod
   *  is attached — the fishing line's anchor. */
  export function getRodTipWorld(): THREE.Vector3 | null {
    return rodTipNode?.getWorldPosition(rodTipScratch) ?? null
  }

  const bowScratch = new THREE.Vector3()

  /** Where an arrow leaves: the grip of the held bow, which is the model's
   *  origin. Null when the hand is empty or holds something else, so the
   *  caller can fall back rather than spawn an arrow out of thin air. */
  export function getBowWorld(): THREE.Vector3 | null {
    if (!weaponObject || !isRangedWeapon(attachedWeaponItemId)) return null
    return weaponObject.getWorldPosition(bowScratch)
  }

  let weaponLease: (() => void) | null = null

  function detachWeapon() {
    fishingReel?.dispose()
    fishingReel = null
    enchantGrip?.update(0)
    enchantGrip = null
    weaponGrip = null
    if (weaponObject) {
      weaponObject.removeFromParent()
      disposeObjectTree(weaponObject)
    }
    weaponObject = null
    rodTipNode = null
    weaponLease?.()
    weaponLease = null
  }

  let offhandObject: THREE.Object3D | null = null
  let offhandLease: (() => void) | null = null
  let torchTipNode: THREE.Object3D | null = null

  function attachOffhandModel(
    gltfScene: THREE.Object3D,
    characterRoot: THREE.Object3D,
    worldModel: string
  ): boolean {
    const leftHandBone = findBoneByName(characterRoot, 'LeftHand')
    if (!leftHandBone) {
      console.warn('Could not find left hand bone for off-hand attachment')
      return false
    }

    offhandObject = gltfScene.clone()
    poseOffHandProp(offhandObject, worldModel, modelPath)
    leftHandBone.add(offhandObject)
    torchTipNode = resolveTipNode(
      offhandObject,
      'torch_tip',
      FALLBACK_TORCH_TIP_LOCAL_OFFSET
    )
    return true
  }

  function detachOffhand() {
    if (offhandObject) {
      offhandObject.removeFromParent()
      disposeObjectTree(offhandObject)
    }
    offhandObject = null
    torchTipNode = null
    offhandLease?.()
    offhandLease = null
  }

  const visibleArmor = $derived(isCurrentPlayer ? $equippedArmor : gear?.armor)
  // Player updates while moving hand in equal but new armor/appearance objects.
  let appliedArmor: { root: THREE.Object3D; key: string } | undefined
  let appliedIdleSkirt: string | undefined
  $effect(() => {
    const root = modelRoot
    if (!root) return
    const key = armorAppearanceKey(visibleArmor, appearance)
    if (appliedArmor?.root === root && appliedArmor.key === key) return
    appliedArmor = { root, key }
    let cancelled = false
    void applyCharacterArmor(root, visibleArmor, appearance).then(async () => {
      if (cancelled || destroyed || modelRoot !== root) return
      const skirt = femaleIdleSkirt(root)
      if (skirt === appliedIdleSkirt && (!skirt || hasFemaleSeatedSkirtClips()))
        return
      if (skirt && !(await ensureFemaleSeatedSkirtClips())) return
      if (cancelled || destroyed || modelRoot !== root) return
      appliedIdleSkirt = skirt
      classIdleClipsResolved = false
      if (mixer && playerState === 'idle') playAnimationForState()
    })
    return () => {
      cancelled = true
    }
  })

  const wornMainHandItemId = $derived(
    isCurrentPlayer
      ? ($inventoryStore.equipped.main_hand?.item_def_id ?? null)
      : (gear?.main_hand ?? null)
  )
  /** Bumped when a bout of shovelling ends, so the shovel leaves the hand. */
  let snowDigEnded = $state(0)
  const shovelling = $derived.by(() => {
    void snowDigEnded
    const id = isCurrentPlayer ? $gameStore.currentPlayer?.id : remotePlayerId
    const at = id === undefined ? undefined : $snowDigs.get(id)
    return at !== undefined && Date.now() - at < SNOW_DIG_MS
  })
  $effect(() => {
    if (!shovelling) return
    const id = modelPlayerId()
    const at = id === undefined ? undefined : $snowDigs.get(id)
    if (at === undefined) return
    const timer = setTimeout(
      () => snowDigEnded++,
      Math.max(0, at + SNOW_DIG_MS - Date.now())
    )
    return () => clearTimeout(timer)
  })
  const equippedMainHandItemId = $derived(
    shovelling
      ? SNOW_SHOVEL_ITEM
      : $miningPlayers.has(
            (isCurrentPlayer ? $gameStore.currentPlayer?.id : remotePlayerId) ??
              -1
          ) && !PICKAXE_ITEMS.includes(wornMainHandItemId ?? '')
        ? PICKAXE_ITEM
        : wornMainHandItemId
  )

  let attachedWeaponItemId: string | null = null
  let daggerClip: THREE.AnimationClip | undefined
  let daggerTrail: DaggerBladeTrail | undefined
  function modelPlayerId() {
    return isCurrentPlayer ? get(gameStore).currentPlayer?.id : remotePlayerId
  }
  function daggerCastAt() {
    const id = modelPlayerId()
    return id === undefined ? undefined : get(daggerSkillCasts).get(id)
  }
  let cartPushClip: THREE.AnimationClip | undefined
  let snowDigClip: THREE.AnimationClip | undefined
  let warHornClip: THREE.AnimationClip | undefined
  let warHornAt: number | undefined
  /** The cart push or bout of shovelling this player is in the middle of. */
  function toilNow() {
    if (riding || playerState !== 'idle') return undefined
    const id = modelPlayerId()
    if (id === undefined) return undefined
    for (const [clip, at] of [
      [cartPushClip, $cartPushes.get(id)],
      [snowDigClip, $snowDigs.get(id)],
      [warHornClip, warHornAt],
    ] as const) {
      if (clip && at !== undefined && Date.now() - at < clip.duration * 1000) {
        return { clip, at }
      }
    }
    return undefined
  }
  $effect(() => {
    const root = modelRoot
    const id = modelPlayerId()
    if (!root || snowDigClip || id === undefined || !$snowDigs.has(id)) return
    let cancelled = false
    void loadWeaponAnimations(modelPath, root, { pack: SNOW_DIG_PACK })
      .then((clips) => {
        if (!cancelled) snowDigClip = clips.get(SNOW_DIG_CLIP)
      })
      .catch((error) => console.error('Failed to load the snow dig', error))
    return () => {
      cancelled = true
    }
  })
  $effect(() => {
    const root = modelRoot
    if (!root || !$currentDungeonId) return
    let cancelled = false
    void loadWeaponAnimations(modelPath, root, { pack: CART_PUSH_PACK })
      .then((clips) => {
        if (!cancelled) cartPushClip = clips.get(CART_PUSH_CLIP)
      })
      .catch((error) => console.error('Failed to load the cart push', error))
    return () => {
      cancelled = true
    }
  })
  /** When the charge's dash lands, while the stab around it plays. */
  function chargeStabLandsAt() {
    if (!chargeStabClip || riding) return undefined
    const id = modelPlayerId()
    const landsAt = id === undefined ? undefined : chargeLandsAt(id)
    if (landsAt === undefined) return undefined
    const toLanding = landsAt - Date.now()
    return toLanding <= CHARGE_STAB_LEAD_MS && toLanding > -CHARGE_STAB_HOLD_MS
      ? landsAt
      : undefined
  }
  $effect(() => {
    const root = modelRoot
    const profile = weaponAnimationFor({ weaponType: 'dagger' })
    const stab = profile?.attack
    if (!root || characterClass !== 'valkyrie' || !profile || !stab) return
    let cancelled = false
    void loadWeaponAnimations(modelPath, root, profile)
      .then((clips) => {
        if (!cancelled) chargeStabClip = clips.get(stab)
      })
      .catch((error) => console.error('Failed to load the charge stab', error))
    return () => {
      cancelled = true
    }
  })
  $effect(() => {
    const root = modelRoot
    if (
      !root ||
      getItemDef(equippedMainHandItemId ?? '')?.weaponType !==
        DAGGER_SKILL.weaponType
    )
      return
    let cancelled = false
    void loadWeaponAnimations(modelPath, root, { pack: DAGGER_SKILL.pack })
      .then((clips) => {
        const inward = clips.get('dagger_inward')
        const outward = clips.get('dagger_outward')
        if (cancelled || !inward || !outward) return
        daggerClip = getDaggerComboClip(inward, outward)
        daggerTrail ??= new DaggerBladeTrail()
        root.add(daggerTrail.group)
        lastAnimKey = undefined
      })
      .catch((error) => console.error('Failed to load Double Slash', error))
    return () => {
      cancelled = true
    }
  })
  const weaponAnimationProfile = $derived(
    getWeaponAnimation(equippedMainHandItemId)
  )
  $effect(() => {
    const root = modelRoot
    const profile = weaponAnimationProfile
    if (!root || !profile) return
    let cancelled = false
    void loadWeaponAnimations(modelPath, root, profile)
      .then((clips) => {
        if (cancelled) return
        weaponClips = clips
        playAnimationForState()
      })
      .catch((error) =>
        console.error('Failed to load weapon animations', error)
      )
    return () => {
      cancelled = true
    }
  })
  let weaponAttachGeneration = 0
  let desiredWeaponItemId: string | null = null

  $effect(() => {
    const itemDefId = equippedMainHandItemId
    // Read modelRoot so effect re-runs when model finishes loading
    const root = modelRoot
    if (!root || !clonedScene) return

    if (itemDefId === desiredWeaponItemId) return
    desiredWeaponItemId = itemDefId

    detachWeapon()
    attachedWeaponItemId = null
    const gen = ++weaponAttachGeneration

    if (!itemDefId) return

    if (isRangedWeapon(itemDefId)) loadRangedAnimations()

    const itemDef = getItemDef(itemDefId)
    if (!itemDef?.worldModel) return

    const weaponModelPath = getWeaponModelPath(itemDef.worldModel)
    const release = retainGLB(weaponModelPath)
    loadWarmGLB(weaponModelPath, { leased: true }).then(
      (gltf) => {
        if (gen !== weaponAttachGeneration || !clonedScene) {
          release()
          return
        }

        weaponLease = release
        attachWeaponModel(gltf.scene, clonedScene, itemDefId)
        attachedWeaponItemId = itemDefId
      },
      () => {
        release()
        if (gen === weaponAttachGeneration) desiredWeaponItemId = null
      }
    )
  })

  // Local equipment comes from inventory; remote players' from the server.
  const equippedOffHandItemId = $derived.by(() => {
    const itemDefId = isCurrentPlayer
      ? ($inventoryStore.equipped.off_hand?.item_def_id ?? null)
      : (gear?.off_hand ?? null)
    return torchEffectsDisabled && isTorchItemDefId(itemDefId)
      ? null
      : itemDefId
  })

  let attachedOffhandItemId: string | null = null
  let desiredOffhandItemId: string | null = null
  let offhandAttachGeneration = 0

  $effect(() => {
    const itemDefId = equippedOffHandItemId
    const root = modelRoot
    if (!root || !clonedScene) return

    if (itemDefId === desiredOffhandItemId) return
    desiredOffhandItemId = itemDefId

    detachOffhand()
    detachTorchFire()
    attachedOffhandItemId = null
    const gen = ++offhandAttachGeneration
    replayForOffhand()

    if (!itemDefId) return

    const worldModel = getItemDef(itemDefId)?.worldModel
    if (!worldModel) return

    const offhandModelPath = getWeaponModelPath(worldModel)
    const release = retainGLB(offhandModelPath)
    loadWarmGLB(offhandModelPath, { leased: true }).then(
      async (gltf) => {
        if (gen !== offhandAttachGeneration || !clonedScene) {
          release()
          return
        }
        if (!attachOffhandModel(gltf.scene, clonedScene, worldModel)) {
          release()
          desiredOffhandItemId = null
          return
        }

        offhandLease = release
        attachedOffhandItemId = itemDefId
        if (isTorchItemDefId(itemDefId)) {
          attachTorchFire()
          await loadOffhandAnimations().catch(() => {})
          if (gen !== offhandAttachGeneration) return
          replayForOffhand()
        }
      },
      () => {
        release()
        if (gen === offhandAttachGeneration) desiredOffhandItemId = null
      }
    )
  })

  /** Only idle and movement clips have torch variants; restarting anything
   *  else (a seat, an emote, a swing) would snap the player back to its start. */
  function replayForOffhand() {
    if (!mixer) return
    if (playerState === 'idle' || playerState === 'moving')
      playAnimationForState()
  }

  // ── Back cape ───────────────────────────────────────────
  let capeRig: CapeRig | null = null

  const capeCollarTuning = $derived.by(() => {
    const override = $capeCollarBiasOverride
    return override === null
      ? DEFAULT_COLLAR_TUNING
      : { ...DEFAULT_COLLAR_TUNING, bias: override }
  })

  const equippedBackItemId = $derived(
    isCurrentPlayer
      ? ($inventoryStore.equipped.back?.item_def_id ?? null)
      : (gear?.back ?? null)
  )

  /** The family emblem covering my own cape, as the server shows it to
   *  others (`VisibleEquipment::cover_cape`); remote wearers arrive already covered. */
  const ownEmblem = $derived(
    isCurrentPlayer &&
      $familyInfo?.my_cape_emblem &&
      hasFamilyEmblem($familyInfo)
      ? $familyInfo
      : null
  )

  /** The dye on that cape: the picker's live try-on first, then the family
   *  emblem, then the worn instance's own colour. */
  const equippedBackDye = $derived(
    isCurrentPlayer
      ? ($capeDyePreview ??
          ownEmblem?.emblem_color ??
          $inventoryStore.equipped.back?.cape_color ??
          null)
      : (gear?.back_color ?? null)
  )

  /** The wearer's cloth colour, or null for no cape. `/cape` forces the
   *  default sheet on with no item, for fitting work. */
  const capeColor = $derived(
    isTabard(equippedBackItemId)
      ? null
      : (capeColorOf(equippedBackItemId, equippedBackDye) ??
          (isCurrentPlayer && $capeEnabled ? DEFAULT_CAPE_COLOR : null))
  )

  /** The print on that cape, as a URL the cloth can load: the picker's local
   *  file first, then the stored hash the server broadcast. */
  const capePrint = $derived(
    isCurrentPlayer
      ? ($capeTexturePreview ??
          capeTextureUrl(
            ownEmblem
              ? ownEmblem.emblem_texture
              : $inventoryStore.equipped.back?.cape_texture
          ))
      : capeTextureUrl(gear?.back_texture)
  )

  // A tabard takes the cape's dye and print but is a fitted part, not a sheet.
  $effect(() => {
    const root = modelRoot
    const worn = wornTabard(equippedBackItemId, equippedBackDye, capePrint)
    if (root) void applyCharacterTabard(root, worn?.skin ?? null, worn?.undyed)
  })

  function detachCape() {
    capeRig?.dispose()
    capeRig = null
  }

  // The teardown owns the cape's lifetime: putting one on or off, or a bias
  // change (so /cape_depth can be dialled in live), re-fits it, and a rebuilt
  // model — `modelRoot` is fresh then — drops the cape left on the discarded
  // skeleton. The colour is deliberately not a dependency: it is read once
  // here and swapped in place afterwards.
  $effect(() => {
    const wearing = capeColor !== null
    const tuning = capeCollarTuning
    const root = modelRoot
    if (!wearing || !root || !clonedScene) return

    // Only cache the measurement for the model's own bias: /cape_depth dials
    // arbitrary floats, and every one would leave a permanent cache entry.
    const cacheable = $capeCollarBiasOverride === null
    const fit = fitCapeToSkeleton(
      clonedScene,
      tuning,
      cacheable ? modelPath : undefined
    )
    if (!fit) {
      console.warn('Could not fit a cape to this rig')
      return
    }
    capeRig = attachCapeFit(fit, {
      color: untrack(() => capeColor) ?? DEFAULT_CAPE_COLOR,
      texture: untrack(() => capePrint),
    })
    return detachCape
  })

  // Re-dyeing or re-printing swaps the material on the sheet that is already
  // hanging. The picker drags a colour continuously, and rebuilding the cloth
  // per drag frame would rebuild the skeleton and drop it to its rest pose.
  $effect(() => {
    const color = capeColor
    const texture = capePrint
    if (color !== null) capeRig?.setSkin({ color, texture })
  })

  const secondaryMotion = untrack(() =>
    createSecondaryMotionScheduler(remotePlayerId ?? npcPlayerId)
  )

  // The performance prop follows the broadcast interaction.
  let musicPropObject: THREE.Object3D | null = null
  let musicPropAttached = false
  let musicPropGeneration = 0

  let musicPropLease: (() => void) | null = null

  function detachMusicProp() {
    if (musicPropObject) {
      musicPropObject.removeFromParent()
      disposeObjectTree(musicPropObject)
    }
    musicPropObject = null
    musicPropLease?.()
    musicPropLease = null
  }

  $effect(() => {
    const wanted =
      playerState === 'interact' && interactionAnim === MUSIC_EMOTE_ANIM
    // Read modelRoot so the effect re-runs once the model finishes loading
    const root = modelRoot
    if (!root || !clonedScene) return
    if (wanted === musicPropAttached) return

    const gen = ++musicPropGeneration
    musicPropAttached = wanted
    if (!wanted) {
      detachMusicProp()
      return
    }

    const itemDef = getItemDef(MANDOLIN_ITEM_DEF_ID)
    if (!itemDef?.worldModel) return
    const propPath = getWeaponModelPath(itemDef.worldModel)
    const release = retainGLB(propPath)
    loadWarmGLB(propPath, { leased: true })
      .then((gltf) => {
        if (gen !== musicPropGeneration || !clonedScene) {
          release()
          return
        }
        const rightHandBone = findBoneByName(clonedScene, 'RightHand')
        if (!rightHandBone) {
          release()
          return
        }
        musicPropLease = release
        musicPropObject = gltf.scene.clone()
        poseMusicProp(musicPropObject)
        rightHandBone.add(musicPropObject)
      })
      .catch(() => {
        release()
      })
  })

  $effect(() => {
    const root = modelRoot
    if (!root || modelPath !== YSOLDE_CHARACTER_MODEL_PATH) return
    let cancelled = false
    let prop: THREE.Object3D | undefined
    const releaseTool = retainGLB(EXCAVATION_TOOL_PATH)
    void Promise.all([
      loadWarmGLB(EXCAVATION_TOOL_PATH, { leased: true }),
      loadGLB(EXCAVATION_CLIP_PATH),
    ])
      .then(([gltf, pack]) => {
        if (cancelled) return
        const hand = findBoneByName(root, 'RightHand')
        if (!hand) return
        prop = gltf.scene.clone()
        poseExcavationTool(prop)
        hand.add(prop)
        excavationTool = prop
        updateHeldPropVisibility()
        const clip = getGltfAnimations(pack).find(
          (clip) => clip.name === EXCAVATE_EMOTE_ANIM
        )
        excavationGrip = excavationFingerGrip(root, clip)
        for (const clip of getGltfAnimations(pack))
          socialClipsByName.set(clip.name, clip)
      })
      .catch((error) =>
        console.error('Failed to load excavation trowel', error)
      )
    return () => {
      cancelled = true
      releaseTool()
      if (prop) {
        prop.removeFromParent()
        disposeObjectTree(prop)
      }
      excavationTool = null
      excavationGrip = []
    }
  })
  let excavationTool: THREE.Object3D | null = null
  let excavationGrip: { bone: THREE.Object3D; rotation: THREE.Quaternion }[] =
    []

  let torchFire: TorchFireParticles | null = null
  let torchFireGroup = $state<THREE.Group | null>(null)
  const _torchTipWorld = new THREE.Vector3()

  function attachTorchFire() {
    if (!torchFire) {
      torchFire = new TorchFireParticles()
      torchFireGroup = torchFire.group
    }
  }

  function detachTorchFire() {
    if (torchFire) {
      torchFire.dispose()
      torchFire = null
      torchFireGroup = null
    }
  }

  // Select movement animation based on movement mode
  function selectMovementAnimation(mode: MovementMode | undefined): number {
    if (mode === 'walk') return AnimationIndex.WALK
    if (mode === 'jog') return AnimationIndex.JOG
    if (mode === 'run') return AnimationIndex.RUN
    return AnimationIndex.JOG // Default fallback
  }

  function loadSocialAnimations(): Promise<void> {
    if (socialLoadPromise) return socialLoadPromise
    const femaleOnly = <T,>(load: () => Promise<T>, what: string) =>
      isModularFemaleModel(modelPath)
        ? load().catch((error) => {
            console.error(`Failed to load ${what} seated clips`, error)
            return undefined
          })
        : undefined
    socialLoadPromise = (async () => {
      const hadSkirtClips = hasFemaleSeatedSkirtClips()
      const [socialGltf, fishingGltf, skirtSeat, crossSeat] = await Promise.all(
        [
          loadCharacterAnimationPack(
            modelPath,
            CHARACTER_ANIMATION_PACK_PATHS.social
          ),
          loadCharacterAnimationPack(
            modelPath,
            CHARACTER_ANIMATION_PACK_PATHS.fishing
          ),
          femaleOnly(loadFemaleSeatedSkirtClips, 'skirt'),
          femaleOnly(loadFemaleSeatedCrossClips, 'crossed'),
        ]
      )
      if (skirtSeat && !hadSkirtClips) classIdleClipsResolved = false
      for (const clip of getGltfAnimations(socialGltf)) {
        socialClipsByName.set(clip.name, clip)
      }
      if (crossSeat) {
        for (const clip of crossSeat) {
          socialClipsByName.set(clip.name, clip)
        }
      }
      for (const source of getGltfAnimations(fishingGltf)) {
        const clip = source.clone()
        if (
          clip.name === FishingAnimationName.CAST &&
          clip.duration > FISHING_CAST_TRIM_S
        ) {
          clip.duration = FISHING_CAST_TRIM_S
          clip.trim()
        }
        socialClipsByName.set(clip.name, clip)
      }
      if (modelPath === YSOLDE_CHARACTER_MODEL_PATH) {
        const excavation = await loadGLB(EXCAVATION_CLIP_PATH)
        for (const clip of getGltfAnimations(excavation))
          socialClipsByName.set(clip.name, clip)
      }
      if (
        mixer &&
        (playerState === 'interact' ||
          (!hadSkirtClips &&
            skirtSeat &&
            playerState === 'idle' &&
            modelRoot &&
            femaleIdleSkirt(modelRoot)))
      )
        playAnimationForState()
    })()
    return socialLoadPromise
  }

  const clipsNamed = (
    resolve: (name: string) => THREE.AnimationClip | undefined,
    names: readonly string[]
  ) =>
    names.map(resolve).filter((c): c is THREE.AnimationClip => c !== undefined)

  const skirtSeatClip = (name: string) =>
    femaleSeatedSkirtClip(modelRoot, name, appliedIdleSkirt)

  const resolveSocialClip = (name: string) =>
    enchantClips.get(name) ?? skirtSeatClip(name) ?? socialClipsByName.get(name)

  /** One clip-name lookup across every loaded pack. */
  const resolveClipByName = (name: string) =>
    resolveSocialClip(name) ??
    validAnimationsByName.get(name) ??
    offhandClips.get(name) ??
    rangedClips.get(name)

  let classIdleClips: THREE.AnimationClip[] = []
  let classIdleClipsResolved = false

  /** Random per-class idle, avoiding an immediate repeat — two static poses
   *  in a row read as a 12s freeze. Names may span packs; until the social
   *  pack lands, whatever already resolved (or the default idles) fills in. */
  function pickClassIdleClip(): THREE.AnimationClip | undefined {
    const names = CLASS_IDLE_CLIP_NAMES[characterClass]
    if (!names) return undefined
    if (!classIdleClipsResolved) {
      classIdleClips = clipsNamed(resolveClipByName, names)
      // A loaded social pack that still leaves gaps means missing names,
      // not a pending load — stop rebuilding.
      classIdleClipsResolved =
        classIdleClips.length === names.length || socialClipsByName.size > 0
      if (!classIdleClipsResolved) loadSocialAnimations()
      if (classIdleClips.length === 0) return undefined
    }
    const current = currentAction?.getClip()
    const pool = classIdleClips.filter((c) => c !== current)
    return pickRandom(pool.length > 0 ? pool : classIdleClips)
  }

  let rangedLoadPromise: Promise<void> | null = null

  /** The ranged pack is optional: without it the shot falls back to the melee
   *  slash, so a missing GLB must not break the swing. */
  function loadRangedAnimations(): Promise<void> {
    if (rangedLoadPromise) return rangedLoadPromise
    rangedLoadPromise = loadCharacterAnimationPack(
      modelPath,
      CHARACTER_ANIMATION_PACK_PATHS.combatRanged
    )
      .then((gltf) => {
        for (const clip of getGltfAnimations(gltf))
          rangedClips.set(clip.name, clip)
        if (mixer && playerState === 'attack') playAnimationForState()
      })
      .catch(() => {})
    return rangedLoadPromise
  }

  let offhandLoadPromise: Promise<void> | null = null

  function loadOffhandAnimations(): Promise<void> {
    if (offhandLoadPromise) return offhandLoadPromise
    offhandLoadPromise = (async () => {
      const offhandGltf = await loadCharacterAnimationPack(
        modelPath,
        CHARACTER_ANIMATION_PACK_PATHS.offhand
      )
      const rawClips = getGltfAnimations(offhandGltf)
      offhandClips.clear()
      for (const clip of rawClips) offhandClips.set(clip.name, clip)
    })()
    return offhandLoadPromise
  }

  // Additive, so a blow never cuts a swing or a stride short.
  function playHitReaction() {
    if (!mixer || !hitClipLoaded) return
    if (!hitAction) {
      const clip = validAnimations[AnimationIndex.HIT]
      if (!clip) return
      hitAction = mixer.clipAction(additiveUpperBodyClip(clip))
      hitAction.blendMode = THREE.AdditiveAnimationBlendMode
      hitAction.loop = THREE.LoopOnce
    }
    hitAction.stop()
    hitAction.play()
  }

  function activeEnchantClip() {
    if (
      playerState !== 'idle' ||
      riding ||
      (enchantWeapon && !weaponObject?.visible) ||
      Date.now() >= enchantPoseUntil
    )
      return undefined
    return enchantClips.get(
      enchantWeapon
        ? mainHandBoneFor(equippedMainHandItemId) === 'LeftHand'
          ? ENCHANT_LEFT_WEAPON_ANIMATION
          : ENCHANT_WEAPON_ANIMATION
        : mainHandBoneFor(equippedMainHandItemId) === 'LeftHand'
          ? ENCHANT_LEFT_ARMOR_ANIMATION
          : ENCHANT_ARMOR_ANIMATION
    )
  }

  // Wins over idle and auto-attack swings while it lasts.
  function activeCastClip() {
    if (
      !castPose ||
      (playerState !== 'idle' && playerState !== 'attack') ||
      riding ||
      Date.now() >= castPose.until ||
      (castPose.cutBySwing && attackCounter !== castPose.swing)
    )
      return undefined
    return socialClipsByName.get(castPose.clip)
  }

  function swingIdleClip() {
    return (
      (weaponAnimationProfile?.idle && !weaponAnimationProfile.restIdle
        ? weaponClips.get(weaponAnimationProfile.idle)
        : undefined) ?? combatIdleClip()
    )
  }

  function activeArmorEnchant() {
    return (
      !enchantWeapon &&
      playerState === 'idle' &&
      !riding &&
      Date.now() < enchantPoseUntil
    )
  }

  function playAnimationForState() {
    if (!mixer || validAnimations.length === 0) return
    if (
      playerState === 'idle' &&
      daggerClip &&
      currentAction?.getClip() === daggerClip &&
      currentAction.time < daggerClip.duration - 0.001 &&
      daggerCastAt() !== undefined &&
      health > 0 &&
      !riding &&
      getItemDef(equippedMainHandItemId ?? '')?.weaponType ===
        DAGGER_SKILL.weaponType
    )
      return

    updateHeldPropVisibility()
    if (riding && ridingClip) {
      startAction(ridingClip, false)
      return
    }

    // Skip chair entry; attacks and interactions keep their animations.
    if (boating && canRow) {
      const seated = socialClipsByName.get(SitAnimationName.IDLE)
      if (seated) {
        startAction(seated, true)
        return
      }
    }

    const hasTorch = isTorchItemDefId(attachedOffhandItemId)
    const torchIdle = hasTorch
      ? pickRandom(
          clipsNamed((n) => offhandClips.get(n), TORCH_IDLE_CLIP_NAMES)
        )
      : undefined
    const torchWalk = hasTorch
      ? offhandClips.get(OffhandAnimationName.TORCH_WALK)
      : undefined
    const torchRun = hasTorch
      ? offhandClips.get(OffhandAnimationName.TORCH_RUN)
      : undefined
    let clip: THREE.AnimationClip | undefined
    const weaponClipName = weaponAnimationClipName(
      weaponAnimationProfile,
      playerState,
      movementMode
    )
    const weaponClip = weaponClipName
      ? weaponClips.get(weaponClipName)
      : undefined
    const enchantClip = activeEnchantClip()
    const armorEnchant = activeArmorEnchant()
    const castClip = activeCastClip()
    if (attackCounter !== heldSwingCounter) heldSwingCounter = undefined
    const stanceClip =
      playerState === 'attack' && heldSwingCounter !== undefined
        ? swingIdleClip()
        : undefined
    const stabLandsAt = chargeStabLandsAt()
    if (stabLandsAt !== undefined && chargeStabClip) {
      heldSwingCounter = attackCounter
      startAction(chargeStabClip, true, 0.065)
      seekCurrentAction(
        (PLAYER_ATTACK_IMPACT_DELAY_MS - (stabLandsAt - Date.now())) / 1000
      )
      return
    }
    const toil = toilNow()
    if (toil) {
      if (currentAction?.getClip() === toil.clip) return
      startAction(toil.clip, true, 0.15)
      seekCurrentAction((Date.now() - toil.at) / 1000)
      return
    }
    if (castClip) {
      // The idle hand-off near a clip's end must not rewind the cast.
      if (currentAction?.getClip() === castClip) return
      clip = castClip
      heldSwingCounter = attackCounter
    } else if (playerState === 'idle') {
      clip =
        enchantClip ??
        weaponClip ??
        torchIdle ??
        (modelPath === YSOLDE_CHARACTER_MODEL_PATH
          ? validAnimations[AnimationIndex.IDLE1]
          : undefined) ??
        pickClassIdleClip() ??
        (() => {
          const base = validAnimations[pickRandom(DEFAULT_IDLE_INDICES)!]
          return (base && skirtSeatClip(base.name)) ?? base
        })()
      if (armorEnchant && !enchantClip && clip) clip = getArmorEnchantHold(clip)
    } else if (playerState === 'moving') {
      const torchMoveClip = movementMode === 'run' ? torchRun : torchWalk
      clip =
        weaponClip ??
        torchMoveClip ??
        validAnimations[selectMovementAnimation(movementMode)]
    } else if (playerState === 'attack') {
      clip =
        stanceClip ??
        (isCurrentPlayer && attackCounter === 0
          ? validAnimations[AnimationIndex.COMBAT_IDLE]
          : undefined) ??
        (daggerCastAt() !== undefined &&
        getItemDef(equippedMainHandItemId ?? '')?.weaponType ===
          DAGGER_SKILL.weaponType
          ? daggerClip
          : undefined) ??
        weaponClip ??
        (isRangedWeapon(equippedMainHandItemId)
          ? rangedClips.get(RangedAnimationName.SHOOT)
          : undefined) ??
        validAnimations[AnimationIndex.SLASH1]
    } else if (playerState === 'jump') {
      // One-shot feedback when slope is too steep to climb. After the clip
      // finishes, PlayerControl flips the state back to idle/moving and we
      // crossfade to the next animation naturally.
      clip = validAnimations[AnimationIndex.JUMP]
    } else if (playerState === 'dead') {
      dyingFinishedNotified = false
      clip = validAnimations[AnimationIndex.DYING]
    } else if (playerState === 'interact') {
      interactionFinishedNotified = false
      pickupGrabNotified = false
      const clipName =
        interactionAnim === SitAnimationName.SIT
          ? SitAnimationName.STAND_TO_SIT
          : interactionAnim
      clip = clipName ? resolveSocialClip(clipName) : undefined
      // Hold the seated lower body while casting.
      if (clip && boating && fishingInteraction) {
        const seated = socialClipsByName.get(SitAnimationName.IDLE)
        if (seated) clip = seatedFishingClip(clip, seated)
      }
      // `/anim` may name a clip from any pack.
      if (!clip && clipName && DEBUG_ANIM_NAMES.has(clipName)) {
        clip = resolveClipByName(clipName)
        if (!clip) {
          if (debugPacksSearched) {
            // Every pack is loaded and none answers to the name: exit the
            // interact state instead of holding the pose forever.
            addChatMessage({
              text: translate('command.animMissing', { name: clipName }),
              sender: 'system',
            })
            interactionFinishedNotified = true
            onInteractionFinished?.()
            return
          }
          void Promise.all([
            loadSocialAnimations(),
            loadOffhandAnimations(),
          ]).then(() => {
            debugPacksSearched = true
            if (mixer && playerState === 'interact') playAnimationForState()
          })
          return
        }
      }
      if (!clip) {
        loadSocialAnimations()
        // While the packs load, keep the change pending so the frame loop
        // retries; a name missing from loaded packs stays consumed.
        if (socialClipsByName.size === 0) lastAnimKey = undefined
        return
      }
    } else {
      return // Unknown state
    }

    if (!clip) return

    const playOnce =
      playerState !== 'moving' &&
      clip !== stanceClip &&
      !(
        playerState === 'idle' &&
        (clip === weaponClip || clip === enchantClip || armorEnchant)
      ) &&
      interactionAnim !== FishingAnimationName.IDLE &&
      !HELD_EMOTE_ANIMS.has(interactionAnim ?? '')
    startAction(clip, playOnce)
    seekDanceBeat()
    if (clip === enchantClip) {
      if (armorEnchant) armorEnchantAction = currentAction
      else enchantAction = currentAction
    }
    if (clip === daggerClip)
      seekCurrentAction((Date.now() - (daggerCastAt() ?? Date.now())) / 1000)
  }

  function seekCurrentAction(seconds: number) {
    if (currentAction)
      currentAction.time = Math.min(
        currentAction.getClip().duration,
        Math.max(0, seconds)
      )
  }

  let beatClip: THREE.AnimationClip | null = null
  let beatClipLoops = false

  /** Run every frame, so a long frame or hidden tab cannot fall behind. */
  function seekDanceBeat() {
    if (!currentAction || danceBeatId === undefined) return
    const clip = currentAction.getClip()
    if (clip !== beatClip) {
      beatClip = clip
      beatClipLoops = LOOPING_EMOTE_ANIMS.has(clip.name)
    }
    if (!beatClipLoops) return
    const anchor = danceAnchors.get(danceBeatId)
    if (anchor !== undefined)
      currentAction.time = danceBeatTime(anchor, clip.duration)
  }

  function startAction(
    clip: THREE.AnimationClip,
    playOnce: boolean,
    fadeSeconds?: number
  ) {
    if (!mixer) return
    const newAction = mixer.clipAction(clip)
    newAction.reset()
    newAction.loop = playOnce ? THREE.LoopOnce : THREE.LoopRepeat
    newAction.clampWhenFinished = playOnce
    newAction.paused = false

    if (currentAction && newAction !== currentAction) {
      newAction.crossFadeFrom(
        currentAction,
        fadeSeconds !== undefined
          ? fadeSeconds
          : clip === daggerClip
            ? 0.065
            : clip.name === EXCAVATE_EMOTE_ANIM ||
                currentAction.getClip().name === EXCAVATE_EMOTE_ANIM
              ? 0.85
              : 0.3,
        false
      )
    }

    newAction.play()
    currentAction = newAction
  }

  function switchSitClip(name: string, loop: boolean, fadeSeconds?: number) {
    const clip = resolveSocialClip(name)
    if (!clip) return
    startAction(clip, !loop, fadeSeconds)
    sitSequence.lastTime = 0
  }

  /** A new chat message while seated plays the talk clip right away. */
  $effect(() => {
    if (chatBubble?.timestamp === undefined) return
    untrack(() => {
      if (
        playerState !== 'interact' ||
        interactionAnim !== SitAnimationName.SIT
      )
        return
      if (currentAction?.getClip().name !== SitAnimationName.IDLE) return
      switchSitClip(SitAnimationName.TALK, false)
    })
  })

  const hasCrossClips = () =>
    !!resolveSocialClip(SitAnimationName.CROSS_ENTER) &&
    !!resolveSocialClip(SitAnimationName.CROSS_IDLE) &&
    !!resolveSocialClip(SitAnimationName.CROSS_EXIT)

  /** Seated sequence: sit down → idle loop, then talk or a crossed-leg hold. */
  function advanceSitSequence() {
    if (!currentAction) return
    const clip = currentAction.getClip()
    const next = stepSitSequence(
      sitSequence,
      clip.name,
      currentAction.time,
      clip.duration,
      hasCrossClips
    )
    if (next) switchSitClip(next.clip, next.loop, next.fadeSeconds)
  }

  async function setupRealAnimation() {
    if (!destroyed && remotePlayerId !== undefined) await yieldForModel()
    const activeGltf = activeGltfData
    if (activeGltf && !destroyed && !mixer && !modelRoot) {
      console.log('Setting up real animation system')
      hitAction = null
      enchantAction = null
      armorEnchantAction = null
      enchantPoseUntil = 0
      hitClipLoaded = false

      const { clonedScene: cloned, modelRoot: newModelRoot } =
        createCharacterModelRoot(activeGltf.scene)

      const initialArmorKey = armorAppearanceKey(visibleArmor, appearance)
      enableCharacterBodyMesh(
        newModelRoot,
        threlte.renderer as unknown as WebGPURenderer
      )
      await applyCharacterArmor(newModelRoot, visibleArmor, appearance)
      if (destroyed) {
        disposeCharacterSkeletons(newModelRoot)
        return
      }
      appliedArmor = { root: newModelRoot, key: initialArmorKey }
      const initialIdleSkirt = femaleIdleSkirt(newModelRoot)
      const skirtClipsReady = initialIdleSkirt
        ? ensureFemaleSeatedSkirtClips()
        : Promise.resolve(true)

      // Modular models take their footwear offset from applyCharacterArmor.
      if (!cloned.userData.modular_character)
        cloned.position.y = computeSoleGroundOffset(newModelRoot)
      // Compiles alongside the retargeting below; awaited before mounting.
      const warmed = warmupPipelines(
        threlte,
        `character:${modelPath}`,
        newModelRoot
      )

      const baseAnimations = getGltfAnimations(activeGltf)
      const locomotionAnimations = getGltfAnimations(locomotionGltfData)
      const combatMeleeAnimations = getGltfAnimations(combatMeleeGltfData)

      console.log(`Found ${baseAnimations.length} base animation clips`)
      console.log(
        `Found ${locomotionAnimations.length} locomotion animation clips`
      )
      console.log(
        `Found ${combatMeleeAnimations.length} combat melee animation clips`
      )

      // Collect all node names in the cloned model
      // eslint-disable-next-line svelte/prefer-svelte-reactivity
      const modelNodeNames = new Set()
      cloned.traverse((obj) => {
        if (obj.name) modelNodeNames.add(obj.name)
      })
      console.log(`Model has ${modelNodeNames.size} named nodes`)
      console.log('Model node names:', Array.from(modelNodeNames).slice(0, 10))

      const orderedSelections = selectOrderedCharacterAnimations(
        baseAnimations,
        locomotionAnimations,
        combatMeleeAnimations,
        { preferBaseClips: usesOwnClips(modelPath) }
      )
      const animations = isModularModel(modelPath)
        ? orderedSelections.map((selection) => selection.clip)
        : retargetOrderedCharacterAnimationsForModel(
            newModelRoot,
            orderedSelections,
            {
              base: activeGltf.scene,
              locomotion: locomotionGltfData?.scene,
              combatMelee: combatMeleeGltfData?.scene,
            }
          )

      const [clips, , skirtLoaded] = await Promise.all([
        animations,
        warmed,
        skirtClipsReady,
      ])
      if (destroyed) {
        disposeCharacterSkeletons(newModelRoot)
        return
      }
      if (skirtLoaded) appliedIdleSkirt = initialIdleSkirt
      validAnimations = clips

      for (const selection of orderedSelections) {
        if (selection.fromFallback) {
          console.log(
            `❌ Missing animation: ${selection.name} (using fallback)`
          )
        } else {
          const source =
            selection.source === 'base' ? 'model' : `${selection.source}.glb`
          console.log(`✅ Found animation: ${selection.name} (${source})`)
        }

        if (selection.name === AnimationName.HIT) {
          hitClipLoaded = !selection.fromFallback
        }

        if (selection.name === AnimationName.COMBAT_IDLE) {
          combatIdleClipLoaded = !selection.fromFallback
        }

        if (selection.name === AnimationName.SLASH1 && onAttackDuration) {
          onAttackDuration(selection.clip.duration)
        }
      }

      console.log(`Found ${validAnimations.length} valid animations`)

      if (validAnimations.length > 0) {
        try {
          // Setup mixer
          mixer = new THREE.AnimationMixer(newModelRoot)

          // Play appropriate animation based on isMoving state
          playAnimationForState()
        } catch (error) {
          console.warn('Failed to start player animation clips', error)
          if (mixer) {
            mixer.stopAllAction()
            mixer = null
          }
          currentAction = null
          validAnimations = []
        }
      } else {
        console.warn('No suitable animations found with strict filtering')

        // Fallback: try to play any animation without filtering
        const fallbackAnimations =
          baseAnimations.length > 0
            ? baseAnimations
            : combatMeleeAnimations.length > 0
              ? combatMeleeAnimations
              : locomotionAnimations
        if (fallbackAnimations.length > 0) {
          console.log(
            'Trying fallback: playing first animation without filtering'
          )
          mixer = new THREE.AnimationMixer(newModelRoot)
          const clip = fallbackAnimations[0]
          console.log(
            `Playing fallback animation: ${clip.name}, duration: ${clip.duration}s`
          )

          currentAction = mixer.clipAction(clip)
          currentAction.reset()
          currentAction.loop = THREE.LoopRepeat
          currentAction.paused = false
          currentAction.play()
        } else {
          console.log('No animations available at all')
        }
      }

      clonedScene = cloned
      modelRoot = newModelRoot
      effectAnchors = new PlayerEffectAnchors(cloned)
      void loadEnchantAnimations(modelPath, newModelRoot)
        .then((clips) => {
          if (modelRoot !== newModelRoot) return
          enchantClips = clips
          if (activeEnchantClip()) lastAnimKey = undefined
        })
        .catch((error) =>
          console.warn('Failed to load enchantment animation', error)
        )

      if (isCurrentPlayer) {
        const rightHand = findBoneByName(cloned, 'RightHand')
        if (rightHand) localPlayerRightHand.set(rightHand)
      }
    }
  }

  let destroyed = false

  onMount(() => {
    // Wait for all GLTFs (character model + animation packs) to load
    isLoading = true
    glbReady
      .then(() => setupRealAnimation())
      .catch((error) => console.error('Failed to load player model', error))
      .finally(() => {
        if (!destroyed) isLoading = false
      })

    // Cleanup on unmount
    return () => {
      destroyed = true
      detachWeapon()
      detachOffhand()
      detachMusicProp()
      dropWarHorn()
      daggerTrail?.dispose()
      daggerTrail = undefined
      if (mixer) {
        mixer.stopAllAction()
        if (modelRoot) mixer.uncacheRoot(modelRoot)
        mixer = null
      }
      hitAction = null
      if (modelRoot) {
        disposeCharacterSkeletons(modelRoot)
        disposeObjectTree(modelRoot)
        modelRoot = null
      }
      clonedScene = null
      effectAnchors = null
      attachedWeaponItemId = null
      desiredWeaponItemId = null
      attachedOffhandItemId = null
      desiredOffhandItemId = null
      musicPropObject = null
      musicPropAttached = false
      detachTorchFire()
      if (isCurrentPlayer) localPlayerRightHand.set(null)
    }
  })

  export function getNametagGroup() {
    return nametagGroup
  }

  export function getModelGroup() {
    return modelGroup
  }

  export function getShieldAnchor(target: THREE.Vector3) {
    return effectAnchors?.getWorldPosition(true, 'LeftHand', target) ?? false
  }

  export function getEnchantAnchor(
    weapon: boolean,
    target: EnchantEffectAnchor
  ) {
    target.weapon = weapon ? weaponObject : null
    if (weapon && !target.weapon?.visible) return false
    return (
      effectAnchors?.getWorldPosition(
        weapon,
        mainHandBoneFor(equippedMainHandItemId),
        target.position
      ) ?? false
    )
  }

  // Only extends, so it never cuts an enchantment pose short.
  export function setLevelUpPoseUntil(until: number) {
    if (until > enchantPoseUntil)
      setEnchantPoseUntil(until, equippedMainHandItemId !== null)
  }

  // The server holds swings through Primal Roar's cast but not Healing
  // Prayer's, so the next swing cuts the prayer short.
  function playCastPose(name: string, cutBySwing: boolean) {
    const start = Date.now()
    const swing = attackCounter
    void loadSocialAnimations().then(() => {
      const clip = socialClipsByName.get(name)
      if (!clip) return
      // Ends as the idle overlap starts, so the tail blends into idle.
      castPose = {
        clip: name,
        until: start + Math.max(0, clip.duration - OVERLAP_BEFORE_END) * 1000,
        swing,
        cutBySwing,
      }
    })
  }

  export function playRoar(audible: boolean) {
    if (audible) playPrimalRoarSound(gender, ROAR_CRY_DELAY_MS)
    playCastPose(ROAR_ANIMATION, false)
  }

  export function playHeal() {
    playCastPose(HEAL_ANIMATION, true)
  }

  let warHornProp: THREE.Object3D | null = null
  let warHornLease: (() => void) | null = null

  function dropWarHorn() {
    if (warHornProp) {
      warHornProp.removeFromParent()
      disposeObjectTree(warHornProp)
      warHornProp = null
    }
    warHornLease?.()
    warHornLease = null
  }

  /** Blow the horn in the right hand; it sounds at `gain` at the lips. */
  export async function playWarHorn(gain: number) {
    const root = modelRoot
    if (!root) return
    const release = retainGLB(WAR_HORN_MODEL)
    try {
      const [clips, { scene }] = await Promise.all([
        loadWeaponAnimations(modelPath, root, { pack: WAR_HORN_PACK }),
        loadWarmGLB(WAR_HORN_MODEL, { leased: true }),
      ])
      if (destroyed || modelRoot !== root) {
        release()
        return
      }
      warHornClip = clips.get(WAR_HORN_CLIP)
      const hand = root.getObjectByName('RightHand')
      if (!warHornClip || !hand) {
        release()
        return
      }
      dropWarHorn()
      warHornLease = release
      warHornProp = scene.clone()
      poseMainHandProp(warHornProp, 'war_horn_1', undefined, modelPath)
      hand.add(warHornProp)
      warHornAt = Date.now()
      playPropSound('warHorn', WAR_HORN_RAISE_SECONDS * 1000, gain)
    } catch (error) {
      release()
      console.error('Failed to blow the war horn', error)
    }
  }

  export function setEnchantPoseUntil(until: number, weapon: boolean) {
    enchantPoseUntil = until
    enchantWeapon = weapon
  }

  export function getHoverMeshGroup() {
    return hoverProxyGroup
  }

  function updateHeldPropVisibility() {
    if (excavationTool)
      excavationTool.visible =
        !riding &&
        playerState !== 'dead' &&
        (playerState !== 'interact' || interactionAnim === EXCAVATE_EMOTE_ANIM)
    const handsOnOars =
      boating && canRow && (rowing || (boatMount?.rowingWeight ?? 0) >= 0.001)
    const pushing = toilNow()?.clip === cartPushClip && !!cartPushClip
    if (weaponObject) {
      weaponObject.visible =
        !warHornProp &&
        !riding &&
        !handsOnOars &&
        !pushing &&
        (playerState !== 'interact' || fishingInteraction)
    }
    const offhandVisible =
      !warHornProp &&
      !riding &&
      !handsOnOars &&
      !pushing &&
      playerState !== 'interact'
    if (offhandObject) offhandObject.visible = offhandVisible
    if (torchFireGroup) torchFireGroup.visible = offhandVisible
  }

  // Tag the model group so the click raycast can resolve NPC models
  // back to their player id.
  $effect(() => {
    if (modelGroup && npcPlayerId) {
      modelGroup.userData.npcPlayerId = npcPlayerId
    }
    if (modelGroup && remotePlayerId) {
      modelGroup.userData.remotePlayerId = remotePlayerId
    }
  })

  function petGroundY(x: number, z: number) {
    const y = modelGroup?.position.y ?? position.y
    return boating ? y : entityGroundY(heightManager, floorLevel, x, z, y, y)
  }

  function petSegmentBlocked(x0: number, z0: number, x1: number, z1: number) {
    if (boating) return false
    const y = modelGroup?.position.y ?? position.y
    return isEntitySegmentBlocked(floorLevel, x0, z0, x1, z1, y)
  }

  // Step the cape after the mixer and pose corrections.
  export function update(deltaTime: number, wind: WindState | null = null) {
    fishingReel?.restore()
    enchantGrip?.update(0)
    riderMotion?.restore()
    rowingMotion?.restore()
    updatePose(deltaTime)
    const onScreen = !teleportHidden && position.y > OFFSCREEN_Y / 2
    let perch = null
    if (
      onScreen &&
      shoulder &&
      playerState === 'idle' &&
      !riding &&
      !boating &&
      !petrified
    ) {
      perch = shoulderPerch(shoulder, perchPosition)
      modelGroup?.parent?.worldToLocal(perch)
    }
    const food =
      treatId != null ? groundItemManager.activeTreat(treatId) : undefined
    const petOwnerPosition = modelGroup?.position ?? position
    if (
      onScreen &&
      food &&
      petCompanion &&
      Math.hypot(
        food.position.x - petOwnerPosition.x,
        food.position.z - petOwnerPosition.z
      ) <= 4 &&
      (petCompanion.crow ||
        (!petSegmentBlocked(
          petOwnerPosition.x,
          petOwnerPosition.z,
          food.position.x,
          food.position.z
        ) &&
          (!petCompanion.root.visible ||
            !petSegmentBlocked(
              petCompanion.root.position.x,
              petCompanion.root.position.z,
              food.position.x,
              food.position.z
            ))))
    ) {
      petCompanion.approachTreat(
        deltaTime,
        food.instanceId,
        food.position.x,
        food.position.z,
        petOwnerPosition.y
      )
      petCompanion.root.visible = true
    } else {
      treatId = undefined
      petCompanion?.update(
        deltaTime,
        petOwnerPosition,
        modelGroup?.rotation.y ?? rotation,
        onScreen,
        perch,
        playerState === 'attack',
        boating ? undefined : petSegmentBlocked
      )
    }
    if (onScreen && petCompanion && !petCompanion.crow)
      petCompanion.alignToGround(petGroundY)
    if (petCompanion && floorLevel === $sceneFloorLevel && treatId == null)
      petCompanion.updateCall(deltaTime, currentPlayerPosition)
    if (petLabel && petCompanion && camera) {
      petLabel.visible = petCompanion.loaded && petCompanion.root.visible
      if (petLabel.visible) {
        petLabel.position.copy(petCompanion.root.position)
        petLabel.position.y +=
          petCompanion.height + 0.19 + (petCompanion.crow?.elevation ?? 0)
        if (petCompanion.crow?.perched) {
          const yaw = modelGroup?.rotation.y ?? rotation
          petLabel.position.x += 0.42 * Math.cos(yaw)
          petLabel.position.z -= 0.42 * Math.sin(yaw)
        }
      }
    }
    if (boatWater && camera) {
      boatWater.update(deltaTime, camera, rowing, waterSunDirection?.y ?? 1)
    }
    updateHeldPropVisibility()
    if (
      daggerTrail &&
      modelRoot &&
      weaponObject &&
      (playerState === 'attack' || playerState === 'idle') &&
      currentAction &&
      currentAction.getClip() === daggerClip &&
      !riding
    ) {
      modelRoot.updateWorldMatrix(true, true)
      daggerTrail.update(weaponObject, modelRoot, currentAction.time)
    } else daggerTrail?.clear()
    if (riding && horseMount) {
      riderMotion?.apply(
        horseMount.riderHipLift,
        horseMount.riderHandLift,
        horseMount.riderIdleWeight,
        horseMount.riderFacingYaw
      )
      horseReins?.update()
    }
    if (boating && boatMount && canRow) {
      rowingMotion?.applyRowing(
        boatMount.grips,
        boatMount.riderLean,
        boatMount.rowingWeight
      )
    }
    const currentClip = currentAction?.getClip()
    const weaponIdle = weaponClips.get(weaponAnimationProfile?.idle ?? '')
    const armorEnchantWeight = armorEnchantAction?.getEffectiveWeight() ?? 0
    weaponGrip?.update(
      !riding &&
        !enchantAction?.getEffectiveWeight() &&
        !armorEnchantWeight &&
        !(
          weaponAnimationProfile?.restIdle &&
          currentClip?.name !== weaponAnimationProfile.attack
        ) &&
        (weaponClips.has(currentClip?.name ?? '') ||
          (!!weaponIdle && isArmorEnchantHold(currentClip, weaponIdle)))
    )
    const enchantWeight = enchantAction?.getEffectiveWeight() ?? 0
    if (armorEnchantWeight > 0) enchantGrip?.update(armorEnchantWeight, true)
    else if (enchantWeight > 0) enchantGrip?.update(enchantWeight)
    fishingReel?.update(
      deltaTime,
      fishingReelStance(isCurrentPlayer ? undefined : remotePlayerId),
      playerState === 'interact' &&
        interactionAnim === FishingAnimationName.IDLE &&
        !riding,
      catchPresentation
    )
    if (warHornProp && (!warHornClip || toilNow()?.clip !== warHornClip)) {
      dropWarHorn()
      updateHeldPropVisibility()
    }
    if (capeRig) capeRig.root.visible = onScreen
    if (isCurrentPlayer) seeThrough.update(modelGroup, $localInvisible)
    petrify.update(modelGroup, petrified)
    const physics = secondaryMotion.next(deltaTime, onScreen, isCurrentPlayer)
    if (!physics) return
    const { deltaTime: dt, reset, step } = physics
    if (reset) capeRig?.reset()
    capeRig?.update(dt, wind, step)
    if (modelRoot) {
      updateValkyrieWings(modelRoot, dt, currentAction)
      updatePeltPhysics(modelRoot, dt, wind, step, reset)
    }
  }

  // Function to update mixer and animation state and nametag
  function updatePose(deltaTime: number) {
    const displayedRotation = movementRotation.update(
      rotation,
      deltaTime,
      smoothRotation
    )
    // Vector3 mutations need a direct frame update.
    if (modelGroup) {
      const yOffset = playerState === 'interact' ? interactOffsetY : 0
      const groundY =
        isCurrentPlayer && !riding && !boating
          ? localPlayerRenderY(floorLevel, position.x, position.y, position.z)
          : position.y
      modelGroup.position.set(position.x, groundY + yOffset, position.z)
      modelGroup.rotation.y = displayedRotation
    }
    if (hoverProxyGroup) {
      hoverProxyGroup.position.set(position.x, position.y, position.z)
    }
    if (isHoveredPlayer) {
      if (
        !ringPos ||
        ringPos.x !== position.x ||
        ringPos.y !== position.y ||
        ringPos.z !== position.z
      ) {
        ringPos = { x: position.x, y: position.y, z: position.z }
      }
    } else if (ringPos) {
      ringPos = null
    }

    if (camera && nametagGroup && hasNametagContent) {
      _nametagPos.set(position.x, position.y + 2.2, position.z)
      const dist = camera.position.distanceTo(_nametagPos)

      const mountHeight = riding ? 0.9 : 0
      const minHeight = 2.0 + mountHeight
      const maxHeight = 2.5 + mountHeight

      nametagScale = billboardScale(dist)
      nametagHeight = minHeight + billboardZoomT(dist) * (maxHeight - minHeight)

      nametagGroup.position.set(
        position.x,
        position.y + nametagHeight,
        position.z
      )
      if (isCurrentPlayer && size.current.height > 0) {
        const pxPerUnit =
          (camera.projectionMatrix.elements[5] * size.current.height) / 2
        _nametagUp.setFromMatrixColumn(camera.matrixWorld, 1)
        nametagGroup.position.addScaledVector(
          _nametagUp,
          LOCAL_NAMETAG_OFFSET_PX / pxPerUnit
        )
      }
      nametagGroup.scale.set(nametagScale, nametagScale, nametagScale)
      nametagGroup.quaternion.copy(camera.quaternion)
    }

    if (camera) {
      damageText.update(
        deltaTime,
        position.x,
        position.y,
        position.z,
        camera,
        { damage: lastDamageInfo, regen: lastRegenInfo, gold: lastGoldInfo },
        nametagHeight + 0.04,
        showNameplate && lastDamageInfo?.hit
          ? playerHitHeight(
              camera,
              size.current.height,
              nametagHeight,
              isCurrentPlayer ? LOCAL_NAMETAG_OFFSET_PX : 0,
              !!title
            )
          : undefined
      )
    }

    if (boatMount && riderGroup && modelGroup) {
      boatMount.update(deltaTime, playerState === 'moving' ? _speed : 0, canRow)
      boatMount.seat.getWorldPosition(seatPosition)
      riderGroup.position.copy(modelGroup.worldToLocal(seatPosition))
      riderGroup.position.y += boatMount.riderBaseOffsetY
      riderGroup.quaternion.copy(boatMount.root.quaternion)
      if (canRow || fishingInteraction) {
        riderGroup.quaternion.multiply(boatMount.seat.quaternion)
      }
    } else if (horseMount && riderGroup && modelGroup) {
      horseMount.update(
        deltaTime,
        playerState === 'moving' ? _speed : 0,
        rotation,
        position
      )
      horseMount.seat.getWorldPosition(seatPosition)
      riderGroup.position.copy(modelGroup.worldToLocal(seatPosition))
      riderGroup.position.y += horseMount.riderBaseOffsetY
      riderGroup.quaternion.identity()
    } else if (riderGroup) {
      riderGroup.position.set(0, 0, 0)
      riderGroup.quaternion.identity()
    }
    if (!mixer) return

    // Update debug info for slow mode
    const currentTS = get(timeScale)
    if (currentTS < 1.0 && currentAction) {
      const time = currentAction.time.toFixed(2)
      const duration = currentAction.getClip().duration.toFixed(2)
      const animName = currentAction.getClip().name
      animDebugInfo = `[${animName}] ${time}s / ${duration}s`
    } else {
      animDebugInfo = ''
    }

    // Update mixer with provided deltaTime
    if (currentAction) {
      mixer.update(petrified ? 0 : deltaTime)
      if (!petrified && currentTS >= 1) seekDanceBeat()
      if (excavationTool?.visible) {
        applyExcavationGrip(excavationGrip)
      }

      const clip = currentAction.getClip()
      if (clip && clip.duration > 0) {
        // Calculate remaining time (without modulo)
        const remainingTime = clip.duration - currentAction.time
        if (clip === daggerClip && remainingTime <= 0.001) {
          if (playerState === 'idle') {
            playAnimationForState()
            return
          } else if (playerState === 'attack' && combatIdleClip()) {
            startAction(combatIdleClip()!, false)
            return
          }
        }

        // Trigger next animation once when conditions are met (0.3 seconds remaining)
        if (
          remainingTime <= OVERLAP_BEFORE_END &&
          currentAction.loop === THREE.LoopOnce &&
          playerState === 'idle' &&
          !riding
        ) {
          playAnimationForState()
          return // Early return to prevent duplicate calls below
        }

        // A finished swing would otherwise freeze on its last frame until the next one.
        if (
          playerState === 'attack' &&
          remainingTime <= 0.05 &&
          clip.name === weaponAnimationProfile?.attack
        ) {
          const idle = swingIdleClip()
          if (idle) startAction(idle, false)
        }
        if (
          playerState === 'attack' &&
          remainingTime <= OVERLAP_BEFORE_END &&
          clip.name === AnimationName.SLASH1 &&
          // When the pack lacked the clip the ordered array substituted a
          // fallback there — clamping is better than looping a swing.
          combatIdleClip()
        ) {
          startAction(combatIdleClip()!, false)
        }
      }
    }

    if (playerState !== 'dead') {
      dyingFinishedNotified = false
    } else if (
      isCurrentPlayer &&
      onDyingFinished &&
      !dyingFinishedNotified &&
      currentAction
    ) {
      const clip = currentAction.getClip()
      if (
        clip.name === AnimationName.DYING &&
        currentAction.time >= clip.duration - 0.001
      ) {
        dyingFinishedNotified = true
        onDyingFinished()
      }
    }

    if (playerState !== 'interact') {
      interactionFinishedNotified = false
      pickupGrabNotified = false
    } else if (interactionAnim === SitAnimationName.SIT) {
      advanceSitSequence()
    } else if (
      currentAction &&
      interactionAnim &&
      // Pickup, the fishing cast, and one-shot emotes are interactions
      // remote players end on their own rather than waiting a round-trip for
      // StopInteraction, so the finish callback must fire for remotes too.
      // Held poses (bench, forge) and held emotes keep waiting for their
      // StopInteraction — a looping clip never "finishes".
      !HELD_EMOTE_ANIMS.has(interactionAnim) &&
      (isCurrentPlayer ||
        interactionAnim === 'pickup' ||
        interactionAnim === FishingAnimationName.CAST ||
        interactionAnim === SitAnimationName.SIT_TO_STAND ||
        isSelfEndingEmote(interactionAnim))
    ) {
      const clip = currentAction.getClip()
      if (clip.name === interactionAnim) {
        if (
          onPickupGrab &&
          !pickupGrabNotified &&
          interactionAnim === 'pickup' &&
          currentAction.time >= clip.duration * 0.35
        ) {
          pickupGrabNotified = true
          onPickupGrab()
        }
        if (
          onInteractionFinished &&
          !interactionFinishedNotified &&
          currentAction.time >= clip.duration - 0.001
        ) {
          interactionFinishedNotified = true
          onInteractionFinished()
        }
      }
    }

    if (lastHitCounter !== hitCounter) {
      lastHitCounter = hitCounter
      if (hitCounter !== undefined && playerState !== 'dead') playHitReaction()
    }

    // Update animation state
    if (validAnimations.length > 0) {
      const stabLandsAt = chargeStabLandsAt()
      const pushAt = toilNow()?.at
      const stateKey =
        boating && canRow
          ? 'boating'
          : riding && ridingClip
            ? 'riding'
            : playerState === 'interact'
              ? `interact:${interactionAnim}:${interactionCounter}`
              : stabLandsAt !== undefined
                ? `charge-stab:${stabLandsAt}`
                : pushAt !== undefined
                  ? `cart-push:${pushAt}`
                  : playerState === 'moving'
                    ? `moving:${movementMode}`
                    : castPose && activeCastClip()
                      ? `cast:${castPose.clip}`
                      : playerState === 'attack'
                        ? `attack:${attackCounter}:${daggerCastAt() ?? ''}`
                        : activeArmorEnchant()
                          ? 'enchant-armor'
                          : activeEnchantClip()
                            ? 'enchant-weapon'
                            : playerState
      const animKey = `${equippedMainHandItemId ?? ''}:${stateKey}`
      if (lastAnimKey !== animKey) {
        lastAnimKey = animKey
        playAnimationForState()
      }
    }

    // Update torch fire particles
    if (torchFire && torchTipNode) {
      torchTipNode.getWorldPosition(_torchTipWorld)
      torchFire.setOrigin(_torchTipWorld)
      torchFire.update(deltaTime, camera)
    }
  }
</script>

<T.Group visible={!teleportHidden}>
  {#if petCompanion}
    <T is={petCompanion.root} />
    {@const hunger = isCurrentPlayer && pet ? petHungerKey(pet) : null}
    {@const warning = isCurrentPlayer && $petWeightWarning}
    {#if pet && ($characterNameplatesVisible || hunger || warning)}
      <T.Group bind:ref={petLabel} visible={false}>
        {#if petLabel}
          {#snippet foodIcon()}
            <PetBubbleIcon kind={pet.kind} />
          {/snippet}
          {#snippet weightIcon()}
            <PetBubbleIcon kind="weight" />
          {/snippet}
          <Nameplate
            anchor={petLabel}
            kind="pet"
            text={$characterNameplatesVisible ? pet.name : ''}
            suffix={$characterNameplatesVisible && hunger ? $t(hunger) : null}
            suffixColor="#ffcd7e"
            bubble={hunger ? foodIcon : undefined}
            notice={warning ? weightIcon : undefined}
            onBubbleShow={() => playPetCall(pet.kind, 'alert')}
            color="#ffe4a3"
          />
        {/if}
      </T.Group>
    {/if}
  {/if}
  <!-- Character Model -->
  {#if boatWater}
    <T is={boatWater.group} />
  {/if}
  {#if modelRoot}
    <T.Group
      bind:ref={modelGroup}
      position={[position.x, position.y, position.z]}
      oncreate={(group) => {
        group.rotation.y = movementRotation.update(rotation, 0, smoothRotation)
      }}
    >
      <!-- 3D Character Model with real animations -->
      {#if horseMount}
        <T is={horseMount.root} />
      {/if}
      {#if boatMount}
        <T is={boatMount.root} />
      {/if}
      <T.Group bind:ref={riderGroup}>
        <T is={modelRoot} />
      </T.Group>
    </T.Group>
  {/if}

  {#if !isCurrentPlayer && remotePlayerId !== undefined}
    <!-- Invisible box the 20 Hz hover raycast tests; kept out of the model
       group so clicks still hit the actual silhouette. -->
    <T.Group
      bind:ref={hoverProxyGroup}
      position={[position.x, position.y, position.z]}
      userData={{ remotePlayerId }}
    >
      <T.Mesh
        visible={false}
        geometry={HOVER_GEOMETRY}
        material={HOVER_MATERIAL}
        position={[0, HOVER_BOX.y / 2, 0]}
        scale={isHoveredPlayer ? HOVER_SCALE_STICKY : HOVER_SCALE_IDLE}
      />
    </T.Group>

    {#if isHoveredPlayer && ringPos && health > 0}
      <TargetRing
        {heightManager}
        x={ringPos.x}
        z={ringPos.z}
        radius={0.55}
        {floorLevel}
        fallbackY={ringPos.y}
        color="#4da6ff"
      />
    {/if}
  {/if}

  <!-- Torch fire particles (world space) -->
  {#if torchFireGroup}
    <T is={torchFireGroup} />
  {/if}

  <!-- Name tag (separate from character to avoid rotation inheritance) -->
  <T.Group bind:ref={nametagGroup} renderOrder={nametagRenderOrder}>
    {#if nametagGroup && showNameplate && name}
      <Nameplate
        anchor={nametagGroup}
        text={name}
        local={isCurrentPlayer}
        title={title ? $titleName(title) : undefined}
        titleColor={title ? titleColor(title) : undefined}
        suffix={family ?? (rank ? $t(`rank.${rank}` as MessageKey) : null)}
        suffixColor={isCurrentPlayer ? '#56bfc4' : '#cdeec4'}
        color={isCurrentPlayer ? '#4299e1' : '#ffffff'}
      />
    {/if}

    {#if isCurrentPlayer}
      <ResourceBar
        y={-0.42 + RESOURCE_BAR_HEIGHT}
        ratio={Math.max(0.001, displayedHealthRatio)}
        color="#ff0000"
        shieldRatio={tempHealthRatio}
        onTop
        renderOrder={LOCAL_NAMETAG_RENDER_ORDER}
      />
      {#if $visibleMana}
        <ResourceBar
          y={-0.42}
          ratio={$visibleMana.mana / $visibleMana.max_mana}
          color="#4299e1"
          onTop
          renderOrder={LOCAL_NAMETAG_RENDER_ORDER}
        />
      {/if}
    {:else if maxHealth > 0 && health > 0}
      <!-- Other players' HP reaches only stethoscope wearers. -->
      <ResourceBar
        y={-0.38 + RESOURCE_BAR_HEIGHT}
        ratio={Math.max(0.001, displayedHealthRatio)}
        color="#ff0000"
        onTop={nametagOnTop}
        renderOrder={nametagRenderOrder}
      />
    {/if}

    {#if animDebugInfo}
      <TextLabel
        text={animDebugInfo}
        fontSize={0.2}
        color="#ffff00"
        position={[0, 0.4, 0]}
        anchorX="center"
        anchorY="middle"
        depthTest={!nametagOnTop}
      />
    {/if}
  </T.Group>

  <!-- Chat bubble (appears above player when they send a message) -->
  {#if chatBubble}
    <ChatBubble
      {position}
      {camera}
      message={chatBubble.message}
      shout={chatBubble.shout}
    />
  {/if}
</T.Group>

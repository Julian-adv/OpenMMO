<script lang="ts">
  import { GroundReflection } from '../effects/ground-reflection'
  import { setupPointShadow } from '../utils/pointShadow'
  import { deferShaderBuilds } from '../utils/deferredShaderBuild'
  import { beginModelStreaming } from '../utils/frameYield'
  import { T, useTask, useThrelte } from '@threlte/core'
  import { OrbitControls } from '@threlte/extras'
  import * as THREE from 'three'
  import { get } from 'svelte/store'
  import { ClippingGroup, type WebGPURenderer } from 'three/webgpu'
  import {
    createRainPuddleUniforms,
    updateRainPuddleLighting,
  } from '../shaders/rain-puddle-nodes'
  import { weather_snow_cover_at } from '../wasm/onlinerpg_shared'
  import { onDestroy, onMount, untrack } from 'svelte'
  import {
    gameStore,
    resetGameStore,
    hoveredSignpost,
    hoveredNameLabel,
    type LocalPlayer,
    type RemotePlayer,
    type ChatBubble,
  } from '../stores/gameStore'
  import SignpostBubble from './ChatBubble.svelte'
  import HoverNameLabel from './HoverNameLabel.svelte'
  import TargetRing from './TargetRing.svelte'
  import WatchMarkerBeacon from './WatchMarkerBeacon.svelte'
  import { watchMarker } from '../stores/watchStore'
  import { ownPlayerFloor } from '../network/ownFloor'
  import {
    startChatBubbleChecker,
    stopChatBubbleChecker,
  } from '../managers/chatBubbleManager'
  import { remotePlayerManager } from '../managers/remotePlayerManager'
  import { networkManager } from '../network/socket'
  import { terrainSnapshotKeys } from '../network/messageHandlers'
  import { monsterManager } from '../managers/monsterManager'
  import type PlayerModel from './PlayerModel.svelte'
  import type PlayerControl from './PlayerControl.svelte'
  import type { PlayerControlEvent } from './player-control/events'
  import type Monster from './Monster.svelte'
  import GameSceneTerrainLayer from './game-scene/GameSceneTerrainLayer.svelte'
  import GameSceneWaterFieldLayer from './game-scene/GameSceneWaterFieldLayer.svelte'
  import GameSceneRiverRocksLayer from './game-scene/GameSceneRiverRocksLayer.svelte'
  import GameSceneShoreSprayLayer from './game-scene/GameSceneShoreSprayLayer.svelte'
  import GameSceneFootprintsLayer from './game-scene/GameSceneFootprintsLayer.svelte'
  import {
    FootstepSounds,
    FOOTSTEP_HEARING_RANGE_M,
    type Walker,
  } from '../effects/footstep-sounds'
  import { walkSurfaceAt } from '../utils/walkSurface'
  import { shortestWrappedDeltaX } from '../terrain/world-wrap'
  import {
    playFootstepSound,
    preloadFootstepSounds,
  } from '../managers/sfxManager'
  import GameSceneGrassLayer from './game-scene/GameSceneGrassLayer.svelte'
  import GameSceneTreeLayer from './game-scene/GameSceneTreeLayer.svelte'
  import GameSceneWindParticles from './game-scene/GameSceneWindParticles.svelte'
  import GameSceneRainLayer from './game-scene/GameSceneRainLayer.svelte'
  import GameSceneSnowLayer from './game-scene/GameSceneSnowLayer.svelte'
  import { snowCover } from '../shaders/snow-cover-nodes'
  import { SnowCoverTracker } from '../utils/snowCover'
  import { RoadSnowPainter } from '../utils/roadSnowPainter'
  import {
    getWindLeafShare,
    leavesLeft,
    setFoliageDay,
  } from '../shaders/foliage-season-nodes'
  import { winterDay } from '../utils/foliageSeason'
  import {
    getLightningDirection,
    getLightningStrength,
    stopRainAmbience,
    updateRainAmbience,
  } from '../managers/rainAmbienceManager'
  import { setRainIntensity } from '../managers/bgmManager'
  import GameSceneHousingLayer from './game-scene/GameSceneHousingLayer.svelte'
  import GameSceneLandClaimLayer from './game-scene/GameSceneLandClaimLayer.svelte'
  import GameSceneHousePlacementLayer from './game-scene/GameSceneHousePlacementLayer.svelte'
  import GameSceneFencesLayer from './game-scene/GameSceneFencesLayer.svelte'
  import GameSceneLandscapingLayer from './game-scene/GameSceneLandscapingLayer.svelte'
  import GameSceneEstateChestsLayer from './game-scene/GameSceneEstateChestsLayer.svelte'
  import GameSceneFurnitureShopLayer from './game-scene/GameSceneFurnitureShopLayer.svelte'
  import GameSceneDungeonLayer from './game-scene/GameSceneDungeonLayer.svelte'
  import { isUnderground } from '../stores/dungeonStore'
  import { damageTextPool } from '../effects/damage-text-pool'
  import { updatePropTexts } from '../effects/prop-text'
  import { playerInsideHouseId } from '../stores/housingStore'
  import { drainTileWork } from '../utils/tileWorkQueue'
  import { isMounted } from '../utils/mounts'
  import { FRAME_TIME_MS, simulationSteps } from '../utils/frameTiming'
  import { createRenderCadence } from '../utils/renderCadence'
  import { bootstrapSceneAssets } from './game-scene/asset-bootstrap'
  import { maybeSendEnvReport } from '../utils/clientEnvReport'
  import { warnSoftwareRendering } from '../utils/softwareRenderingWarning'
  import GameScenePlayersLayer from './game-scene/GameScenePlayersLayer.svelte'
  import GameSceneMonstersLayer from './game-scene/GameSceneMonstersLayer.svelte'
  import GameSceneGroundItemsLayer from './game-scene/GameSceneGroundItemsLayer.svelte'
  import GameSceneCampfiresLayer from './game-scene/GameSceneCampfiresLayer.svelte'
  import GameSceneStallsLayer from './game-scene/GameSceneStallsLayer.svelte'
  import GameSceneMealsLayer from './game-scene/GameSceneMealsLayer.svelte'
  import GameSceneTipHatsLayer from './game-scene/GameSceneTipHatsLayer.svelte'
  import FishingBobber from './FishingBobber.svelte'
  import ArrowFlight from './Arrow.svelte'
  import { loadGLB } from '../utils/gltfCache'
  import itemDefs from '../data/itemDefs'
  import { SvelteMap } from 'svelte/reactivity'
  import { getObjectModelPath } from '../utils/modelPaths'
  import { fishingBobbers, myFishing } from '../stores/fishingStore'
  import {
    arrowsInFlight,
    launchArrow,
    takeArrowRequests,
  } from '../stores/arrowStore'
  import { instrumentPanelVisible } from '../stores/instrumentStore'
  import LazyContent from './LazyContent.svelte'
  import ObjectOverlay from './map-editor/ObjectOverlay.svelte'
  import MirrorReflections from './game-scene/MirrorReflections.svelte'
  import { type PlayerState } from '../utils/movementUtils'
  import {
    SUN_MAX_INTENSITY,
    SUN_DAY_DURATION_SECONDS,
    computeSunLightSnapshot,
    type SunLightSnapshot,
    type CalendarDate,
  } from '../utils/celestialSimulation'
  import {
    cameraDistance,
    cameraResetNonce,
    cameraYawResetNonce,
  } from '../stores/cameraStore'
  import { cameraYaw, setCameraView } from '../utils/camera-view'
  import {
    timeScale,
    sunTimeScale,
    sunDebugOffset,
    serverGameTime,
  } from '../stores/timeStore'
  import {
    NO_WEATHER,
    forcedPrecip,
    weather,
    weatherSectorsReady,
    type LocalWeather,
  } from '../stores/weatherStore'
  import {
    gameMinutesAt,
    precipAt,
    sampleLocalWeather,
  } from '../utils/weatherSample'
  import {
    debugVisible,
    cameraRotationEnabled,
    playerDebugInfo,
    mapEditorMode,
    teleportLoading,
    debugSpeedMode,
    refractionEnabled,
    reflectionEnabled,
    housingEditorMode,
  } from '../stores/debugStore'
  import {
    editorPanOffset,
    editorHeightManager,
    editorSplatManager,
    editorGrassDataManager,
    editorTreeDataManager,
    editorZoneManager,
    terrainForceRebuild,
    currentObjectData,
  } from '../stores/editorStore'
  import { ZoneManager } from '../managers/zoneManager'
  import { initFpsCounting, tickFps, tickRenderFps } from './FPSCounter.svelte'
  import { tickWavePhase } from './WavePhaseDebug.svelte'
  import {
    eclipseState,
    setGameDate,
    setGameHour,
    setSkyRain,
  } from './GameTimeWidget.svelte'
  import {
    DEFAULT_CAMERA_OFFSET,
    INITIAL_DISTANCE,
    ISO_POLAR_ANGLE,
    cameraOffsetAtYaw,
    ORTHOGRAPHIC_DEFAULT_ZOOM,
    ORTHOGRAPHIC_FRUSTUM_HEIGHT,
    ORTHOGRAPHIC_MIN_ZOOM,
    ORTHOGRAPHIC_MAX_ZOOM,
    calculateCameraOffset as getCameraOffsetFromScene,
    resetCameraRotation as resetCameraRotationToDefault,
    resetCameraToInitialState as resetCameraToDefaultState,
    updateCameraWithOffset as applyCameraOffset,
    updateOrthographicFrustum,
  } from './game-scene/camera-utils'
  import { applyCameraKick } from '../effects/camera-kick'
  import {
    type TerrainTile,
    terrainRetainTiles,
  } from './game-scene/terrain-utils'
  import { tileKey } from '../managers/terrain-height-types'
  import { createLoopProfiler } from './game-scene/loop-profiler'
  import { createRenderProfiler } from './game-scene/render-profiler'
  import { installSceneMatrixReuse } from './game-scene/scene-matrix-reuse'
  import {
    installAsyncPipelines,
    type AsyncPipelines,
  } from './game-scene/async-pipelines'
  import {
    setupCsmShadow,
    applyGraphicsPreset,
    sunShadowNormalBias,
  } from './game-scene/renderer-quality'
  import {
    runRenderPasses,
    recordRenderProfilerStats,
  } from './game-scene/render-passes'
  import { createSceneLightingController } from './game-scene/scene-lighting'
  import { TerrainHeightManager } from '../managers/terrainHeightManager'
  import { TerrainSplatManager } from '../managers/terrainSplatManager'
  import { TerrainGrassDataManager } from '../managers/terrainGrassDataManager'
  import { TerrainTreeDataManager } from '../managers/terrainTreeDataManager'
  import { WaterFieldManager } from '../managers/waterFieldManager'
  import { createCalendarSystem } from './game-scene/calendar-system'
  import { createTerrainTileManager } from './game-scene/terrain-tile-manager'
  import { registerDebugConsole } from './game-scene/debug-console'
  import { initScene, initWaterEffects } from './game-scene/scene-init'
  import { createVisibilitySuspend } from './game-scene/visibility-suspend'
  import { createMultiPassRenderer } from './game-scene/multi-pass-rendering'
  import { OFFSCREEN_Y } from '../utils/house-geo-utils'
  import {
    graphicsQuality,
    getEffectivePreset,
  } from '../stores/graphicsSettings'

  interface Props {
    serverUrl: string
    onCurrentPlayerDyingFinished?: () => void
    isCurrentPlayerLoading?: boolean
    isSceneCompiling?: boolean
  }

  let {
    serverUrl,
    onCurrentPlayerDyingFinished,
    isCurrentPlayerLoading = $bindable(false),
    isSceneCompiling = $bindable(true),
  }: Props = $props()

  let currentPlayer = $state<LocalPlayer | null>(null)
  let otherPlayers = $state<Map<number, RemotePlayer>>(new Map())
  let chatBubbles = $state<Map<number, ChatBubble>>(new Map())
  let camera = $state<THREE.OrthographicCamera | undefined>(undefined)
  let directionalLight = $state<THREE.DirectionalLight | undefined>(undefined)
  let ambientLight = $state<THREE.AmbientLight | undefined>(undefined)
  let placeholderShadowLight = $state<THREE.PointLight | undefined>(undefined)
  let terrainMeshes = $state<(THREE.Mesh | undefined)[]>([])
  let terrainGroup = $state<THREE.Group | undefined>(undefined)
  let syncTileMeshes = $state<() => void>(() => {})
  let terrainGeometry = $state<THREE.BufferGeometry | null>(null)
  let terrainLayerRef = $state<GameSceneTerrainLayer | undefined>(undefined)
  const rainPuddleUniforms = createRainPuddleUniforms()
  let puddlesVisible = true
  const snowCoverTracker = new SnowCoverTracker()
  const roadSnowPainter = new RoadSnowPainter()
  let pinnedSnowCover: number | null = null
  let pinnedWinterDay: number | null = null
  let terrainTiles = $state<TerrainTile[]>([])
  let terrainCenterChunk = $state({ x: 0, z: 0 })
  const terrainHeightManager = new TerrainHeightManager()
  const terrainSplatManager = new TerrainSplatManager()
  const terrainGrassDataManager = new TerrainGrassDataManager(
    terrainHeightManager
  )
  const terrainTreeDataManager = new TerrainTreeDataManager(
    terrainHeightManager
  )
  const waterFieldManager = new WaterFieldManager()
  const waterSurfaceAt = (x: number, z: number) =>
    waterFieldManager.surfaceAt(x, z)
  const hasWaterSurfaceData = (x: number, z: number) =>
    waterFieldManager.hasSurfaceData(x, z)
  monsterManager.heightManager = terrainHeightManager
  remotePlayerManager.heightManager = terrainHeightManager
  remotePlayerManager.waterSurfaceAt = waterSurfaceAt
  remotePlayerManager.hasWaterSurfaceData = hasWaterSurfaceData
  editorHeightManager.set(terrainHeightManager)
  editorSplatManager.set(terrainSplatManager)
  editorZoneManager.set(new ZoneManager())
  editorGrassDataManager.set(terrainGrassDataManager)
  editorTreeDataManager.set(terrainTreeDataManager)
  let waterNormalMap = $state<THREE.Texture | null>(null)
  let waterFoamMap = $state<THREE.Texture | null>(null)
  let waterCausticsMap = $state<THREE.Texture | null>(null)
  let waterTime = $state(0)
  let waterSunDir = $state<THREE.Vector3 | null>(null)
  let waterSunColor = $state<THREE.Color | null>(null)
  let waterCamDir = $state<THREE.Vector3 | null>(null)
  let waterMoonBrightness = $state(0)
  let waterTorchLight = $state<THREE.PointLight | null>(null)
  const groundReflection = new GroundReflection()
  let waterGroup = $state<THREE.Group | undefined>(undefined)
  let waterLayerRef = $state<GameSceneWaterFieldLayer | undefined>(undefined)
  let riverRocksRef = $state<GameSceneRiverRocksLayer | undefined>(undefined)
  let shoreSprayRef = $state<GameSceneShoreSprayLayer | undefined>(undefined)
  let footprintsRef = $state<GameSceneFootprintsLayer | undefined>(undefined)

  preloadFootstepSounds()
  const footsteps = new FootstepSounds(walkSurfaceAt, playFootstepSound)

  function* nearbyWalkers(): Generator<[number, Walker]> {
    const self = currentPlayer?.position
    if (!self) return
    for (const [id, pose] of remotePlayerManager.players) {
      const { x, z } = pose.position
      if (
        Math.abs(shortestWrappedDeltaX(self.x, x)) >=
          FOOTSTEP_HEARING_RANGE_M ||
        Math.abs(z - self.z) >= FOOTSTEP_HEARING_RANGE_M
      ) {
        continue
      }
      const walking =
        pose.state === 'moving' && !isMounted(otherPlayers.get(id))
      yield [id, { ...pose.position, walking, mode: pose.movementMode }]
    }
  }
  let grassLayerRef = $state<GameSceneGrassLayer | undefined>(undefined)
  let treeLayerRef = $state<GameSceneTreeLayer | undefined>(undefined)
  let windParticlesRef = $state<GameSceneWindParticles | undefined>(undefined)
  let rainLayerRef = $state<GameSceneRainLayer | undefined>(undefined)
  let snowLayerRef = $state<GameSceneSnowLayer | undefined>(undefined)
  let housingLayerRef = $state<GameSceneHousingLayer | undefined>(undefined)
  let dungeonLayerRef = $state<GameSceneDungeonLayer | undefined>(undefined)
  let groundItemsLayerRef = $state<GameSceneGroundItemsLayer | undefined>(
    undefined
  )
  let campfiresLayerRef = $state<GameSceneCampfiresLayer | undefined>(undefined)
  let tipHatsLayerRef = $state<GameSceneTipHatsLayer | undefined>(undefined)
  let stallsLayerRef = $state<GameSceneStallsLayer | undefined>(undefined)
  let mealsLayerRef = $state<GameSceneMealsLayer | undefined>(undefined)
  let objectOverlayRef = $state<ObjectOverlay | undefined>(undefined)
  const outdoorTorches: THREE.Vector3[] = []
  function surfaceTorchPositions(rangeSq: number) {
    outdoorTorches.length = 0
    const braziers = dungeonLayerRef?.getEntranceBrazierPositions()
    if (braziers?.length) outdoorTorches.push(...braziers)
    const here = currentPlayer?.position
    const torches = objectOverlayRef?.getTorchPositions()
    if (here && torches) {
      for (const torch of torches) {
        const dx = torch.x - here.x
        const dz = torch.z - here.z
        if (dx * dx + dz * dz <= rangeSq) outdoorTorches.push(torch)
      }
    }
    return outdoorTorches
  }

  let estateFurnitureRef = $state<GameSceneEstateChestsLayer | undefined>(
    undefined
  )
  let hoverNameLabelRef = $state<HoverNameLabel | undefined>(undefined)
  let signpostBubblePos = $derived(
    $hoveredSignpost
      ? new THREE.Vector3(
          $hoveredSignpost.position.x,
          $hoveredSignpost.position.y,
          $hoveredSignpost.position.z
        )
      : new THREE.Vector3()
  )
  let entityClipGroup = $state<ClippingGroup | undefined>(undefined)
  /** ClippingGroup instance with Y=0 clip plane, starts disabled. */
  const entityClipGroupObj = (() => {
    const g = new ClippingGroup()
    g.clippingPlanes = [new THREE.Plane(new THREE.Vector3(0, 1, 0), 0)]
    g.enabled = false
    return g
  })()
  const waterSunDirTmp = new THREE.Vector3()
  const waterCamDirTmp = new THREE.Vector3()
  let refractionManager:
    | import('../managers/refractionRenderManager').RefractionRenderManager
    | null = null
  let refractionTexture = $state<THREE.Texture | null>(null)
  let reflectionManager:
    | import('../managers/reflectionRenderManager').ReflectionRenderManager
    | null = null
  let reflectionTexture = $state<THREE.Texture | null>(null)
  let cameraInitialized = $state(false)
  let playerAttackDuration = $state(1.533) // Default from slash1 animation (data/animation_durations.json)

  const multiPassRenderer = createMultiPassRenderer()
  const graphicsPreset = $derived(getEffectivePreset($graphicsQuality))

  // Driven by the fixed simulation step below, so renders line up one-to-one
  // with the frames that produced them instead of running on a second clock.
  const renderCadence = $derived(
    createRenderCadence(graphicsPreset.maxRenderFps)
  )

  // Track whether all initial data is loaded (terrain + splat + grass assets).
  // The loading dialog stays until frames render smoothly (pipeline compilation
  // done by Threlte's render loop under the dialog overlay).
  let initialDataReadyAt = 0 // 0 = not yet ready
  let smoothFrameCount = 0
  const SMOOTH_FRAME_THRESHOLD = 3 // consecutive smooth frames to consider ready
  const SMOOTH_FRAME_TIME_MS = 100 // frame must be under this to count
  // Failsafe: machines that never render under 100ms (e.g. software WebGL
  // fallback) would otherwise keep the loading dialog up forever.
  const SMOOTH_FRAME_TIMEOUT_MS = 10000

  // Camera follow system
  let cameraTarget = $state<[number, number, number]>([0, 0, 0])

  const {
    size,
    dom,
    renderer: _renderer,
    scene,
    invalidate,
    renderStage,
    autoRenderTask,
  } = useThrelte()
  // Cast renderer — Threlte types it as WebGLRenderer but we use WebGPURenderer via createRenderer
  const renderer = _renderer as unknown as WebGPURenderer

  useTask(
    () => {
      tickRenderFps()
      if (camera) damageTextPool.renderDamage(dom, camera, size.current)
    },
    { stage: renderStage, after: autoRenderTask, autoInvalidate: false }
  )
  let viewportSize = $state({ width: 1, height: 1 })

  const CAMERA_OFFSET = import.meta.hot?.data?.cameraOffset ?? {
    ...DEFAULT_CAMERA_OFFSET,
  }
  let _hmrCameraZoom: number | null = import.meta.hot?.data?.cameraZoom ?? null
  let _hmrCameraInitialized: boolean =
    import.meta.hot?.data?.cameraInitialized ?? false

  if (import.meta.hot) {
    import.meta.hot.dispose((data) => {
      data.cameraOffset = { ...CAMERA_OFFSET }
      data.cameraInitialized = cameraInitialized
      data.cameraZoom = camera?.zoom ?? null
    })
  }

  // Initialize camera as soon as both camera ref and currentPlayer are available
  $effect(() => {
    if (!cameraInitialized && camera && currentPlayer) {
      resetCameraToInitialState()
      cameraInitialized = true
    }
  })

  // Once pipeline compilation is done, freeze the placeholder point light's
  // shadow. It is positioned offscreen with intensity 0, so its shadow map
  // never needs to update — but three.js WebGPU still runs all 6 cube-face
  // shadow render passes every frame unless shadow.autoUpdate is disabled.
  $effect(() => {
    if (isSceneCompiling) return
    const light = placeholderShadowLight
    if (!light) return
    light.shadow.autoUpdate = false
    light.shadow.needsUpdate = false
  })

  // Reset camera rotation to default angle when debug mode is turned off or rotation is disabled
  let prevDebugVisible = $state(false)
  let prevRotationEnabled = $state(false)
  $effect(() => {
    const currentDebug = $debugVisible
    const currentRotation = $cameraRotationEnabled

    // Reset if debug mode was turned off OR rotation was just disabled
    if (
      (prevDebugVisible && !currentDebug) ||
      (prevRotationEnabled && !currentRotation)
    ) {
      resetCameraRotation(true)
    }

    prevDebugVisible = currentDebug
    prevRotationEnabled = currentRotation
  })

  function resetCameraRotation(keepYaw = false) {
    if (!currentPlayer || !camera) return
    cameraTarget = resetCameraRotationToDefault(
      camera,
      currentPlayer.position,
      keepYaw ? get(cameraYaw) : undefined
    )
  }

  let prevInstrumentVisible = $state(false)
  $effect(() => {
    const visible = $instrumentPanelVisible
    if (visible && !prevInstrumentVisible) resetCameraToInitialState()
    prevInstrumentVisible = visible
  })

  // Reset camera and pan offset when entering/leaving map editor mode
  let prevMapEditorMode = $state(false)
  $effect(() => {
    const current = $mapEditorMode
    if (prevMapEditorMode !== current) {
      // Clear pan offset first so resetCameraRotation computes the correct distance
      editorPanOffset.set({ x: 0, z: 0 })
      resetCameraRotation()
    }
    prevMapEditorMode = current
  })

  $effect(() => {
    updateOrthographicFrustum(camera, viewportSize)
  })

  const sceneLighting = createSceneLightingController()

  // Underground render mode: hide the overworld while in a dungeon.
  // Visibility toggle only — never unmount (avoids pipeline recompiles).
  $effect(() => {
    const underground = $isUnderground
    if (terrainGroup) terrainGroup.visible = !underground
    if (waterGroup) waterGroup.visible = !underground
    const grassGroup = grassLayerRef?.getGroup()
    if (grassGroup) grassGroup.visible = !underground
    const treeGroup = treeLayerRef?.getGroup()
    if (treeGroup) treeGroup.visible = !underground
    const housingGroup = housingLayerRef?.getGroup()
    if (housingGroup) housingGroup.visible = !underground
    objectOverlayRef?.setVisible(!underground)
    const windGroup = windParticlesRef?.getGroup?.()
    if (windGroup) windGroup.visible = !underground
    const rainGroup = rainLayerRef?.getGroup()
    if (rainGroup) rainGroup.visible = !underground
    const snowGroup = snowLayerRef?.getGroup()
    if (snowGroup) snowGroup.visible = !underground
    const riverRocksGroup = riverRocksRef?.getGroup?.()
    if (riverRocksGroup) riverRocksGroup.visible = !underground
    const shoreSprayGroup = shoreSprayRef?.getGroup?.()
    if (shoreSprayGroup) shoreSprayGroup.visible = !underground
    const footprintsGroup = footprintsRef?.getGroup?.()
    if (footprintsGroup) footprintsGroup.visible = !underground
    if (underground) {
      // Housing detection is skipped underground.
      playerInsideHouseId.set(null)
    }
  })

  let csmInitialized = false
  $effect(() => {
    if (
      !directionalLight ||
      !graphicsPreset.enableDirectionalShadows ||
      csmInitialized
    )
      return
    setupCsmShadow(directionalLight)
    csmInitialized = true
  })

  let sceneMounted = $state(false)

  $effect(() => {
    applyGraphicsPreset(renderer, graphicsPreset, directionalLight)
  })

  $effect(() => {
    if (
      !sceneMounted ||
      !graphicsPreset.enableWaterLayer ||
      !graphicsPreset.enableWaterEffects ||
      refractionManager ||
      reflectionManager
    )
      return
    const { width, height } = untrack(() => viewportSize)
    const fx = initWaterEffects(
      renderer,
      scene,
      width,
      height,
      graphicsPreset.waterRtDivisor
    )
    refractionManager = fx.refractionManager
    refractionTexture = fx.refractionTexture
    reflectionManager = fx.reflectionManager
    reflectionTexture = fx.reflectionTexture
  })

  const streaming = $derived(!isSceneCompiling && !$teleportLoading)
  let deferBuilds = false
  $effect(() => {
    deferBuilds = streaming
    if (streaming) return beginModelStreaming()
  })
  deferShaderBuilds(renderer, () => deferBuilds)

  const calendarSystem = createCalendarSystem({
    onDateChanged: setGameDate,
  })

  let latestServerGameTime:
    | import('../stores/timeStore').ServerGameTime
    | null = null
  let latestSunTimeScale = 1

  // Game loop
  let gameLoopId = $state<number | null>(null)
  let lastFrameTime = $state(0)
  const MAX_CATCH_UP_STEPS = 5

  let loopProfileEnabled = false
  const loopProfiler = createLoopProfiler(() => loopProfileEnabled)

  const renderProfiler = createRenderProfiler(() => loopProfileEnabled)
  let asyncPipelines: AsyncPipelines | null = null

  // Player state from PlayerControl
  let currentPlayerState = $state<PlayerState>({
    state: 'idle',
    speed: 0,
    rotation: 0,
    position: { x: 0, y: 0, z: 0 },
  })

  // References to PlayerModel components
  let currentPlayerModel = $state<PlayerModel | null>(null)

  // Preload each arrow model; ArrowFlight clones it per shot.
  const arrowModels = new SvelteMap<string, THREE.Group>()
  for (const def of Object.values(itemDefs)) {
    if (def.category !== 'ammo' || !def.ammoKind || !def.worldModel) continue
    const id = def.id
    loadGLB(getObjectModelPath(def.worldModel)).then((gltf) => {
      arrowModels.set(id, gltf.scene as THREE.Group)
    })
  }

  /** Launch from the bow at release time; skip unavailable models or targets. */
  function launchRequestedArrows() {
    for (const request of takeArrowRequests()) {
      const isLocal = request.playerId === currentPlayer?.id
      const index = [...otherPlayers.keys()].indexOf(request.playerId)
      const bow = isLocal
        ? (currentPlayerModel?.getBowWorld() ?? null)
        : (otherPlayerModels[index]?.getBowWorld() ?? null)
      const monster = monsterManager.monsters.get(request.monsterId)
      if (!bow || !monster) continue
      launchArrow(request.playerId, {
        monsterId: request.monsterId,
        hit: request.hit,
        from: { x: bow.x, y: bow.y, z: bow.z },
        to: aimPointFor(monster),
        flightMs: request.flightMs,
        launchedAt: performance.now(),
        ammoItemDefId: request.ammoItemDefId,
      })
    }
  }

  /** Chest height on the monster, from the same per-monster scale the damage
   *  number is placed with. */
  function aimPointFor(monster: {
    position: { x: number; y: number; z: number }
    scale?: number
  }) {
    return {
      x: monster.position.x,
      y: monster.position.y + 1.0 * (monster.scale ?? 1),
      z: monster.position.z,
    }
  }
  let otherPlayerModels = $state<(PlayerModel | undefined)[]>([])

  // Reference to PlayerControl and PlayersLayer components
  let playerControl = $state<PlayerControl>()
  let playersLayer = $state<GameScenePlayersLayer>()
  let pendingPlayerControlEvents: PlayerControlEvent[] = []

  function enqueuePlayerControlEvent(event: PlayerControlEvent) {
    pendingPlayerControlEvents.push(event)
  }

  // Handle player state changes from PlayerControl
  function handlePlayerStateChange(newState: PlayerState) {
    currentPlayerState = newState
  }

  const tileManager = createTerrainTileManager(
    {
      getTiles: () => terrainTiles,
      setTiles: (tiles) => {
        terrainTiles = tiles
      },
      getCenterChunk: () => terrainCenterChunk,
      setCenterChunk: (chunk) => {
        terrainCenterChunk = chunk
      },
    },
    terrainHeightManager
  )

  // Force terrain rebuild when requested (e.g. after region delete/generate)
  let lastRebuildVersion = 0
  $effect(() => {
    const v = $terrainForceRebuild
    if (v > lastRebuildVersion) {
      lastRebuildVersion = v
      tileManager.resetForForceRebuild()
      terrainTreeDataManager.invalidateAll()
    }
  })

  // Without this, data for every tile ever visited stays cached.
  $effect(() => {
    const { x, z } = terrainCenterChunk
    if ($mapEditorMode || $housingEditorMode) return
    // eslint-disable-next-line svelte/prefer-svelte-reactivity
    const keep = new Set(terrainSnapshotKeys())
    for (const t of terrainRetainTiles(x, z)) keep.add(tileKey(t.x, t.z))
    terrainHeightManager.evictExcept(keep)
    terrainSplatManager.evictExcept(keep)
    terrainGrassDataManager.evictExcept(keep)
    terrainTreeDataManager.evictExcept(keep)
  })

  onDestroy(
    gameStore.subscribe((state) => {
      currentPlayer = state.currentPlayer
      otherPlayers = state.otherPlayers
      chatBubbles = state.chatBubbles
    })
  )

  const vegetationView = new THREE.Frustum()
  const viewProjection = new THREE.Matrix4()

  let monsterModels = $state<(Monster | undefined)[]>([])

  // Main game loop with 60fps throttling
  function gameLoop(currentTime: number) {
    tickFps(currentTime)

    const rawDeltaTime = currentTime - lastFrameTime
    const unclampedSteps = simulationSteps(rawDeltaTime)
    if (unclampedSteps > 0) {
      const tabHidden = typeof document !== 'undefined' && document.hidden
      asyncPipelines?.beginFrame()
      const stepCount = Math.min(unclampedSteps, MAX_CATCH_UP_STEPS)
      const fixedDeltaTime = FRAME_TIME_MS * stepCount

      const frameWorkStart = performance.now()
      loopProfiler.onFrame(frameWorkStart, FRAME_TIME_MS)

      const realDeltaSeconds = fixedDeltaTime / 1000

      // Apply time scale for slow motion debugging
      const deltaTime = fixedDeltaTime * $timeScale
      const sunDeltaSeconds = realDeltaSeconds * $sunTimeScale
      calendarSystem.advance(sunDeltaSeconds)
      const serverHour = calendarSystem.getGameHour()
      const displayHour = serverHour + $sunDebugOffset
      setGameHour(displayHour, serverHour)

      // Calculate camera offset before player movement
      const cameraOffsetStart = performance.now()
      let cameraOffset = calculateCameraOffset()
      loopProfiler.record('cameraOffset', performance.now() - cameraOffsetStart)

      // Update remote player interpolation
      const remoteInterpolationStart = performance.now()
      remotePlayerManager.update(deltaTime)
      loopProfiler.record(
        'remoteInterpolation',
        performance.now() - remoteInterpolationStart
      )

      // Movement runs in map/housing editor so right-click-to-move works.
      const playerControlStart = performance.now()
      if (playerControl) {
        const events = pendingPlayerControlEvents
        pendingPlayerControlEvents = []
        playerControl.updatePlayerControl(deltaTime, {
          editorMode: $mapEditorMode || $housingEditorMode,
          events,
        })
      }
      tileManager.updateFromPlayerPosition(currentPlayer?.position ?? null)
      if (
        terrainTiles.length < graphicsPreset.terrainQueueDrainTilesBeforeStagger
      ) {
        tileManager.drainQueue()
      }
      drainTileWork(graphicsPreset.terrainTileWorkPerFrame)
      syncTileMeshes()
      // Finalize teleport once the landing tile's heightmap is loaded.
      // Underground the dungeon owns Y — never snap to terrain height.
      if (
        $teleportLoading &&
        currentPlayer &&
        terrainHeightManager.hasHeightData(
          currentPlayer.position.x,
          currentPlayer.position.z
        )
      ) {
        if (!$isUnderground) {
          currentPlayer.position.y =
            terrainHeightManager.getHeightAtWorldPosition(
              currentPlayer.position.x,
              currentPlayer.position.z
            )
        }
        teleportLoading.set(false)
        cameraOffset = resetCameraToInitialState()
      }
      loopProfiler.record(
        'playerControl',
        performance.now() - playerControlStart
      )

      // One wind reading per frame, shared by the cape, wind particles and rain.
      const windState = grassLayerRef?.getWindState() ?? null

      // Update player model animations (the cape steps inside `update`).
      const dt = deltaTime / 1000
      const currentPlayerAnimationStart = performance.now()
      currentPlayerModel?.update(dt, windState)
      loopProfiler.record(
        'currentPlayerAnimation',
        performance.now() - currentPlayerAnimationStart
      )

      launchRequestedArrows()

      // Update other player model animations
      const otherPlayerAnimationStart = performance.now()
      for (const playerModel of otherPlayerModels) {
        playerModel?.update(dt, windState)
      }
      playersLayer?.updateNearbyModels()
      loopProfiler.record(
        'otherPlayerAnimation',
        performance.now() - otherPlayerAnimationStart
      )

      // Keep the prop hover name label a steady on-screen size
      hoverNameLabelRef?.update()

      // Update unified torch light flickering (single shadow-casting light)
      playersLayer?.updateUnifiedTorchFlicker(deltaTime / 1000)
      // Capture torch ref once for the river shader. The PointLight mutates
      // its own position/intensity in place each frame, so a single stable
      // reference is enough — the shader reads .position / .intensity at
      // uniform-write time.
      if (!waterTorchLight) {
        const tl = playersLayer?.getUnifiedTorchLight()
        if (tl) waterTorchLight = tl
      }

      if (
        !tabHidden &&
        graphicsPreset.enableGroundReflection &&
        currentPlayer &&
        camera
      )
        groundReflection.update(
          renderer,
          scene,
          camera,
          currentPlayer.position,
          $isUnderground
        )

      // Update monster animations
      const monsterAnimationStart = performance.now()
      for (const monsterModel of monsterModels) {
        if (monsterModel) {
          monsterModel.update(deltaTime / 1000, camera) // Convert ms to seconds for THREE.AnimationMixer
        }
      }
      loopProfiler.record(
        'monsterAnimation',
        performance.now() - monsterAnimationStart
      )

      // Update monster spawning logic
      const monsterLogicStart = performance.now()
      if (currentPlayer) {
        monsterManager.update(deltaTime)
        playerDebugInfo.set({
          position: {
            x: currentPlayer.position.x,
            y: currentPlayer.position.y,
            z: currentPlayer.position.z,
          },
          rotation: currentPlayerState.rotation,
        })
      } else {
        playerDebugInfo.set(null)
      }
      loopProfiler.record('monsterLogic', performance.now() - monsterLogicStart)

      // Update housing (player-inside detection + front wall toggling).
      // Skipped underground so house-floor detection can't fight the
      // dungeon height provider.
      if (!$isUnderground) {
        const housingStart = performance.now()
        housingLayerRef?.update(deltaTime)
        loopProfiler.record('housingUpdate', performance.now() - housingStart)
      }

      // Dungeon stair-shaft floor transitions
      if (currentPlayer) {
        dungeonLayerRef?.update(
          currentPlayer.position.x,
          currentPlayer.position.y,
          currentPlayer.position.z,
          deltaTime
        )
      }
      if (camera) updatePropTexts(deltaTime / 1000, camera)

      // Advance the ground items' shared animation clock
      groundItemsLayerRef?.update()

      const calDate = calendarSystem.getDate()
      const localWeather = sampleLocalWeatherNow(calDate)

      const weatherNow = $weather
      const gameMinutes = gameMinutesAt(calDate, calendarSystem.getGameHour())
      setFoliageDay(pinnedWinterDay ?? winterDay(gameMinutes))
      treeLayerRef?.setLeavesShown(leavesLeft())
      {
        const rainStart = performance.now()
        const rain = localWeather.rain
        const indoor = $playerInsideHouseId !== null
        rainLayerRef?.update(deltaTime, camera, indoor ? 0 : rain, windState)
        snowLayerRef?.update(
          deltaTime,
          camera,
          indoor ? 0 : localWeather.snow,
          windState
        )
        updateRainAmbience(rain, indoor, deltaTime / 1000)
        setRainIntensity(rain)
        setSkyRain(localWeather.precip)
        loopProfiler.record('rain', performance.now() - rainStart)
      }

      {
        const snowStart = performance.now()
        const cover = snowCoverTracker.update(
          realDeltaSeconds,
          () =>
            weatherNow && $weatherSectorsReady && currentPlayer
              ? weather_snow_cover_at(
                  weatherNow.seed,
                  weatherNow.bias,
                  gameMinutes,
                  currentPlayer.position.x,
                  currentPlayer.position.z
                )
              : null,
          weatherNow ? (forcedPrecip(weatherNow)?.snow ?? null) : null,
          weatherNow?.snowLaid ?? false
        )
        snowCover.value = $isUnderground ? 0 : (pinnedSnowCover ?? cover)
        if (currentPlayer) {
          roadSnowPainter.update(
            realDeltaSeconds,
            currentPlayer.position.x,
            currentPlayer.position.z,
            gameMinutes
          )
        }
        loopProfiler.record('snow', performance.now() - snowStart)
      }

      if (graphicsPreset.enableRainPuddles) {
        const puddleStart = performance.now()
        if (
          weatherNow &&
          ($weatherSectorsReady || weatherNow.rainOverride !== null)
        )
          terrainLayerRef?.updateRainPuddles(
            realDeltaSeconds,
            (x, z, secondsAgo) =>
              precipAt(
                weatherNow,
                gameMinutes - (secondsAgo * 1440) / SUN_DAY_DURATION_SECONDS,
                x,
                z
              ).rain,
            weatherNow.rainOverride === null
          )
        loopProfiler.record('puddles', performance.now() - puddleStart)
      } else {
        terrainLayerRef?.pauseRainPuddles(realDeltaSeconds)
      }

      // Update river-rock spray particles + wake scroll
      riverRocksRef?.update(deltaTime, camera)

      // Update campfire flames
      campfiresLayerRef?.update(deltaTime, camera)
      objectOverlayRef?.update(deltaTime, camera)

      // Age footprints and stamp new trails.
      footprintsRef?.update(deltaTime, snowCover.value)
      footsteps.update(
        deltaTime / 1000,
        currentPlayer
          ? {
              ...currentPlayer.position,
              walking:
                currentPlayerState.state === 'moving' &&
                !isMounted(currentPlayer),
              mode: currentPlayerState.movementMode,
            }
          : null,
        nearbyWalkers()
      )

      // Update camera with preserved offset
      const cameraUpdateStart = performance.now()
      updateCameraWithOffset(cameraOffset)
      if (camera)
        setCameraView(
          camera.position.x - cameraTarget[0],
          camera.position.y - cameraTarget[1],
          camera.position.z - cameraTarget[2]
        )
      if (camera && currentPlayer)
        applyCameraKick(
          camera,
          currentPlayer.position,
          viewportSize.width,
          viewportSize.height
        )
      loopProfiler.record('cameraUpdate', performance.now() - cameraUpdateStart)

      // Compute sun snapshot once per frame (reused by lighting + water)
      const sunSnapshot = computeSunLightSnapshot(displayHour, calDate)

      // Update directional light to follow player
      const lightUpdateStart = performance.now()
      updateLightPosition(sunSnapshot, calDate, localWeather)
      loopProfiler.record('lightUpdate', performance.now() - lightUpdateStart)

      if (camera && (treeLayerRef || grassLayerRef)) {
        camera.updateMatrixWorld()
        viewProjection.multiplyMatrices(
          camera.projectionMatrix,
          camera.matrixWorldInverse
        )
        vegetationView.setFromProjectionMatrix(
          viewProjection,
          camera.coordinateSystem
        )
        treeLayerRef?.update(vegetationView, directionalLight)
        if (!tabHidden && grassLayerRef) {
          const grassStart = performance.now()
          grassLayerRef.update(deltaTime, renderer, vegetationView)
          loopProfiler.record('grassUpdate', performance.now() - grassStart)
        }
      }

      // Update wind-blown particles (only when grass is visible nearby)
      {
        const windStart = performance.now()
        // Petals and seeds stop spawning under rain; the live ones age out.
        const grassCount =
          localWeather.precip > 0.2
            ? 0
            : (grassLayerRef?.getPlayerChunkGrassCount() ?? 0)
        if (windState)
          windParticlesRef?.update(
            deltaTime,
            camera,
            windState,
            grassCount,
            getWindLeafShare()
          )
        loopProfiler.record('windParticles', performance.now() - windStart)
      }

      // Update water uniforms — always use real sun direction (not moon)
      waterTime += realDeltaSeconds
      tickWavePhase(waterTime)
      // Shore-spray pulses ride the same swell clock as the water shader.
      shoreSprayRef?.update(deltaTime, camera, waterTime)
      waterSunDirTmp.set(
        sunSnapshot.direction.x,
        sunSnapshot.direction.y,
        sunSnapshot.direction.z
      )
      waterSunDir = waterSunDirTmp.clone()
      if (directionalLight) {
        waterSunColor = directionalLight.color.clone()
        // Moon brightness: use directional light intensity when sun is below horizon
        waterMoonBrightness =
          waterSunDirTmp.y <= 0 ? directionalLight.intensity : 0
      }
      if (camera) {
        camera.getWorldDirection(waterCamDirTmp)
        waterCamDir = waterCamDirTmp.clone()
      }
      rainPuddleUniforms.enabled.value =
        graphicsPreset.enableRainPuddles && !$isUnderground && puddlesVisible
          ? 1
          : 0
      if (
        rainPuddleUniforms.enabled.value &&
        graphicsPreset.enablePuddleRipples
      ) {
        updateRainPuddleLighting(
          rainPuddleUniforms,
          currentTime / 1000,
          waterSunDirTmp,
          waterCamDirTmp
        )
      } else {
        rainPuddleUniforms.rippleStrength.value = 0
      }

      if (!tabHidden) {
        runRenderPasses({
          renderer,
          camera,
          multiPassRenderer,
          refractionManager,
          reflectionManager,
          refractionEnabled: $refractionEnabled && !$isUnderground,
          reflectionEnabled: $reflectionEnabled && !$isUnderground,
          hasWater: waterLayerRef?.hasActiveWater() ?? false,
          waterGroup,
          terrainGroup,
          terrainMeshes,
          entityClipGroup,
          waterLayerRef,
          riverRocksRef,
          shoreSprayRef,
          grassLayerRef,
          treeLayerRef,
          windParticlesRef,
          rainLayerRef,
          snowLayerRef,
          housingLayerRef,
          objectOverlayRef,
          currentPlayerModel,
          otherPlayerModels,
          monsterModels,
          renderProfiler,
          loopProfiler,
        })
      }

      loopProfiler.record('frameWork', performance.now() - frameWorkStart)

      // Request the main scene render now that this frame's state and water
      // render targets are current. The canvas is in manual mode, so this is
      // the only thing that draws it during gameplay.
      if (!tabHidden && renderCadence.shouldRender(fixedDeltaTime)) invalidate()

      // `main` captures Threlte's automatic main scene render on its own rAF;
      // 'refraction'/'reflection'/'wetness' come from passes tagged via withTag.
      recordRenderProfilerStats(renderProfiler, loopProfiler)
      renderProfiler.resetFrame()

      // Detect when pipeline compilation is done: once data is ready,
      // wait for a few consecutive smooth frames before hiding the loading dialog.
      if (!tabHidden && isSceneCompiling && initialDataReadyAt > 0) {
        // Objects whose pipelines are still compiling aren't drawn yet.
        if (
          rawDeltaTime < SMOOTH_FRAME_TIME_MS &&
          asyncPipelines?.pendingCount() === 0
        ) {
          smoothFrameCount++
        } else {
          smoothFrameCount = 0
        }
        if (
          smoothFrameCount >= SMOOTH_FRAME_THRESHOLD ||
          currentTime - initialDataReadyAt > SMOOTH_FRAME_TIMEOUT_MS
        ) {
          isSceneCompiling = false
          networkManager.sendWorldReady()
        }
      }

      if (unclampedSteps > MAX_CATCH_UP_STEPS) {
        // Drop excessive backlog after long stalls (tab switch, debugger pause, etc.).
        lastFrameTime = currentTime - FRAME_TIME_MS
      } else {
        lastFrameTime += fixedDeltaTime
      }
    }

    loopProfiler.flush(currentTime)

    // Always continue the loop
    gameLoopId = requestAnimationFrame(gameLoop)
  }

  // From the last aim point, not the player: a player moved outside this loop
  // (a rejoin, a watched character switch) must not tilt the view.
  function calculateCameraOffset() {
    const [x, y, z] = cameraTarget
    const offset = getCameraOffsetFromScene(
      camera,
      currentPlayer && cameraInitialized ? { x, y, z } : null,
      CAMERA_OFFSET
    )
    if (camera) {
      // Update camera "zoom metric" for debug UI.
      cameraDistance.set(camera.zoom)
    }
    return offset
  }

  function updateCameraWithOffset(offset: { x: number; y: number; z: number }) {
    if (!currentPlayer || !camera) return

    if ($mapEditorMode || $housingEditorMode) {
      // Apply editor pan offset so middle-mouse drag moves the viewport
      const pan = $editorPanOffset
      const panPos = {
        x: currentPlayer.position.x + pan.x,
        y: currentPlayer.position.y,
        z: currentPlayer.position.z + pan.z,
      }
      // Editors pin CAMERA_OFFSET (the pan would feed back into the computed
      // offset) unless CAM ROT owns the orbit; then only the target follows.
      if ($cameraRotationEnabled) {
        camera.lookAt(panPos.x, panPos.y, panPos.z)
        cameraTarget = [panPos.x, panPos.y, panPos.z]
      } else if (camera.zoom < 1) {
        const maxBelow = INITIAL_DISTANCE / Math.SQRT2
        const scale = Math.max(
          1,
          ORTHOGRAPHIC_FRUSTUM_HEIGHT / 2 / (camera.zoom * maxBelow)
        )
        cameraTarget = applyCameraOffset(camera, panPos, {
          x: CAMERA_OFFSET.x * scale,
          y: CAMERA_OFFSET.y * scale,
          z: CAMERA_OFFSET.z * scale,
        })
      } else {
        cameraTarget = applyCameraOffset(camera, panPos, CAMERA_OFFSET)
      }
    } else {
      cameraTarget = applyCameraOffset(camera, currentPlayer.position, offset)
    }
  }

  /** Default zoom and pitch, keeping the player's chosen yaw. */
  function resetCameraToInitialState() {
    const offset = cameraOffsetAtYaw(get(cameraYaw))
    if (!currentPlayer || !camera) return offset
    cameraTarget = resetCameraToDefaultState(
      camera,
      currentPlayer.position,
      offset
    )
    cameraDistance.set(camera.zoom)
    return offset
  }

  // Use server game time, excluding the debug display offset.
  function sampleLocalWeatherNow(calDate: CalendarDate): LocalWeather {
    if (!$weather || !currentPlayer || $isUnderground) return NO_WEATHER
    return sampleLocalWeather(
      $weather,
      calDate,
      calendarSystem.getGameHour(),
      currentPlayer.position.x,
      currentPlayer.position.z
    )
  }

  function updateLightPosition(
    sunLightSnapshot: SunLightSnapshot,
    calDate: CalendarDate,
    localWeather: LocalWeather
  ) {
    sceneLighting.update({
      currentPlayerPosition: currentPlayer?.position ?? null,
      localCalendarDate: calDate,
      ambientLight,
      directionalLight,
      directionalShadowsEnabled: graphicsPreset.enableDirectionalShadows,
      scene,
      sunLightSnapshot,
      eclipseFactor: eclipseState.factor,
      cloudFactor: localWeather.cloud,
      rainIntensity: localWeather.precip,
      lightningStrength: getLightningStrength(),
      lightningDirection: getLightningDirection(),
      underground: $isUnderground,
    })
  }

  // Stop game loop
  function stopGameLoop() {
    if (gameLoopId !== null) {
      cancelAnimationFrame(gameLoopId)
      gameLoopId = null
    }
  }

  onMount(() => {
    loopProfileEnabled = false
    loopProfiler.resetWindow(performance.now())
    const restoreSceneMatrices = installSceneMatrixReuse(renderer, scene)
    renderProfiler.wrap(renderer)
    asyncPipelines = installAsyncPipelines(renderer, scene)
    void renderer.init().then(() => {
      if (sceneMounted) renderer.initTexture(damageTextPool.atlas.texture)
    })

    const cleanupDebugConsole = registerDebugConsole(() => ({
      loopProfiler,
      getLoopProfileEnabled: () => loopProfileEnabled,
      setLoopProfileEnabled: (v) => {
        loopProfileEnabled = v
        monsterManager.onKillPhase = v
          ? loopProfiler.recordKillPhase
          : undefined
      },
      togglePuddles: () => (puddlesVisible = !puddlesVisible),
      forceSnowCover: (cover) => (pinnedSnowCover = cover),
      forceWinterDay: (day) => (pinnedWinterDay = day),
      renderer,
      scene,
      getGrassGroup: () => grassLayerRef?.getGroup(),
      getHousingGroup: () => housingLayerRef?.getGroup(),
      getTerrainGroup: () => terrainGroup,
      refractionEnabled,
      reflectionEnabled,
      splatManager: terrainSplatManager,
      getPlayerPos: () =>
        currentPlayer
          ? { x: currentPlayer.position.x, z: currentPlayer.position.z }
          : null,
    }))
    {
      const initHour = calendarSystem.getGameHour()
      setGameHour(initHour + $sunDebugOffset, initHour)
    }

    const unsubscribeServerGameTime = serverGameTime.subscribe((gameTime) => {
      latestServerGameTime = gameTime
      calendarSystem.applyServerTimeIfAllowed(
        latestServerGameTime,
        latestSunTimeScale
      )
    })

    const unsubscribeSunTimeScale = sunTimeScale.subscribe((scale) => {
      const wasFastSun = latestSunTimeScale > 1
      latestSunTimeScale = scale
      if (wasFastSun && scale <= 1) {
        calendarSystem.applyServerTimeIfAllowed(
          latestServerGameTime,
          latestSunTimeScale
        )
      }
    })

    const unsubscribeViewportSize = size.subscribe((nextSize) => {
      viewportSize = nextSize
      // Keep refraction/reflection targets stable across viewport changes.
      // Chrome's debugging banner changes the viewport height when it attaches
      // or detaches; resizing RenderTarget disposes its GPU texture, and
      // three.js WebGPU can render a transparent material once with a stale
      // bind group before the replacement texture is visible to all bindings.
    })

    const unsubscribeCameraReset = cameraResetNonce.subscribe((nonce) => {
      // Ignore initial store emission; only react to explicit reset requests.
      if (nonce > 0) {
        resetCameraToInitialState()
      }
    })

    const unsubscribeYawReset = cameraYawResetNonce.subscribe((nonce) => {
      if (nonce > 0) resetCameraRotation()
    })

    const sceneRes = initScene(
      renderer,
      scene,
      viewportSize.width,
      viewportSize.height,
      {
        skipWaterLayer: !graphicsPreset.enableWaterLayer,
        skipWaterEffects: !graphicsPreset.enableWaterEffects,
        skipEnvironment: graphicsPreset.renderBudget === 'mobile',
        waterRtDivisor: graphicsPreset.waterRtDivisor,
      }
    )
    terrainGeometry = sceneRes.terrainGeometry
    waterNormalMap = sceneRes.waterNormalMap
    sceneRes.waterFoamMapPromise.then((tex) => {
      waterFoamMap = tex
    })
    sceneRes.waterCausticsMapPromise.then((tex) => {
      waterCausticsMap = tex
    })
    refractionManager = sceneRes.refractionManager
    refractionTexture = sceneRes.refractionTexture
    reflectionManager = sceneRes.reflectionManager
    reflectionTexture = sceneRes.reflectionTexture
    sceneMounted = true

    // Desktop loads all terrain tiles immediately. Mobile staggers the initial
    // tile mount to avoid WebGPU memory spikes while the world is preparing.
    tileManager.rebuild(terrainCenterChunk.x, terrainCenterChunk.z)
    if (graphicsPreset.initialTerrainQueueDrainCount === Infinity) {
      tileManager.drainAll()
    } else {
      for (let i = 0; i < graphicsPreset.initialTerrainQueueDrainCount; i++) {
        tileManager.drainQueue()
      }
    }

    bootstrapSceneAssets({
      renderer,
      terrainTiles,
      heightManager: terrainHeightManager,
      playerPosition: currentPlayer?.position ?? null,
      grassLayerRef: graphicsPreset.enableGrassLayer
        ? grassLayerRef
        : undefined,
      housingLayerRef: graphicsPreset.enableHousingLayer
        ? housingLayerRef
        : undefined,
      graphicsPreset,
    }).then(() => {
      // Mark data as ready. Threlte's render loop compiles WebGPU pipelines
      // on-demand (synchronously per frame) under the loading dialog overlay.
      // The smooth frame detector waits until compilation is done.
      initialDataReadyAt = performance.now()
      // Renderer backend is settled by now, so the report names the real one.
      void maybeSendEnvReport(renderer, (report) =>
        networkManager.sendEnvReport(report)
      ).catch(() => {})
      warnSoftwareRendering()
    })

    const visibilitySuspend = createVisibilitySuspend({
      renderer,
      getViewportSize: () => viewportSize,
      canShrink: () => !isSceneCompiling,
      onHide: () => autoRenderTask.stop(),
      onShow: () => autoRenderTask.start(),
      onRestore: () => invalidate(),
    })

    // Start game loop
    lastFrameTime = performance.now()
    initFpsCounting()
    gameLoopId = requestAnimationFrame(gameLoop)

    // Start chat bubble expiration checker
    startChatBubbleChecker()

    networkManager.connect(serverUrl)

    // Initialize camera position: HMR restores previous state,
    // otherwise a reactive $effect waits for camera + player to be ready.
    if (_hmrCameraInitialized) {
      cameraInitialized = true
      if (_hmrCameraZoom !== null) {
        const restoreZoom = _hmrCameraZoom
        requestAnimationFrame(() => {
          if (camera) {
            camera.zoom = restoreZoom
            camera.updateProjectionMatrix()
          }
        })
      }
      _hmrCameraZoom = null
    }

    return () => {
      sceneMounted = false
      visibilitySuspend.dispose()
      cleanupDebugConsole()
      monsterManager.onKillPhase = undefined
      restoreSceneMatrices()
      asyncPipelines?.dispose()
      scene.environment?.dispose()
      scene.environment = null
      unsubscribeViewportSize()
      unsubscribeCameraReset()
      unsubscribeYawReset()
      unsubscribeServerGameTime()
      unsubscribeSunTimeScale()
      stopGameLoop()
      terrainGrassDataManager.dispose()
      stopRainAmbience()
      setRainIntensity(0)
      setSkyRain(0)
      stopChatBubbleChecker()
      networkManager.disconnect()
      monsterManager.reset()
      remotePlayerManager.reset()
      remotePlayerManager.waterSurfaceAt = null
      remotePlayerManager.hasWaterSurfaceData = null
      playerDebugInfo.set(null)
      terrainHeightManager.destroy()
      terrainSplatManager.destroy()
      waterNormalMap?.dispose()
      waterNormalMap = null
      waterFoamMap?.dispose()
      waterFoamMap = null
      waterCausticsMap?.dispose()
      waterCausticsMap = null
      refractionManager?.dispose()
      refractionManager = null
      refractionTexture = null
      reflectionManager?.dispose()
      reflectionManager = null
      reflectionTexture = null
      terrainTiles = []
      terrainMeshes = []
      resetGameStore()
    }
  })
</script>

<!-- manual: Threlte's resize would reset the frustum to pixel units. -->
<T.OrthographicCamera
  bind:ref={camera}
  makeDefault
  manual
  zoom={ORTHOGRAPHIC_DEFAULT_ZOOM}
>
  <OrbitControls
    enableRotate={!$instrumentPanelVisible}
    mouseButtons={{
      LEFT: $cameraRotationEnabled ? THREE.MOUSE.ROTATE : null,
      MIDDLE: THREE.MOUSE.ROTATE,
      RIGHT: THREE.MOUSE.PAN,
    }}
    touches={{ ONE: null, TWO: THREE.TOUCH.DOLLY_PAN }}
    minPolarAngle={$cameraRotationEnabled ? 0 : ISO_POLAR_ANGLE}
    maxPolarAngle={$cameraRotationEnabled ? Math.PI : ISO_POLAR_ANGLE}
    enablePan={false}
    enableZoom={!$mapEditorMode &&
      !$housingEditorMode &&
      !$instrumentPanelVisible &&
      $myFishing.phase !== 'bite' &&
      $myFishing.phase !== 'fight'}
    enabled={!$instrumentPanelVisible &&
      ((!$mapEditorMode && !$housingEditorMode) || $cameraRotationEnabled)}
    target={cameraTarget}
    minZoom={$debugSpeedMode
      ? ORTHOGRAPHIC_MIN_ZOOM
      : ORTHOGRAPHIC_DEFAULT_ZOOM}
    maxZoom={ORTHOGRAPHIC_MAX_ZOOM}
  />
</T.OrthographicCamera>

<T.DirectionalLight
  bind:ref={directionalLight}
  position={[10, 10, 10]}
  intensity={SUN_MAX_INTENSITY}
  castShadow={graphicsPreset.enableDirectionalShadows}
  shadow.bias={-0.0002}
  shadow.normalBias={sunShadowNormalBias(graphicsPreset.shadowMapSize)}
  shadow.mapSize.width={graphicsPreset.shadowMapSize}
  shadow.mapSize.height={graphicsPreset.shadowMapSize}
/>
<T.AmbientLight
  bind:ref={ambientLight}
  intensity={sceneLighting.ambientDayIntensity}
  color="#ffffff"
/>
<!-- Placeholder shadow-casting PointLight so WebGPU compiles ALL material
     pipelines with point-light shadow support from the start. Without this,
     adding the player's torch later triggers a cascade recompilation of every
     existing material (~12s stall). Intensity 0 = invisible but pipelines
     are compiled with shadow support. After compilation, move offscreen so
     the shadow frustum captures nothing (avoids 6× cube-face renders/frame). -->
{#if graphicsPreset.enableTorchShadows}
  <T.PointLight
    bind:ref={placeholderShadowLight}
    oncreate={setupPointShadow}
    position={isSceneCompiling ? [0, 0, 0] : [0, OFFSCREEN_Y, 0]}
    intensity={0}
    distance={50}
    decay={1.2}
    castShadow
    shadow.mapSize.width={graphicsPreset.torchShadowMapSize}
    shadow.mapSize.height={graphicsPreset.torchShadowMapSize}
    shadow.camera.near={0.5}
    shadow.camera.far={50}
  />
{/if}

<GameSceneTerrainLayer
  bind:this={terrainLayerRef}
  {rainPuddleUniforms}
  {terrainGeometry}
  {terrainTiles}
  bind:terrainMeshes
  bind:terrainGroup
  bind:syncTileMeshes
  heightManager={terrainHeightManager}
  splatManager={terrainSplatManager}
  terrainMaterialPrecompilePoolSize={graphicsPreset.terrainMaterialPrecompilePoolSize}
  {renderer}
  {camera}
/>

{#if graphicsPreset.enableHousingLayer}
  <GameSceneHousingLayer
    bind:this={housingLayerRef}
    playerPosition={currentPlayer?.position ?? null}
    {streaming}
  />
{/if}

<GameSceneLandClaimLayer
  heightManager={terrainHeightManager}
  playerPosition={currentPlayer?.position ?? null}
/>
<GameSceneHousePlacementLayer
  heightManager={terrainHeightManager}
  {terrainMeshes}
  player={currentPlayer ?? null}
  housingGroup={housingLayerRef?.getGroup() ?? null}
/>
<GameSceneFencesLayer
  heightManager={terrainHeightManager}
  {terrainMeshes}
  player={currentPlayer ?? null}
/>
<GameSceneLandscapingLayer
  heightManager={terrainHeightManager}
  {terrainMeshes}
  player={currentPlayer ?? null}
/>
<GameSceneEstateChestsLayer
  bind:this={estateFurnitureRef}
  heightManager={terrainHeightManager}
  {terrainMeshes}
  housingGroup={housingLayerRef?.getGroup()}
  player={currentPlayer ?? null}
/>
<GameSceneFurnitureShopLayer
  player={currentPlayer ?? null}
  getObjectGroup={() => objectOverlayRef?.getGroup() ?? null}
/>

<GameSceneDungeonLayer
  bind:this={dungeonLayerRef}
  {terrainHeightManager}
  animatePuddles={graphicsPreset.enablePuddleRipples}
  onPropReady={(entranceId, depth, propId, x, z) =>
    playerControl?.swingAndBreakProp(entranceId, depth, propId, x, z)}
  onMineReady={(entranceId, depth, propId, x, z) =>
    playerControl?.startMining(entranceId, depth, propId, x, z)}
  onPushReady={(entranceId, depth, propId, x, z) =>
    playerControl?.pushCartNow(entranceId, depth, propId, x, z)}
/>

{#if graphicsPreset.enableGrassLayer}
  <GameSceneGrassLayer
    bind:this={grassLayerRef}
    {terrainTiles}
    grassDataManager={terrainGrassDataManager}
    playerPosition={currentPlayer?.position ?? null}
    grassCastsShadow={graphicsPreset.grassCastsShadow}
  />
{/if}

{#if graphicsPreset.enableTreeLayer}
  <GameSceneTreeLayer
    bind:this={treeLayerRef}
    {terrainTiles}
    treeDataManager={terrainTreeDataManager}
    playerPosition={currentPlayer?.position ?? null}
    maxInstances={graphicsPreset.treeInstanceLimit}
    treeCastsShadow={graphicsPreset.treeCastsShadow}
  />
{/if}

{#if graphicsPreset.enableWindParticles}
  <GameSceneWindParticles
    bind:this={windParticlesRef}
    playerPosition={currentPlayer?.position ?? null}
  />
{/if}

{#if graphicsPreset.rainParticleLimit > 0}
  {#key `${graphicsPreset.rainParticleLimit}:${graphicsPreset.enableRainSplashes}`}
    <GameSceneRainLayer
      bind:this={rainLayerRef}
      playerPosition={currentPlayer?.position ?? null}
      heightManager={terrainHeightManager}
      maxDrops={graphicsPreset.rainParticleLimit}
      enableSplashes={graphicsPreset.enableRainSplashes}
    />
  {/key}

  {#key graphicsPreset.rainParticleLimit}
    <GameSceneSnowLayer
      bind:this={snowLayerRef}
      playerPosition={currentPlayer?.position ?? null}
      heightManager={terrainHeightManager}
      maxFlakes={Math.round(graphicsPreset.rainParticleLimit * 2.2)}
    />
  {/key}
{/if}

{#if graphicsPreset.enableWaterLayer}
  <GameSceneWaterFieldLayer
    bind:this={waterLayerRef}
    {terrainTiles}
    heightManager={terrainHeightManager}
    {waterFieldManager}
    normalMap={waterNormalMap}
    foamMap={waterFoamMap}
    causticsMap={waterCausticsMap}
    time={waterTime}
    sunDirection={waterSunDir}
    sunColor={waterSunColor}
    cameraDirection={waterCamDir}
    moonBrightness={waterMoonBrightness}
    refractionMap={refractionTexture}
    reflectionMap={reflectionTexture}
    torchLight={waterTorchLight}
    bind:waterGroup
  />
  <GameSceneRiverRocksLayer
    bind:this={riverRocksRef}
    {terrainTiles}
    {waterFieldManager}
    heightManager={terrainHeightManager}
    foamMap={waterFoamMap}
    sunDirection={waterSunDir}
    playerPosition={currentPlayer?.position ?? null}
    objectPlacements={$currentObjectData.placements}
  />
  <GameSceneShoreSprayLayer
    bind:this={shoreSprayRef}
    {terrainTiles}
    {waterFieldManager}
    heightManager={terrainHeightManager}
    foamMap={waterFoamMap}
    sunDirection={waterSunDir}
    playerPosition={currentPlayer?.position ?? null}
  />
{/if}

{#if graphicsPreset.enableFootprints}
  <GameSceneFootprintsLayer
    mounted={isMounted(currentPlayer)}
    bind:this={footprintsRef}
    playerPosition={currentPlayer?.position ?? null}
    remotePlayers={remotePlayerManager.players}
    {otherPlayers}
    monsters={monsterManager.monsters}
    enableRemote={graphicsPreset.enableRemoteFootprints}
    {waterSurfaceAt}
    groundHeightAt={(x, z) => terrainHeightManager.groundYOrNull(x, z)}
  />
{/if}

<T is={entityClipGroupObj} bind:ref={entityClipGroup}>
  <!-- Under the clip group so labels are hidden with entities in the water passes -->
  <T is={damageTextPool.group} />
  <!-- Hidden surface meshes still raycast, so drop them from the click lists underground -->
  <GameScenePlayersLayer
    bind:this={playersLayer}
    {camera}
    {cameraInitialized}
    {currentPlayer}
    {otherPlayers}
    remotePlayers={remotePlayerManager.players}
    {chatBubbles}
    {currentPlayerState}
    {terrainMeshes}
    housingGroup={housingLayerRef?.getGroup() ?? null}
    dungeonGroup={dungeonLayerRef?.getFloorGroup() ?? null}
    doorMeshes={[
      ...($isUnderground ? [] : (housingLayerRef?.getDoorMeshes() ?? [])),
      ...(dungeonLayerRef?.getDoorMeshes() ?? []),
    ]}
    objectMeshes={$isUnderground
      ? []
      : [
          ...(objectOverlayRef ? [objectOverlayRef.getGroup()] : []),
          ...(estateFurnitureRef ? [estateFurnitureRef.getGroup()] : []),
        ]}
    propMeshes={dungeonLayerRef?.getPropMeshes() ?? []}
    groundItemMeshes={groundItemsLayerRef?.getGroup()
      ? [groundItemsLayerRef.getGroup()!]
      : []}
    tipHatMeshes={tipHatsLayerRef?.getGroup()
      ? [tipHatsLayerRef.getGroup()!]
      : []}
    stallMeshes={stallsLayerRef?.getGroup() ? [stallsLayerRef.getGroup()!] : []}
    mealMeshes={mealsLayerRef?.getGroup() ? [mealsLayerRef.getGroup()!] : []}
    {monsterModels}
    {playerAttackDuration}
    torchEffectsDisabled={!graphicsPreset.enableTorchEffects}
    torchLightCastsShadow={graphicsPreset.enableTorchShadows}
    torchShadowMapSize={graphicsPreset.torchShadowMapSize}
    wallTorchPositions={() => dungeonLayerRef?.getWallTorchPositions() ?? []}
    crystalGlowPositions={() =>
      dungeonLayerRef?.getCrystalGlowPositions() ?? []}
    treeLightPositions={() => objectOverlayRef?.getTreeLightPositions() ?? []}
    hearthFirePositions={() => [
      ...(objectOverlayRef?.getFirePositions() ?? []),
      ...(estateFurnitureRef?.getFirePositions() ?? []),
    ]}
    houseTorchPositions={() => [
      ...(objectOverlayRef?.getTorchPositions() ?? []),
      ...(estateFurnitureRef?.getTorchPositions() ?? []),
    ]}
    {surfaceTorchPositions}
    heightManager={terrainHeightManager}
    {waterSurfaceAt}
    waterFoamMap={graphicsPreset.enableWaterEffects ? waterFoamMap : null}
    waterSunDirection={waterSunDir}
    onStateChange={handlePlayerStateChange}
    onPlayerControlEvent={enqueuePlayerControlEvent}
    onAttackDuration={(duration) => (playerAttackDuration = duration)}
    {onCurrentPlayerDyingFinished}
    bind:isCurrentPlayerLoading
    bind:playerControl
    bind:currentPlayerModel
    bind:otherPlayerModels
  />

  <GameSceneMonstersLayer
    monsters={monsterManager.monsters}
    {currentPlayer}
    heightManager={terrainHeightManager}
    bind:monsterModels
  />

  <GameSceneGroundItemsLayer
    bind:this={groundItemsLayerRef}
    heightManager={terrainHeightManager}
    {camera}
  />

  <GameSceneCampfiresLayer bind:this={campfiresLayerRef} />
  <GameSceneStallsLayer bind:this={stallsLayerRef} />
  <GameSceneMealsLayer bind:this={mealsLayerRef} />
  <GameSceneTipHatsLayer bind:this={tipHatsLayerRef} />

  <!-- Keyed per flight, not per shooter: the same key would have Svelte reuse
       the component for the next shot, and its launch point is read once at
       creation — every arrow after the first would leave the first one's bow. -->
  {#each [...$arrowsInFlight] as [shooterId, shot] (`${shooterId}:${shot.launchedAt}`)}
    <ArrowFlight
      {shot}
      playerId={shooterId}
      model={shot.ammoItemDefId
        ? arrowModels.get(shot.ammoItemDefId)
        : undefined}
      targetOf={() => {
        const target = monsterManager.monsters.get(shot.monsterId)
        return target && target.state !== 'dead' ? aimPointFor(target) : null
      }}
    />
  {/each}

  {#each [...$fishingBobbers] as [playerId, bobber] (playerId)}
    <!-- Both position objects are mutated in place upstream, so the line
         tracks the angler live without reactive churn. The models array is
         index-aligned with the otherPlayers iteration order. -->
    {@const remoteModelIndex = [...otherPlayers.keys()].indexOf(playerId)}
    <FishingBobber
      {bobber}
      angler={playerId === currentPlayer?.id
        ? currentPlayer.position
        : remotePlayerManager.players.get(playerId)?.position}
      rodTipOf={playerId === currentPlayer?.id
        ? () => currentPlayerModel?.getRodTipWorld() ?? null
        : () => otherPlayerModels[remoteModelIndex]?.getRodTipWorld() ?? null}
    />
  {/each}
</T>

{#if $mapEditorMode}
  <LazyContent load={() => import('./map-editor/MapEditorTools.svelte')}>
    {#snippet children({ default: Tools })}
      <Tools
        {camera}
        {terrainMeshes}
        {terrainTiles}
        heightManager={terrainHeightManager}
        splatManager={terrainSplatManager}
        grassDataManager={terrainGrassDataManager}
        getObjectGroup={() => objectOverlayRef?.getGroup() ?? null}
      />
    {/snippet}
  </LazyContent>
{/if}
<ObjectOverlay bind:this={objectOverlayRef} />
{#if graphicsPreset.enableMirrorReflections}
  <MirrorReflections viewer={currentPlayer?.position ?? null} />
{/if}

{#if $hoveredSignpost && camera}
  <SignpostBubble
    position={signpostBubblePos}
    {camera}
    message={$hoveredSignpost.text}
  />
{/if}

{#if $hoveredNameLabel && camera}
  <HoverNameLabel
    bind:this={hoverNameLabelRef}
    text={$hoveredNameLabel.text}
    position={$hoveredNameLabel.position}
    labelY={$hoveredNameLabel.labelY}
    {camera}
  />
  <TargetRing
    heightManager={terrainHeightManager}
    x={$hoveredNameLabel.position.x}
    z={$hoveredNameLabel.position.z}
    radius={$hoveredNameLabel.ringRadius}
    floorLevel={$hoveredNameLabel.floorLevel}
    fallbackY={$hoveredNameLabel.position.y}
    drape={$hoveredNameLabel.drape}
    color="#ffd166"
  />
{/if}

{#if $watchMarker && ($ownPlayerFloor < 0 ? $watchMarker.floorLevel === $ownPlayerFloor : $watchMarker.floorLevel >= 0)}
  <WatchMarkerBeacon
    heightManager={terrainHeightManager}
    marker={$watchMarker}
  />
{/if}

{#if $housingEditorMode}
  <LazyContent load={() => import('./map-editor/HousingEditorCursor.svelte')}>
    {#snippet children({ default: Cursor })}
      <Cursor
        {camera}
        {terrainMeshes}
        heightManager={terrainHeightManager}
        grassDataManager={terrainGrassDataManager}
        housingGroup={housingLayerRef?.getGroup() ?? null}
      />
    {/snippet}
  </LazyContent>
{/if}

<style>
  :global(.damage-number) {
    position: absolute;
    top: 0;
    left: 0;
    z-index: 2;
    pointer-events: none;
    transform: translate(-50%, -50%);
    font: max(12px, calc(0.25 * var(--unit))) / 1 sans-serif;
    -webkit-text-stroke: max(1.4px, calc(0.027 * var(--unit))) black;
    paint-order: stroke fill;
  }
</style>

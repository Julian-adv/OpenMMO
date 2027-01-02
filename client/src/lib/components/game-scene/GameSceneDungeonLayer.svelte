<script lang="ts">
  import { getObjectDef } from '../../data/objectCatalog'
  // Build only the current floor; adjacent floors share matching stair geometry.
  import { T } from '@threlte/core'
  import * as THREE from 'three'
  import { REFLECTION_LAYER } from '../../effects/ground-reflection'
  import { onDestroy } from 'svelte'
  import { SvelteMap } from 'svelte/reactivity'
  import {
    currentDungeonDepth,
    currentDungeonId,
    dungeonLayoutRevision,
    dungeonPropsResetRevision,
    dungeonPropsRevision,
  } from '../../stores/dungeonStore'
  import { hoverMetrics, type HoverMetrics } from '../../utils/hoverMetrics'
  import {
    dungeonManager,
    ENTRANCE_DOOR_DEPTH,
    cartRollSpeed,
    ENTRANCE_DOOR_ID,
    LIFT_FACTS,
    MINABLE_PROP_KINDS,
    TREASURE_CHEST_PROP_ID,
    type DungeonFloorLayout,
  } from '../../managers/dungeonManager'
  import { loadGLB } from '../../utils/gltfCache'
  import { getObjectModelPath } from '../../utils/modelPaths'
  import type { TerrainHeightManager } from '../../managers/terrainHeightManager'
  import {
    buildEntranceDecorLayout,
    type EntranceDecorLayout,
    type EntranceDecorPlacement,
  } from '../../utils/dungeon-entrance-decor'
  import { dungeonCaveTheme } from '../../utils/dungeon-cave-themes'
  import {
    buildFloorRailData,
    buildMineRailCurvesMesh,
    cartTrackArcS,
    locateCartOnTracks,
    railAlongX,
    sampleRailTrack,
    type MineRailCartRef,
    type MineRailCorner,
    type MineRailTrack,
    type RailCurveSample,
  } from '../../utils/dungeon-mine-rail'
  import { applyCrystalGlow } from '../../effects/crystal-glow'
  import {
    buildCaveCrystals,
    buildTeleportCrystal,
    TELEPORT_CRYSTAL_HEIGHT,
  } from '../../utils/dungeon-crystals'
  import { translate } from '../../i18n'
  import { rotatedRectAabb } from '../../utils/objectFootprint'
  import type { DoorLeaf, InteriorDoor } from '../../utils/dungeon-geometry'
  import { networkManager } from '../../network/socket'
  import {
    buildDungeonEntranceGroup,
    buildDungeonFloorGroup,
    disposeDungeonGroup,
    UP_SHAFT_GROUP_NAME,
    LEVER_LABEL_Y,
    poseDungeonLift,
    type DungeonLift,
    type WallRun,
  } from '../../utils/dungeon-geometry'
  import { getGhostHousingMaterial } from '../../utils/housing-textures'
  import {
    isoCameraOccludesNearPlayer,
    isoCameraOccludesPlayer,
  } from '../../utils/iso-occlusion'
  import { passabilityDebugVisible } from '../../stores/debugStore'
  import { pushPassabilityEdges } from '../../utils/passability-wireframe'
  import { generateDungeonPuddles } from '../../utils/dungeon-puddles'
  import { DungeonPuddles } from '../../effects/dungeon-puddles'
  import { disposeObjectTree } from '../../utils/disposeObjectTree'
  import { translucentClone } from '../../utils/translucentMaterial'
  import {
    playCartRollSound,
    playLiftSound,
    playDungeonDripSound,
    stopCartSounds,
    stopDungeonDripSounds,
  } from '../../managers/sfxManager'

  interface Props {
    terrainHeightManager?: TerrainHeightManager
    animatePuddles?: boolean
    /** Fired the frame the player comes into range of a clicked barrel/crate,
     *  handing off to the player swing that breaks it at the contact frame. */
    onPropReady?: (
      entranceId: string,
      depth: number,
      propId: number,
      x: number,
      z: number
    ) => void
    /** Fired the frame the player reaches a clicked ore heap or crystal. */
    onMineReady?: (
      entranceId: string,
      depth: number,
      propId: number,
      x: number,
      z: number
    ) => void
    /** Fired the frame the player reaches the end of a clicked rail cart;
     *  `x`/`z` is the cart's world position. */
    onPushReady?: (
      entranceId: string,
      depth: number,
      propId: number,
      x: number,
      z: number
    ) => void
  }
  let {
    terrainHeightManager,
    onPropReady,
    onMineReady,
    onPushReady,
    animatePuddles = true,
  }: Props = $props()

  /** Once the player walking up to a clicked prop is within this range, the
   *  break/open is requested. Kept inside the server's 2.5m so a borderline
   *  float position never gets rejected. */
  const PROP_INTERACT_TRIGGER_RANGE = 2.0
  /** A push waits until the player stands at the cart's end, not beside it. */
  const CART_PUSH_TRIGGER_RANGE = 0.6
  /** Catalog id of the broken variant rendered when a prop is destroyed. */
  const BROKEN_VARIANT: Record<string, string> = {
    barrel: 'barrel_broken',
    crate: 'crate_pieces',
  }
  const isBreakable = (kind: string) => kind in BROKEN_VARIANT
  /** Height left of a mined ore heap or crystal cluster, as a share. */
  const MINED_STUB_HEIGHT = 0.3
  /** Dungeon chest props render from this catalog id (the animated GLB, not the
   *  static `chest.glb`) so a click can play the lid-open clip. */
  const CHEST_ANIMATED_ID = 'chest_animated'
  /** Props drawn from another catalog model than their kind. */
  const TEMPLATE_ID: Record<string, string> = {
    chest: CHEST_ANIMATED_ID,
    mine_rail_cart: 'mine_cart',
  }
  /** The model a catalog id takes in this dungeon's theme. Only the temple
   *  theme renames models, and it covers every depth alike. */
  const themedModel = (id: string) =>
    dungeonCaveTheme(dungeonManager.dungeonId ?? '', 1).propModels[id] ?? id
  const CHEST_OPEN_CLIP = 'ChestOpen'
  /** A hall column is widened to fill its 2×2 pillar. */
  const HALL_COLUMN_GIRTH = 1.9
  /** Entrance columns, about half a metre across. */
  const ENTRANCE_COLUMN_GIRTH = 0.5
  /** How far the open lid's rear corner reaches behind the chest origin (along
   *  local −Z): the lid swings up and ~105° back over the hinge. Measured from
   *  chest_animated.glb. The chest is pushed this far (less the half-cell it
   *  already sits in) off its back wall so the opening lid never clips it. */
  const CHEST_LID_BACK_REACH = 0.8
  /** Gap kept between the fully-open lid and the back wall. */
  const CHEST_LID_WALL_GAP = 0.06
  /** Yaw (deg) that maps the model's back (local −Z) onto the chosen back wall. */
  const CHEST_BACK_WALL_YAW = { N: 0, S: 180, W: 90, E: 270 } as const

  /** One placed prop, tracked so a live break can swap just it (not rebuild the
   *  whole floor). `cellX/cellZ` locate the broken debris at the cell center. */
  interface PropEntry {
    clones: THREE.Object3D[]
    kind: string
    propId: number
    cellX: number
    cellZ: number
    rotationDeg: number
    broken: boolean
    /** Chest only: whether its lid-open animation has been started. */
    opened?: boolean
    /** Chest only: the catalog model whose open clip it plays. */
    model?: string
  }
  let propEntries = new Map<number, PropEntry>()
  /** Flame world-positions of the current floor's wall torches. Read every frame
   *  by the players layer (via a provider prop) to drive the wall-torch light
   *  pool + the unified shadow light. Swapped on floor rebuild, cleared on exit. */
  let wallTorchPositions: THREE.Vector3[] = []
  let crystalGlowPositions: THREE.Vector3[] = []
  let caveGlowPositions: THREE.Vector3[] = []
  /** Lid-open clips by chest model, captured as each loads and shared by its
   *  clones (each gets its own AnimationMixer). */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const chestOpenClips = new Map<string, THREE.AnimationClip>()
  /** One-shot prop mixers (the chest lid-open clip), ticked each frame. The
   *  clip is LoopOnce + clampWhenFinished, so it holds its final pose once
   *  done. Cleared with the props on a floor rebuild. The spilled coin pile is
   *  no longer rendered here — it's a pickable ground item (see groundItem). */
  let propMixers: THREE.AnimationMixer[] = []
  /** Rail carts on the built floor; each eases toward its pushed spot. */
  type RailCartState = {
    clone: THREE.Object3D
    prop: DungeonFloorLayout['props'][number]
    propId: number
    depth: number
    trackRef: MineRailCartRef | null
    currentS: number
    /** The roll under way: start and end arc positions and seconds into it. */
    roll?: {
      fromS: number
      toS: number
      t: number
      duration: number
    }
  }
  let railCarts: RailCartState[] = []
  const cartTrackSample: RailCurveSample = { x: 0, z: 0, tx: 0, tz: 0 }
  let railCurveGeometry: THREE.BufferGeometry | null = null

  const root = new THREE.Group()
  let currentGroup: THREE.Group | null = null
  let puddles: DungeonPuddles | null = null
  let entranceGroup: THREE.Group | null = null
  type EntranceDecorInstance = {
    mesh: THREE.InstancedMesh
    index: number
    x: number
    z: number
    tiltX: number
    yaw: number
    tiltZ: number
    scale: number
    localMatrix: THREE.Matrix4
  }
  type UnseatedDecorNode = {
    worldX: number
    worldZ: number
    yBias: number
  } & ({ lightPos: THREE.Vector3 } | { instanced: EntranceDecorInstance })

  const NO_ENTRANCE_LIGHT_POSITIONS: THREE.Vector3[] = []
  const noopRaycast = () => {}

  let entranceDecorGroup: THREE.Group | null = null
  let entranceDecorBuild = 0
  let unseatedDecorNodes: UnseatedDecorNode[] = []
  let entranceLightPositions: THREE.Vector3[] = []
  const decorDummy = new THREE.Object3D()
  const decorScratchMatrix = new THREE.Matrix4()
  const dirtyDecorMeshes: THREE.InstancedMesh[] = []
  /** Decorative room clutter (barrel/crate/chest GLBs) for the current floor,
   *  kept in its own group on `root` — never inside currentGroup, whose
   *  disposer would otherwise dispose these shared cached GLB resources.
   *  Stable reference (created once, children swapped per floor) so the array
   *  handed to click raycasting via getPropMeshes never goes stale. */
  const propsGroup = new THREE.Group()
  root.add(propsGroup)
  /** Per-kind metrics measured once per GLB: base-seat offset (−bbox.min.y),
   *  height, and horizontal half-extents (hx/hz) — used to seat the model, to
   *  align a chest's long side to its wall, and to inset a boxy prop off it. */
  type PropMetrics = {
    seatY: number
    height: number
    hx: number
    hz: number
    hover: HoverMetrics
  }
  const propMetrics = new SvelteMap<string, PropMetrics>()
  /** Nest a stacked prop slightly into the one below to hide the seam. */
  const PROP_STACK_NEST = 0.97
  /** Wall torch: base height up the (3m) wall — flame sits ~2.3m. */
  const TORCH_MOUNT_Y = 1.7
  /** Wall torch: how far the flame sits above the mount base (so the light is
   *  placed at the flame, not the bracket). */
  const TORCH_FLAME_RISE = 0.6
  /** Wall torch: how far the flame reaches off the wall into the room (along the
   *  model's local +Z), so the light source clears the wall surface. */
  const TORCH_FLAME_REACH = 0.25
  /** Wall torch: how far the mount's back face seats *into* the wall from its
   *  room-facing boundary. 0 = back face flush on the wall surface. */
  const TORCH_WALL_INSET = 0
  /** Crystal clusters grow by this much per floor below their first (6). */
  const CRYSTAL_GROWTH_PER_FLOOR = 0.025
  /** Height of a crystal cluster's glow light, at unit scale. */
  const CRYSTAL_GLOW_RISE = 0.8
  /** Mine support post: how far its back sinks into the corridor wall. */
  const MINE_POST_WALL_INSET = 0.02
  /** Wall-backed kinds: mount height and how far the back sinks into the wall. */
  const WALL_MOUNTS: Partial<Record<string, { y: number; inset: number }>> = {
    torch_wall: { y: TORCH_MOUNT_Y, inset: TORCH_WALL_INSET },
    mine_timber_post: { y: 0, inset: MINE_POST_WALL_INSET },
    mine_tool_rack: { y: 0, inset: 0 },
  }

  /** Floor-local `[x, z]` of a wall decor's back: the cell's wall edge named
   *  by the facing yaw, pushed `inset` into the wall. */
  function wallSeat(
    x: number,
    z: number,
    yawDeg: number,
    inset: number
  ): [number, number] {
    switch (yawDeg) {
      case 0:
        return [x + 0.5, z - inset]
      case 180:
        return [x + 0.5, z + 1 + inset]
      case 90:
        return [x - inset, z + 0.5]
      default:
        return [x + 1 + inset, z + 0.5]
    }
  }
  /** A crate is left crooked when its random yaw lands more than this many
   *  degrees off a right angle (≈ a quarter of crates). */
  const CRATE_ASKEW_THRESH = 34
  /** Scales that off-axis amount down to a believable lean (~19–25°). */
  const CRATE_ASKEW_SCALE = 0.55
  /** Double entrance doors; swing open/shut when clicked (house-door style). */
  let entranceDoors: DoorLeaf[] = []
  /** Eased open fraction (0 shut → 1 fully open), lerped per frame toward the
   *  entrance door's synced open/shut state (door key 0/0). */
  let doorOpenAmount = 0
  /** Whether the surface entrance is currently shown (depth 0). Tracked so we
   *  can reconcile the door visual to the store on the hidden→shown edge. */
  let entranceVisible = false
  let builtKey = ''
  let propsBuild = 0
  let builtLayoutRevision = 0
  let entranceKey = ''
  let lastPropsResetRevision = 0

  // ── Up-shaft occlusion fade ──────────────────────────────
  // The staircase you arrive by occludes the player from the iso camera when
  // they walk behind it; fade it to a ghost material (like trees/houses).
  interface GhostMesh {
    mesh: THREE.Mesh
    base: THREE.Material
    ghost: THREE.Material
  }
  let upShaftMeshes: GhostMesh[] = []
  let upShaftAABB: THREE.Box3 | null = null
  let upShaftOccluded = false
  /** Ray inside the AABB before it counts as occluding (matches housing). */
  const MIN_OCCLUSION_DEPTH = 0.3

  // Thin walls need a smaller occlusion depth than the stair shaft.
  interface WallRunFade {
    mesh: THREE.Mesh
    ghostMesh?: THREE.Mesh
    weathering?: THREE.Mesh
    base: THREE.Material | THREE.Material[]
    ghost: THREE.Material
    aabb: THREE.Box3
    fadeGroup: number
    occluded?: boolean
    /** Ghosted this frame, alone or with its group. */
    faded?: boolean
  }
  let wallRuns: WallRunFade[] = []
  /** A mine post fades with the wall run it stands against. */
  interface WallPostFade {
    root: THREE.Object3D
    meshes: GhostMesh[]
    /** Undefined until linked; null when no run holds the post. */
    wall?: WallRunFade | null
  }
  let wallPosts: WallPostFade[] = []
  // Shared GLB material → its ghost; never rendered as a key.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const postGhosts = new Map<THREE.Material, THREE.Material>()
  const POST_GHOST_OPACITY = 0.4
  const postProbe = new THREE.Vector3()
  // Per-frame scratch, never rendered from.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const fadedWallGroups = new Set<number>()
  const WALL_RUN_MIN_OCCLUSION = 0.05
  /** Walls fade when they cover anything this close to the player on screen. */
  const WALL_RUN_OCCLUSION_MARGIN = 1

  // ── Interior room doors ──────────────────────────────────
  // Double doors across corridor mouths in room walls. Click to open/close
  // (server-synced, like the entrance door); a shut door seals its corridor
  // mouth in the wasm passability cells. The leaves live in their own pickable
  // group (not the floor click group), positioned at the floor origin and
  // replaced on every floor (re)build.
  let interiorDoors: InteriorDoor[] = []
  const interiorDoorGroup = new THREE.Group()
  root.add(interiorDoorGroup)

  // ── Mine lifts ───────────────────────────────────────────
  let lifts: DungeonLift[] = []
  /** Levers, apart from the floor group so clicks reach them first. */
  const liftLeverGroup = new THREE.Group()
  root.add(liftLeverGroup)

  function addLifts(built: DungeonLift[], origin: THREE.Vector3) {
    lifts = built
    liftLeverGroup.position.copy(origin)
    for (const lift of built) {
      lift.lever.userData = {
        liftDepth: lift.depth,
        propEntranceId: dungeonManager.dungeonId,
        hoverName: translate('prop.liftLever'),
        hoverLabelY: LEVER_LABEL_Y,
        hoverRingRadius: 0.5,
        hoverCenter: { x: 0, y: 0, z: 0 },
        hoverFloorLevel: -(lift.onUpperFloor ? lift.depth : lift.depth + 1),
      }
      liftLeverGroup.add(lift.lever)
      updateLift(lift, 1)
    }
  }

  function updateLift(lift: DungeonLift, ease: number) {
    const { upper, moving, down } =
      LIFT_FACTS[dungeonManager.liftState(lift.depth)]
    const height = dungeonManager.liftHeight(lift.depth)
    const { floorHeight } = dungeonManager.consts
    poseDungeonLift(
      lift,
      lift.onUpperFloor ? height - floorHeight : height,
      !moving && upper === lift.onUpperFloor,
      down,
      ease
    )
    // From below, a car waiting upstairs is out of sight.
    lift.car.visible = lift.onUpperFloor || height < floorHeight
  }

  // ── Teleport crystals ────────────────────────────────────
  const teleportCrystalGroup = new THREE.Group()
  root.add(teleportCrystalGroup)

  function addTeleportCrystals(
    layout: DungeonFloorLayout,
    depth: number,
    origin: THREE.Vector3
  ) {
    teleportCrystalGroup.position.copy(origin)
    for (const [shaft, upper] of [
      [layout.upShaft, depth - 1],
      [layout.downShaft, depth],
    ] as const) {
      const crystal = buildTeleportCrystal(shaft)
      if (!crystal) continue
      crystal.userData = {
        crystalDepth: upper,
        propEntranceId: dungeonManager.dungeonId,
        hoverName: translate('prop.teleportCrystal'),
        hoverLabelY: TELEPORT_CRYSTAL_HEIGHT,
        hoverRingRadius: 1.1,
        hoverCenter: { x: 0, y: 0, z: 0 },
        hoverFloorLevel: -depth,
      }
      teleportCrystalGroup.add(crystal)
    }
  }

  /** World box of a door's leaves, taken after they moved. */
  function refreshDoorBox(door: InteriorDoor) {
    door.aabb.makeEmpty()
    for (const leaf of door.leaves) door.aabb.expandByObject(leaf.pivot)
  }

  function clearGroup() {
    stopDungeonDripSounds()
    stopCartSounds()
    puddles?.dispose()
    puddles = null
    if (currentGroup) {
      root.remove(currentGroup)
      disposeDungeonGroup(currentGroup)
      currentGroup = null
    }
    clearProps()
    upShaftMeshes = []
    upShaftAABB = null
    upShaftOccluded = false
    wallRuns = []
    // Door leaves live in this persistent sibling group, outside currentGroup.
    for (const c of [...interiorDoorGroup.children]) {
      disposeDungeonGroup(c)
      interiorDoorGroup.remove(c)
    }
    interiorDoors = []
    for (const lift of lifts) {
      liftLeverGroup.remove(lift.lever)
      disposeDungeonGroup(lift.lever)
    }
    lifts = []
    for (const crystal of [...teleportCrystalGroup.children]) {
      teleportCrystalGroup.remove(crystal)
      disposeObjectTree(crystal)
    }
  }

  /** Detach the current floor's props. Their GLB geometry/materials are shared
   *  via the module-level gltfCache, so only the clones are released. */
  function clearProps() {
    for (const c of [...propsGroup.children]) {
      propsGroup.remove(c)
      disposeObjectTree(c)
    }
    railCurveGeometry?.dispose()
    railCurveGeometry = null
    propEntries = new Map()
    wallPosts = []
    wallTorchPositions = []
    crystalGlowPositions = []
    caveGlowPositions = []
    for (const m of propMixers) m.stopAllAction()
    propMixers = []
    railCarts = []
  }

  const cartTargetS = (trackRef: MineRailCartRef | null, offset: number) =>
    trackRef ? cartTrackArcS(trackRef, offset) : offset

  /** Positions and rotates a rail cart at `s` along its track (or straight offset)
   *  and returns whether it currently aligns with the X axis. */
  function applyCartPose(
    clone: THREE.Object3D,
    trackRef: MineRailCartRef | null,
    prop: DungeonFloorLayout['props'][number],
    s: number
  ): boolean {
    if (trackRef) {
      const pt = sampleRailTrack(trackRef.track, s, cartTrackSample)
      clone.position.set(pt.x, clone.position.y, pt.z)
      clone.rotation.y = Math.atan2(pt.tx, pt.tz)
      return Math.abs(pt.tx) > Math.abs(pt.tz)
    }
    const alongX = railAlongX(prop)
    clone.position.set(
      prop.x + prop.w / 2 + (alongX ? s : 0),
      clone.position.y,
      prop.z + prop.d / 2 + (alongX ? 0 : s)
    )
    clone.rotation.y = (prop.rotation * Math.PI) / 180
    return alongX
  }

  function postFade(root: THREE.Object3D): WallPostFade {
    const meshes: WallPostFade['meshes'] = []
    root.traverse((obj) => {
      if (!(obj instanceof THREE.Mesh)) return
      const base = obj.material as THREE.Material
      let ghost = postGhosts.get(base)
      if (!ghost) {
        ghost = translucentClone(base, POST_GHOST_OPACITY)
        postGhosts.set(base, ghost)
      }
      meshes.push({ mesh: obj, base, ghost })
    })
    return { root, meshes }
  }

  /** The wall run whose footprint holds a post's back, or null. */
  function postWallRun(root: THREE.Object3D): WallRunFade | null {
    const p = root.getWorldPosition(postProbe)
    return (
      wallRuns.find(
        ({ aabb: { min, max } }) =>
          p.x >= min.x && p.x <= max.x && p.z >= min.z && p.z <= max.z
      ) ?? null
    )
  }

  /** Measure (and cache) a model's seat offset, height and half-extents. */
  function measureProp(kind: string, template: THREE.Object3D) {
    let m = propMetrics.get(kind)
    if (!m) {
      template.updateMatrixWorld(true)
      const box = new THREE.Box3().setFromObject(template)
      const size = box.getSize(new THREE.Vector3())
      m = {
        seatY: -box.min.y,
        height: Math.max(0.1, size.y),
        hx: size.x / 2,
        hz: size.z / 2,
        hover: hoverMetrics(template),
      }
      propMetrics.set(kind, m)
    }
    return m
  }

  /** Shadows on, raycast off for a decorative (non-interactive) clone. */
  function tagDecorative(clone: THREE.Object3D, castShadow = true) {
    clone.traverse((o) => {
      if (o instanceof THREE.Mesh) {
        o.castShadow = castShadow
        o.receiveShadow = true
        o.raycast = noopRaycast
      }
    })
  }

  /** Tag a clone clickable for the prop raycast pass (break/open on walk-up).
   *  Read by inputHandler's prop pass via the userData keys. */
  function tagInteractiveProp(
    clone: THREE.Object3D,
    propId: number,
    kind: string,
    depth: number,
    m: PropMetrics,
    opts: {
      breakable?: boolean
      openable?: boolean
      minable?: boolean
      alongX?: boolean
    }
  ) {
    clone.userData.dungeonProp = true
    clone.userData.propId = propId
    clone.userData.propKind = kind
    clone.userData.propDepth = depth
    clone.userData.propEntranceId = dungeonManager.dungeonId
    if (opts.breakable) clone.userData.propBreakable = true
    if (opts.openable) clone.userData.propOpenable = true
    if (opts.minable) clone.userData.propMinable = true
    if (opts.alongX !== undefined) {
      clone.userData.propPushable = true
      clone.userData.propAlongX = opts.alongX
    }
    // Decor clones start unclickable; tagged ones answer the prop raycast.
    clone.traverse((o) => {
      if (o instanceof THREE.Mesh) o.raycast = THREE.Mesh.prototype.raycast
    })
    // Hover label + target ring, chests only: loot is gameplay, while barrels
    // and crates stay unannounced discovery toys. hoverCenter drops to the
    // dungeon floor (clone.position must already be set), so the label spans
    // the full model height above it.
    const hoverName = opts.openable
      ? 'Chest'
      : opts.minable
        ? translate(
            kind === 'mine_ore_heap' ? 'prop.oreHeap' : 'prop.crystalCluster'
          )
        : opts.alongX !== undefined
          ? translate('prop.railCart')
          : null
    if (hoverName) {
      clone.userData.hoverName = hoverName
      clone.userData.hoverLabelY = m.height
      clone.userData.hoverRingRadius = m.hover.ringRadius
      clone.userData.hoverCenter = {
        x: m.hover.center.x,
        y: -clone.position.y,
        z: m.hover.center.z,
      }
      clone.userData.hoverFloorLevel = -depth
    }
  }

  /** Resolve a catalog id to its loaded GLB template, or null on any failure.
   *  Latches a chest model's lid-open clip the first time it loads. */
  async function loadPropTemplate(
    catalogId: string
  ): Promise<THREE.Object3D | null> {
    const def = getObjectDef(catalogId)
    if (!def?.model) return null
    try {
      const gltf = await loadGLB(getObjectModelPath(def.model))
      const openClip = gltf.animations.find((a) => a.name === CHEST_OPEN_CLIP)
      if (openClip) chestOpenClips.set(catalogId, openClip)
      if (catalogId === 'mine_crystal_cluster') applyCrystalGlow(gltf.scene)
      return gltf.scene
    } catch {
      return null
    }
  }

  /**
   * Build one normal (un-broken) prop into `group`/`entries`. Barrels and crates
   * are tagged interactive (clickable to break); chests stay decorative. The
   * per-kind yaw + cell-inset tuning is unchanged from the original placement.
   */
  async function addNormalProp(
    group: THREE.Group,
    entries: Map<number, PropEntry>,
    index: number,
    prop: DungeonFloorLayout['props'][number],
    key: string,
    depth: number,
    carvedAt: (x: number, z: number) => boolean,
    torchPositions: THREE.Vector3[],
    railTracks: MineRailTrack[],
    builtCarts: RailCartState[]
  ) {
    // Chests render from the animated GLB (lid rigged for the open clip); the
    // other props use their own catalog model, or the theme's stand-in.
    const baseId = TEMPLATE_ID[prop.kind] ?? prop.kind
    const modelId = themedModel(baseId)
    const template = await loadPropTemplate(modelId)
    if (!template) return
    if (key !== builtKey) return // floor changed mid-load — abandon
    const m = measureProp(modelId, template)

    // Wall decor: the model's wall side is its local −Z=0 face, reaching into
    // the room along +Z, base at local y=0. The generator hands us the facing
    // yaw (wall on −Z → 0°, +X → 270°, +Z → 180°, −X → 90°); seat the back on
    // that wall edge. Torches hang high on north/east room walls; mine posts
    // stand on the corridor floor, sunk a little into the rock.
    // Decor clones: no clicks, no state, recorded so the floor can track them.
    const addDecor = (x: number, y: number, z: number, castShadow = true) => {
      const clone = template.clone()
      clone.rotation.y = (prop.rotation * Math.PI) / 180
      clone.position.set(x, y, z)
      tagDecorative(clone, castShadow)
      group.add(clone)
      entries.set(index, {
        clones: [clone],
        kind: prop.kind,
        propId: index,
        cellX: prop.x,
        cellZ: prop.z,
        rotationDeg: prop.rotation,
        broken: false,
        opened: false,
      })
      return clone
    }
    const wallMount = WALL_MOUNTS[prop.kind]
    if (wallMount) {
      // Wider mounts center on the cells they run along the wall.
      const [sx, sz] = wallSeat(prop.x, prop.z, prop.rotation, wallMount.inset)
      const px = sx + (prop.w - 1) / 2
      const pz = sz + (prop.d - 1) / 2
      const clone = addDecor(px, wallMount.y, pz)
      if (prop.kind === 'torch_wall') {
        // Record the flame's world position for the players-layer light pool.
        // The flame rises off the bracket and reaches off the wall along the
        // model's local +Z (baked into the clone yaw), so push the light out.
        const yaw = clone.rotation.y
        torchPositions.push(
          new THREE.Vector3(
            dungeonManager.originX + px + Math.sin(yaw) * TORCH_FLAME_REACH,
            dungeonManager.floorY(depth) + TORCH_MOUNT_Y + TORCH_FLAME_RISE,
            dungeonManager.originZ + pz + Math.cos(yaw) * TORCH_FLAME_REACH
          )
        )
      }
      return
    }

    // Mine rail: a 2 m piece along its local Z down one corridor lane; yaw 90
    // turns it along X. Too flat to cast a shadow worth its extra draw.
    if (prop.kind === 'mine_rail') {
      addDecor(prop.x + prop.w / 2, 0, prop.z + prop.d / 2, false)
      return
    }

    // Rail carts stand where the server last pushed them and are clicked to
    // push again.
    if (prop.kind === 'mine_rail_cart') {
      const trackRef = locateCartOnTracks(railTracks, prop)
      const currentS = cartTargetS(
        trackRef,
        dungeonManager.cartOffset(depth, index)
      )
      const clone = addDecor(0, 0, 0)
      const alongX = applyCartPose(clone, trackRef, prop, currentS)
      tagInteractiveProp(clone, index, prop.kind, depth, m, { alongX })
      builtCarts.push({ clone, prop, propId: index, depth, trackRef, currentS })
      return
    }

    // Multi-cell fixtures: centered on the cells they seal; no state.
    // Crystals grow with depth.
    // Ore heaps and crystals are clicked to mine.
    if (prop.w > 1 || prop.d > 1) {
      const clone = addDecor(prop.x + prop.w / 2, 0, prop.z + prop.d / 2)
      if (prop.kind === 'mine_crystal_cluster')
        clone.scale.setScalar(
          1 + Math.max(0, depth - 6) * CRYSTAL_GROWTH_PER_FLOOR
        )
      if (MINABLE_PROP_KINDS.has(prop.kind)) {
        tagInteractiveProp(clone, index, prop.kind, depth, m, { minable: true })
      }
      return
    }

    // Chests sit with their hinge (model back, local −Z) against a wall and
    // their opening (local +Z) facing into the room. The lid swings up and back
    // over the hinge, so the chest is also pushed off that wall (below) to
    // clear it. The generator picks the back wall and ships its yaw in
    // `rotation` (like torches), so both sides agree on the chest's axis.
    let chestYawDeg = 0
    let chestBackWall: 'N' | 'S' | 'W' | 'E' | null = null
    if (prop.kind === 'chest') {
      chestYawDeg = prop.rotation
      chestBackWall =
        (Object.keys(CHEST_BACK_WALL_YAW) as ('N' | 'S' | 'W' | 'E')[]).find(
          (w) => CHEST_BACK_WALL_YAW[w] === prop.rotation
        ) ?? 'N'
    }

    const breakable = isBreakable(prop.kind)
    const clones: THREE.Object3D[] = []
    // A themed stand-in (an amphora for a barrel) is not built to stack.
    const count = modelId !== baseId ? 1 : Math.max(1, prop.stack)
    for (let i = 0; i < count; i++) {
      const clone = template.clone()

      // Yaw per kind:
      //  • chest — opening faces the room, hinge to the wall (computed above).
      //  • crate — square box: snap to 90° so it sits flush, but leave the
      //    occasional one crooked; quarter-turn each stacked tier.
      //  • barrel — cylindrical, footprint is rotation-invariant: free yaw +
      //    small per-tier twist.
      let yawDeg: number
      if (prop.kind === 'chest') {
        yawDeg = chestYawDeg
      } else if (prop.kind === 'crate') {
        const quarter = Math.round(prop.rotation / 90)
        const dev = prop.rotation - quarter * 90 // −45..45, uniform
        const tiltDeg =
          Math.abs(dev) > CRATE_ASKEW_THRESH ? dev * CRATE_ASKEW_SCALE : 0
        yawDeg = quarter * 90 + tiltDeg + i * 90
      } else {
        yawDeg = prop.rotation + i * 23
      }

      // Place within the cell. Chests get pushed off their back wall far enough
      // that the open lid clears it, with the long ends tucked off any
      // perpendicular (corner) wall. Crates push off any wall by their rotated
      // footprint overhang so they stay inside the cell; barrels are round and
      // small, so they stay centered.
      let px = prop.x + 0.5
      let pz = prop.z + 0.5
      // Barrels are round and small, so they stay centered; chests and crates
      // need their rotated footprint kept inside the cell.
      if (prop.kind !== 'barrel') {
        const aabb = rotatedRectAabb(
          -m.hx,
          m.hx,
          -m.hz,
          m.hz,
          (yawDeg * Math.PI) / 180
        )
        const insetX = Math.max(0, aabb.maxX - 0.5)
        const insetZ = Math.max(0, aabb.maxZ - 0.5)
        if (prop.kind === 'chest') {
          // Push off the back wall so the open lid clears it; tuck the long ends
          // off any perpendicular (corner) wall on the other axis.
          const backPush = Math.max(
            0,
            CHEST_LID_BACK_REACH + CHEST_LID_WALL_GAP - 0.5
          )
          if (chestBackWall === 'N' || chestBackWall === 'S') {
            pz += chestBackWall === 'N' ? backPush : -backPush
            if (!carvedAt(prop.x - 1, prop.z)) px += insetX
            else if (!carvedAt(prop.x + 1, prop.z)) px -= insetX
          } else if (chestBackWall === 'W' || chestBackWall === 'E') {
            px += chestBackWall === 'W' ? backPush : -backPush
            if (!carvedAt(prop.x, prop.z - 1)) pz += insetZ
            else if (!carvedAt(prop.x, prop.z + 1)) pz -= insetZ
          }
        } else {
          // Crate: push off any bordering wall by the footprint overhang.
          if (!carvedAt(prop.x - 1, prop.z)) px += insetX
          else if (!carvedAt(prop.x + 1, prop.z)) px -= insetX
          if (!carvedAt(prop.x, prop.z - 1)) pz += insetZ
          else if (!carvedAt(prop.x, prop.z + 1)) pz -= insetZ
        }
      }

      clone.position.set(px, m.seatY + i * m.height * PROP_STACK_NEST, pz)
      clone.rotation.y = (yawDeg * Math.PI) / 180
      // Interactive props (clicked → walk up → break/open). Barrels/crates
      // break; chests open.
      const openable = prop.kind === 'chest'
      const interactive = breakable || openable
      if (interactive) {
        tagInteractiveProp(clone, index, prop.kind, depth, m, {
          breakable,
          openable,
        })
      }
      clone.traverse((o) => {
        if (o instanceof THREE.Mesh) {
          o.castShadow = true
          o.receiveShadow = true
          if (!interactive) o.raycast = () => {} // decorative: never intercept
        }
      })
      group.add(clone)
      clones.push(clone)
    }
    entries.set(index, {
      clones,
      kind: prop.kind,
      propId: index,
      cellX: prop.x,
      cellZ: prop.z,
      rotationDeg: prop.rotation,
      broken: false,
      opened: false,
      model: modelId,
    })
  }

  /** Place the final floor's treasure chest into `group`/`entries` under its
   *  sentinel id: the animated chest GLB, or the theme's own treasure chest,
   *  seated on the chest cell, facing south (+Z) so the open lid shows the inside,
   *  and clickable to open. The lid plays on the DungeonChestOpened broadcast;
   *  the loot the server ejects lands as pickable ground items around it. */
  async function addTreasureChest(
    group: THREE.Group,
    entries: Map<number, PropEntry>,
    chest: [number, number],
    model: string,
    key: string,
    depth: number
  ) {
    const template = await loadPropTemplate(model)
    if (!template) return
    if (key !== builtKey) return
    const m = measureProp(model, template)
    const clone = template.clone()
    clone.position.set(chest[0] + 0.5, m.seatY, chest[1] + 0.5)
    clone.rotation.y = 0
    tagInteractiveProp(clone, TREASURE_CHEST_PROP_ID, 'chest', depth, m, {
      openable: true,
    })
    clone.traverse((o) => {
      if (o instanceof THREE.Mesh) {
        o.castShadow = true
        o.receiveShadow = true
      }
    })
    group.add(clone)
    entries.set(TREASURE_CHEST_PROP_ID, {
      clones: [clone],
      kind: 'chest',
      propId: TREASURE_CHEST_PROP_ID,
      cellX: chest[0],
      cellZ: chest[1],
      rotationDeg: 0,
      broken: false,
      opened: false,
      model,
    })
  }

  /** Stand temple columns round the surface entrance. */
  async function addEntranceColumns(
    group: THREE.Group,
    model: string,
    { spots, height }: { spots: { x: number; z: number }[]; height: number }
  ) {
    const template = await loadPropTemplate(model)
    if (!template || entranceGroup !== group) return
    const tall = height / measureProp(model, template).height
    for (const { x, z } of spots) {
      const clone = template.clone()
      clone.position.set(x, -0.1, z)
      clone.scale.set(ENTRANCE_COLUMN_GIRTH, tall, ENTRANCE_COLUMN_GIRTH)
      tagDecorative(clone)
      group.add(clone)
    }
  }

  function writeDecorMatrix(
    mesh: THREE.InstancedMesh,
    index: number,
    p: Pick<
      EntranceDecorPlacement,
      'x' | 'z' | 'tiltX' | 'yaw' | 'tiltZ' | 'scale'
    >,
    localMatrix: THREE.Matrix4,
    y: number
  ) {
    decorDummy.position.set(p.x, y, p.z)
    decorDummy.rotation.set(p.tiltX, p.yaw, p.tiltZ, 'YXZ')
    decorDummy.scale.setScalar(p.scale)
    decorDummy.updateMatrix()
    decorScratchMatrix.multiplyMatrices(decorDummy.matrix, localMatrix)
    mesh.setMatrixAt(index, decorScratchMatrix)
  }

  const loadOptionalScene = (rel: string): Promise<THREE.Object3D | null> =>
    loadGLB(getObjectModelPath(rel)).then(
      (gltf) => gltf.scene,
      () => null
    )

  async function addEntranceDecor(
    layout: EntranceDecorLayout,
    originX: number,
    entranceY: number,
    originZ: number
  ) {
    const build = ++entranceDecorBuild
    // eslint-disable-next-line svelte/prefer-svelte-reactivity
    const batches = new Map<
      string,
      {
        model: string
        castShadow: boolean
        crystalGlow: boolean
        items: EntranceDecorPlacement[]
      }
    >()
    for (const placement of layout.props) {
      const batchKey = `${placement.model}|${placement.castShadow ? 1 : 0}`
      let batch = batches.get(batchKey)
      if (!batch) {
        batch = {
          model: placement.model,
          castShadow: placement.castShadow,
          crystalGlow: Boolean(placement.crystalGlow),
          items: [],
        }
        batches.set(batchKey, batch)
      } else if (placement.crystalGlow) {
        batch.crystalGlow = true
      }
      batch.items.push(placement)
    }
    const batchList = [...batches.values()]
    const [shellTemplate, ...templates] = await Promise.all([
      layout.shell
        ? loadOptionalScene(layout.shell.model)
        : Promise.resolve(null),
      ...batchList.map((b) => loadOptionalScene(b.model)),
    ])
    if (build !== entranceDecorBuild || !entranceGroup) return

    const group = new THREE.Group()
    group.name = 'dungeonEntranceDecor'
    group.position.set(originX, entranceY, originZ)
    group.visible = entranceVisible

    if (shellTemplate && layout.shell) {
      const shellClone = shellTemplate.clone()
      shellClone.position.set(layout.shell.x, 0, layout.shell.z)
      shellClone.rotation.y = layout.shell.yaw
      tagDecorative(shellClone)
      group.add(shellClone)
    }

    const addInstanced = (
      template: THREE.Object3D,
      items: readonly EntranceDecorPlacement[],
      castShadow: boolean
    ) => {
      template.updateWorldMatrix(true, true)
      const rootInv = template.matrixWorld.clone().invert()
      const partMeshes: { mesh: THREE.Mesh; localMatrix: THREE.Matrix4 }[] = []
      template.traverse((obj) => {
        if (obj instanceof THREE.Mesh) {
          partMeshes.push({
            mesh: obj,
            localMatrix: rootInv.clone().multiply(obj.matrixWorld),
          })
        }
      })
      const groundYs = items.map(
        (p) =>
          terrainHeightManager?.groundYOrNull(originX + p.x, originZ + p.z) ??
          null
      )
      for (const part of partMeshes) {
        const inst = new THREE.InstancedMesh(
          part.mesh.geometry,
          part.mesh.material,
          items.length
        )
        inst.castShadow = castShadow
        inst.receiveShadow = true
        inst.raycast = noopRaycast
        for (let i = 0; i < items.length; i++) {
          const p = items[i]
          const groundY = groundYs[i]
          const yBias = -p.sink - entranceY
          const y = groundY !== null ? groundY + yBias : -p.sink
          writeDecorMatrix(inst, i, p, part.localMatrix, y)
          if (groundY === null) {
            unseatedDecorNodes.push({
              instanced: {
                mesh: inst,
                index: i,
                x: p.x,
                z: p.z,
                tiltX: p.tiltX,
                yaw: p.yaw,
                tiltZ: p.tiltZ,
                scale: p.scale,
                localMatrix: part.localMatrix,
              },
              worldX: originX + p.x,
              worldZ: originZ + p.z,
              yBias,
            })
          }
        }
        inst.instanceMatrix.needsUpdate = true
        inst.computeBoundingSphere()
        group.add(inst)
      }
    }

    for (let i = 0; i < batchList.length; i++) {
      const template = templates[i]
      if (!template) continue
      const batch = batchList[i]
      if (batch.crystalGlow) applyCrystalGlow(template)
      addInstanced(template, batch.items, batch.castShadow)
    }

    entranceLightPositions = layout.lights.map((spot) => {
      const worldX = originX + spot.x
      const worldZ = originZ + spot.z
      const groundY =
        terrainHeightManager?.groundYOrNull(worldX, worldZ) ?? null
      const pos = new THREE.Vector3(
        worldX,
        (groundY ?? entranceY) + spot.flameY,
        worldZ
      )
      if (groundY === null) {
        unseatedDecorNodes.push({
          lightPos: pos,
          worldX,
          worldZ,
          yBias: spot.flameY,
        })
      }
      return pos
    })

    entranceDecorGroup = group
    root.add(group)
  }

  /** The theme's column drawn over each 2×2 hall pillar. */
  async function addHallColumns(
    group: THREE.Group,
    layout: DungeonFloorLayout,
    model: string
  ) {
    if (!layout.pillars?.length) return
    const template = await loadPropTemplate(model)
    if (!template) return
    for (const [x, z] of layout.pillars) {
      const clone = template.clone()
      clone.position.set(x + 1, 0, z + 1)
      clone.scale.set(HALL_COLUMN_GIRTH, 1, HALL_COLUMN_GIRTH)
      tagDecorative(clone)
      group.add(clone)
    }
  }

  async function addMineRailCurves(
    group: THREE.Group,
    corners: MineRailCorner[],
    stale: () => boolean
  ): Promise<THREE.BufferGeometry | null> {
    if (corners.length === 0) return null
    const template = await loadPropTemplate(themedModel('mine_rail'))
    if (!template || stale()) return null
    const mesh = buildMineRailCurvesMesh(template, corners)
    if (!mesh) return null
    tagDecorative(mesh, false)
    group.add(mesh)
    return mesh.geometry
  }

  /** Load + seat a kind's broken-debris variant (single, cell-centered) clone.
   *  Returns null if the variant is missing, the GLB fails to load, or the floor
   *  changed mid-load. Shared by the initial build and the live swap. */
  async function buildBrokenClone(
    kind: string,
    cellX: number,
    cellZ: number,
    rotationDeg: number,
    key: string
  ): Promise<THREE.Object3D | null> {
    const variantId = BROKEN_VARIANT[kind] && themedModel(BROKEN_VARIANT[kind])
    const template = variantId ? await loadPropTemplate(variantId) : null
    if (!template) return null
    if (key !== builtKey) return null
    const m = measureProp(variantId, template)
    const clone = template.clone()
    clone.position.set(cellX + 0.5, m.seatY, cellZ + 0.5)
    clone.rotation.y = (rotationDeg * Math.PI) / 180
    tagDecorative(clone)
    return clone
  }

  /** Place a prop's debris variant into `group`/`entries` (already broken at load). */
  async function addBrokenProp(
    group: THREE.Group,
    entries: Map<number, PropEntry>,
    index: number,
    prop: DungeonFloorLayout['props'][number],
    key: string
  ) {
    const clone = await buildBrokenClone(
      prop.kind,
      prop.x,
      prop.z,
      prop.rotation,
      key
    )
    if (!clone) return
    group.add(clone)
    entries.set(index, {
      clones: [clone],
      kind: prop.kind,
      propId: index,
      cellX: prop.x,
      cellZ: prop.z,
      rotationDeg: prop.rotation,
      broken: true,
    })
  }

  /**
   * Async-load and place the floor's decorative props. The dungeon-extras GLBs
   * are authored at world scale, XZ-centered with their base at Y=0, so they
   * only need seating + the cell-center offset. Props already broken (per the
   * server snapshot) render as debris directly. Committed only if the floor is
   * still current — depth/dungeon can change across the awaits; `key` is the
   * builtKey snapshot taken when the build started.
   */
  async function buildProps(
    layout: DungeonFloorLayout,
    key: string,
    depth: number
  ) {
    const specs = layout.props ?? []
    if (specs.length === 0 && !layout.chest) return
    // A newer build of the same floor (a maze variant swapped in mid-load)
    // must win, even when this one's loads finish last.
    const build = ++propsBuild
    const stale = () => key !== builtKey || build !== propsBuild

    const group = new THREE.Group()
    group.position.set(
      dungeonManager.originX,
      dungeonManager.floorY(depth),
      dungeonManager.originZ
    )
    const entries = new Map<number, PropEntry>()
    const torchPositions: THREE.Vector3[] = []
    const builtCarts: RailCartState[] = []

    const grid = dungeonManager.consts.grid
    const { corners: railCorners, tracks: railTracks } = buildFloorRailData(
      layout,
      grid
    )
    const carvedAt = (x: number, z: number) =>
      x >= 0 && x < grid && z >= 0 && z < grid && layout.carved[x + z * grid]
    const broken = dungeonManager.brokenPropsForDepth(depth)

    for (let index = 0; index < specs.length; index++) {
      const prop = specs[index]
      if (prop.kind === 'cave_crystal') continue
      if (broken.has(index) && isBreakable(prop.kind)) {
        await addBrokenProp(group, entries, index, prop, key)
      } else {
        await addNormalProp(
          group,
          entries,
          index,
          prop,
          key,
          depth,
          carvedAt,
          torchPositions,
          railTracks,
          builtCarts
        )
      }
      if (stale()) return // floor changed mid-load — abandon
    }

    const theme = dungeonCaveTheme(dungeonManager.dungeonId ?? '', depth)
    const [, , railCurveGeo] = await Promise.all([
      layout.chest &&
        addTreasureChest(
          group,
          entries,
          layout.chest,
          theme.treasureChest ?? CHEST_ANIMATED_ID,
          key,
          depth
        ),
      theme.hallColumn && addHallColumns(group, layout, theme.hallColumn),
      addMineRailCurves(group, railCorners, stale),
    ])

    if (stale()) {
      railCurveGeo?.dispose()
      return
    }
    clearProps()
    railCurveGeometry = railCurveGeo
    const caveCrystals = buildCaveCrystals(specs)
    group.add(...caveCrystals.meshes)
    caveGlowPositions = [
      ...caveCrystals.glows,
      ...teleportCrystalGroup.children.map(
        ({ position: { x, z } }) => new THREE.Vector3(x, 1.8, z)
      ),
    ].map((p) => p.add(group.position))
    // Move the freshly built clones into the stable props group, matching its
    // offset to the temp group's so world positions are preserved.
    propsGroup.position.copy(group.position)
    while (group.children.length) propsGroup.add(group.children[0])
    propEntries = entries
    wallPosts = [...entries.values()]
      .filter((e) => e.kind === 'mine_timber_post')
      .map((e) => postFade(e.clones[0]))
    railCarts = builtCarts
    wallTorchPositions = torchPositions
    refreshCrystalGlow(depth)
    // Catch any breaks/opens that landed while the GLBs were loading. Chests
    // already open at build time snap to the open pose (no entrance swing).
    reconcileBrokenProps(depth, key)
    reconcileOpenedProps(depth, key, true)
    reconcileTreasureChest(true)
  }

  function refreshCrystalGlow(depth: number) {
    const clusters = [...propEntries.values()]
      .filter((e) => e.kind === 'mine_crystal_cluster' && !e.broken)
      .map(
        ({ clones: [c] }) =>
          new THREE.Vector3(
            dungeonManager.originX + c.position.x,
            dungeonManager.floorY(depth) + CRYSTAL_GLOW_RISE * c.scale.y,
            dungeonManager.originZ + c.position.z
          )
      )
    crystalGlowPositions = [...clusters, ...caveGlowPositions]
  }

  /** Swap every prop the server says is broken but that's still rendered
   *  whole; mined ones sink to a low, unclickable stub. */
  function reconcileBrokenProps(depth: number, key: string) {
    if (key !== builtKey) return
    const broken = dungeonManager.brokenPropsForDepth(depth)
    let mined = false
    for (const index of broken) {
      const entry = propEntries.get(index)
      if (!entry || entry.broken) continue
      if (MINABLE_PROP_KINDS.has(entry.kind)) {
        entry.broken = true
        for (const c of entry.clones) {
          c.scale.y *= MINED_STUB_HEIGHT
          delete c.userData.propMinable
          delete c.userData.hoverName
          tagDecorative(c)
        }
        mined = true
      } else {
        void swapPropToBroken(index, key)
      }
    }
    if (mined) refreshCrystalGlow(depth)
  }

  /** Replace one prop's whole-model clones with its broken debris variant. */
  async function swapPropToBroken(index: number, key: string) {
    const entry = propEntries.get(index)
    if (!entry || entry.broken || !isBreakable(entry.kind)) return
    entry.broken = true // claim before the await so a re-run won't double-swap
    const clone = await buildBrokenClone(
      entry.kind,
      entry.cellX,
      entry.cellZ,
      entry.rotationDeg,
      key
    )
    if (!clone) return
    for (const c of entry.clones) propsGroup.remove(c)
    propsGroup.add(clone)
    entry.clones = [clone]
  }

  /** Play the lid-open animation on every chest the server says is open but
   *  that's still rendered shut. `instant` jumps straight to the open pose (for
   *  chests already open when the floor builds); otherwise the lid animates. */
  function reconcileOpenedProps(depth: number, key: string, instant: boolean) {
    if (key !== builtKey) return
    const opened = dungeonManager.openedPropsForDepth(depth)
    for (const index of opened) {
      const entry = propEntries.get(index)
      if (entry && entry.kind === 'chest' && !entry.opened) {
        openChest(entry, instant)
      }
    }
  }

  /** Play (or snap) the treasure chest's lid-open pose once this session has
   *  seen its DungeonChestOpened broadcast. */
  function reconcileTreasureChest(instant: boolean) {
    const entry = propEntries.get(TREASURE_CHEST_PROP_ID)
    if (entry && dungeonManager.treasureChestOpened) openChest(entry, instant)
  }

  /** Start (or snap to the end of) a chest's lid-open animation. Each chest gets
   *  its own mixer bound to its clone; the shared clip animates the `chest_lid`
   *  node, so cloning by name resolves correctly. The coins the chest spills are
   *  spawned server-side as a pickable ground item, rendered by the ground-item
   *  layer — not here. */
  function openChest(entry: PropEntry, instant: boolean) {
    if (entry.opened) return
    const clone = entry.clones[0]
    if (!clone) return
    entry.opened = true
    const clip = entry.model && chestOpenClips.get(entry.model)
    if (clip) {
      const mixer = new THREE.AnimationMixer(clone)
      const action = mixer.clipAction(clip)
      action.loop = THREE.LoopOnce
      action.clampWhenFinished = true // hold the lid open after the clip ends
      action.play()
      if (instant) mixer.setTime(clip.duration) // already-open: skip the swing
      propMixers.push(mixer)
    }
  }

  /** Cache the up-shaft sub-group's meshes + world AABB for the fade pass.
   *  `localAABB` is the group-local box from buildDungeonFloorGroup. */
  function cacheUpShaft(group: THREE.Group, localAABB: THREE.Box3) {
    const upGroup = group.getObjectByName(UP_SHAFT_GROUP_NAME)
    if (!upGroup) return
    upShaftAABB = localAABB.clone().translate(group.position)
    upGroup.traverse((obj) => {
      if (!(obj instanceof THREE.Mesh)) return
      const idx = obj.userData.textureIndex as number
      upShaftMeshes.push({
        mesh: obj,
        base: obj.material as THREE.Material,
        ghost: getGhostHousingMaterial(idx),
      })
    })
  }

  /** Cache wall meshes and world bounds after positioning the floor. */
  function cacheWallRuns(group: THREE.Group, runs: WallRun[]) {
    for (const r of runs) {
      const idx = r.mesh.userData.textureIndex as number
      wallRuns.push({
        mesh: r.mesh,
        ghostMesh: r.ghostMesh,
        weathering: r.weathering,
        base: r.mesh.material,
        ghost: getGhostHousingMaterial(idx),
        aabb: r.localAABB.clone().translate(group.position),
        fadeGroup: r.fadeGroup,
      })
    }
  }

  function clearEntranceGroup() {
    entranceDecorBuild++
    unseatedDecorNodes = []
    dirtyDecorMeshes.length = 0
    entranceLightPositions = []
    if (entranceDecorGroup) {
      root.remove(entranceDecorGroup)
      for (const child of [...entranceDecorGroup.children]) {
        entranceDecorGroup.remove(child)
        if (child instanceof THREE.InstancedMesh) {
          // Shared GLB geometry/material belong to gltfCache; dispose only instance buffers.
          child.dispose()
        } else {
          disposeObjectTree(child)
        }
      }
      entranceDecorGroup = null
    }
    if (entranceGroup) {
      root.remove(entranceGroup)
      disposeDungeonGroup(entranceGroup)
      entranceGroup = null
      entranceDoors = []
      doorOpenAmount = 0
      entranceVisible = false
    }
  }

  /** Write the current eased open fraction (doorOpenAmount) to both entrance
   *  door leaves' hinge rotation. Shared by the per-frame swing and the
   *  snap-to-store on (re)appear. */
  function applyDoorRotation() {
    for (const leaf of entranceDoors)
      leaf.pivot.rotation.y =
        leaf.closedAngle + (leaf.openAngle - leaf.closedAngle) * doorOpenAmount
  }

  // ── Passability debug overlay (red wireframe on blocked cell edges) ──
  // Shares the `/passability` toggle with the housing overlay so one
  // command shows blocked edges everywhere. Draws the floor whose shaft the
  // player is on (the entry shaft lives in floor 1, hence Math.max(1, depth)).
  const debugPassGroup = new THREE.Group()
  debugPassGroup.name = 'dungeonPassabilityDebug'
  debugPassGroup.visible = false
  root.add(debugPassGroup)
  const debugLineMaterial = new THREE.LineBasicMaterial({ color: 0xff0000 })

  function clearDebugPass() {
    while (debugPassGroup.children.length > 0) {
      const child = debugPassGroup.children[0]
      debugPassGroup.remove(child)
      if (child instanceof THREE.LineSegments) child.geometry.dispose()
    }
  }

  function rebuildDebugPass() {
    clearDebugPass()
    if (!debugPassGroup.visible || !dungeonManager.active) return
    const floorLevel = dungeonManager.passabilityFloor(
      Math.max(1, $currentDungeonDepth)
    )
    const f = dungeonManager.floorPassabilityCells(floorLevel)
    if (!f) return

    const verts: number[] = []
    pushPassabilityEdges(
      verts,
      f.cells,
      f.width,
      f.depth,
      f.originX,
      f.originZ,
      f.yBase
    )
    if (verts.length > 0) {
      const geo = new THREE.BufferGeometry()
      geo.setAttribute('position', new THREE.Float32BufferAttribute(verts, 3))
      const lines = new THREE.LineSegments(geo, debugLineMaterial)
      lines.frustumCulled = false
      debugPassGroup.add(lines)
    }
  }

  // Toggle + re-draw on dungeon/depth change. rebuildDebugPass early-outs
  // when hidden, so this is free while the overlay is off.
  $effect(() => {
    debugPassGroup.visible = $passabilityDebugVisible
    void $currentDungeonId
    void $currentDungeonDepth
    rebuildDebugPass()
  })

  // Surface entrance structure (descending stairs + pit walls). The geometry
  // depends only on the dungeon id, so it's built once per dungeon and only
  // its visibility tracks depth: shown at depth 0, hidden underground where
  // the floor group owns the shaft (rendering both would z-fight).
  $effect(() => {
    const id = $currentDungeonId
    const depth = $currentDungeonDepth
    if ((id ?? '') !== entranceKey) {
      entranceKey = id ?? ''
      clearEntranceGroup()
      if (id) {
        const first = dungeonManager.layoutAt(1)
        if (first) {
          const c = dungeonManager.consts
          const { entrance } = dungeonCaveTheme(id, 1)
          const decor = buildEntranceDecorLayout(id, first.upShaft, c)
          const built = buildDungeonEntranceGroup(
            first.upShaft,
            {
              grid: c.grid,
              wallHeight: c.wallHeight,
              floorHeight: c.floorHeight,
              shaftW: c.shaftW,
              shaftLen: c.shaftLen,
            },
            entrance,
            Boolean(decor?.shell)
          )
          entranceGroup = built.group
          if (entrance && built.colonnade)
            void addEntranceColumns(
              built.group,
              entrance.column,
              built.colonnade
            )
          entranceDoors = built.doors
          doorOpenAmount = 0
          for (const leaf of built.doors)
            leaf.pivot.rotation.y = leaf.closedAngle
          entranceGroup.position.set(
            dungeonManager.originX,
            dungeonManager.entrancePos!.y,
            dungeonManager.originZ
          )
          root.add(entranceGroup)
          if (decor) {
            void addEntranceDecor(
              decor,
              dungeonManager.originX,
              dungeonManager.entrancePos!.y,
              dungeonManager.originZ
            )
          }
        }
      }
    }
    if (entranceGroup) {
      const showEntrance = depth === 0
      if (showEntrance && !entranceVisible) {
        // The surface entrance just (re)appeared — returning to the surface
        // after a respawn/teleport reuses this group without a rebuild. Snap
        // the door visual to the live open/shut state so a stale open angle
        // can't linger while collision (entranceBlocksMovement) treats it as
        // shut, which would look open but block the player from descending.
        doorOpenAmount = dungeonManager.isDoorOpen(
          ENTRANCE_DOOR_DEPTH,
          ENTRANCE_DOOR_ID
        )
          ? 1
          : 0
        applyDoorRotation()
      }
      entranceVisible = showEntrance
      entranceGroup.visible = showEntrance
      if (entranceDecorGroup) entranceDecorGroup.visible = showEntrance
    }
  })

  $effect(() => {
    const id = $currentDungeonId
    const depth = $currentDungeonDepth
    const key = id && depth >= 1 ? `${id}:${depth}` : ''
    const layoutRevision = $dungeonLayoutRevision
    if (layoutRevision !== builtLayoutRevision)
      builtLayoutRevision = layoutRevision
    else if (key === builtKey) return
    builtKey = key
    clearGroup()
    if (!key) return

    const layout = dungeonManager.layoutAt(depth)
    if (!layout) return
    const c = dungeonManager.consts
    const built = buildDungeonFloorGroup(
      layout,
      {
        grid: c.grid,
        wallHeight: c.wallHeight,
        floorHeight: c.floorHeight,
        shaftW: c.shaftW,
        shaftLen: c.shaftLen,
      },
      dungeonManager.interiorDoorsAt(depth),
      id!
    )
    currentGroup = built.group
    currentGroup.traverse((o) => {
      if (o.layers.isEnabled(0)) o.layers.enable(REFLECTION_LAYER)
    })
    currentGroup.position.set(
      dungeonManager.originX,
      dungeonManager.floorY(depth),
      dungeonManager.originZ
    )
    root.add(currentGroup)
    const placements = generateDungeonPuddles(layout, c, id!)
    if (placements.length) {
      puddles = new DungeonPuddles(placements, c.wallHeight)
      puddles.group.position.copy(currentGroup.position)
      root.add(puddles.group)
    }
    cacheUpShaft(currentGroup, built.upShaftAABB)
    cacheWallRuns(currentGroup, built.wallRuns)

    // Interior doors: parent the leaves to the door group (same origin as the
    // floor); collision comes from the wasm passability cells.
    interiorDoors = built.doors
    interiorDoorGroup.position.copy(currentGroup.position)
    for (const door of built.doors) {
      for (const leaf of door.leaves) interiorDoorGroup.add(leaf.pivot)
      refreshDoorBox(door)
    }
    addLifts(built.lifts, currentGroup.position)
    addTeleportCrystals(layout, depth, currentGroup.position)
    void buildProps(layout, key, depth)
  })

  // Reconcile prop meshes with the server's broken set whenever it changes
  // (live break broadcast, or the on-entry snapshot arriving after the build).
  $effect(() => {
    void $dungeonPropsRevision
    reconcileBrokenProps($currentDungeonDepth, builtKey)
    reconcileOpenedProps($currentDungeonDepth, builtKey, false)
    reconcileTreasureChest(false)
  })

  // Debug reset (or any backwards authoritative snapshot): rebuild the current
  // floor's props so broken debris and open chest poses return to their normal
  // models.
  $effect(() => {
    const resetRevision = $dungeonPropsResetRevision
    if (resetRevision === lastPropsResetRevision) return
    lastPropsResetRevision = resetRevision
    if (!builtKey) return
    const depth = $currentDungeonDepth
    const layout = dungeonManager.layoutAt(depth)
    if (!layout) return
    void buildProps(layout, builtKey, depth)
  })

  onDestroy(() => {
    clearGroup()
    clearEntranceGroup()
    clearDebugPass()
    debugLineMaterial.dispose()
  })

  /** True once the player is close enough to a pending prop on the current
   *  floor to fire its break/open. */
  function pendingPropReached(
    pending: { depth: number; x: number; z: number },
    depth: number,
    playerX: number,
    playerZ: number,
    range: number
  ): boolean {
    if (depth !== pending.depth) return false
    const dx = playerX - pending.x
    const dz = playerZ - pending.z
    return dx * dx + dz * dz <= range * range
  }

  /** Per-frame: stair-shaft floor transitions + pending prop walk-ups.
   *  `deltaMs` advances the chest lid-open animation. */
  export function update(
    playerX: number,
    playerY: number,
    playerZ: number,
    deltaMs = 0
  ) {
    dungeonManager.updateAutoRegister(playerX, playerZ)
    if (
      entranceVisible &&
      unseatedDecorNodes.length > 0 &&
      terrainHeightManager
    ) {
      dirtyDecorMeshes.length = 0
      let write = 0
      for (let i = 0; i < unseatedDecorNodes.length; i++) {
        const entry = unseatedDecorNodes[i]
        const groundY = terrainHeightManager.groundYOrNull(
          entry.worldX,
          entry.worldZ
        )
        if (groundY === null) {
          unseatedDecorNodes[write++] = entry
          continue
        }
        const y = groundY + entry.yBias
        if ('lightPos' in entry) {
          entry.lightPos.y = y
        } else {
          const inst = entry.instanced
          writeDecorMatrix(inst.mesh, inst.index, inst, inst.localMatrix, y)
          if (!dirtyDecorMeshes.includes(inst.mesh)) {
            dirtyDecorMeshes.push(inst.mesh)
          }
        }
      }
      unseatedDecorNodes.length = write
      for (let i = 0; i < dirtyDecorMeshes.length; i++) {
        const mesh = dirtyDecorMeshes[i]
        mesh.instanceMatrix.needsUpdate = true
        mesh.computeBoundingSphere()
      }
      dirtyDecorMeshes.length = 0
    }
    if (puddles) {
      const impacts = puddles.update(deltaMs / 1000, animatePuddles)
      if (
        !document.hidden &&
        builtKey === `${$currentDungeonId}:${$currentDungeonDepth}`
      ) {
        for (const impact of impacts) {
          const distance = Math.hypot(
            playerX - puddles.group.position.x - impact.x,
            playerY - puddles.group.position.y,
            playerZ - puddles.group.position.z - impact.z
          )
          playDungeonDripSound(distance, impact.seed)
        }
      }
    }

    // Pushed carts speed up toward their synced spot along the rail track and stop dead.
    for (const cart of railCarts) {
      const offset = dungeonManager.cartOffset(cart.depth, cart.propId)
      const targetS = cartTargetS(cart.trackRef, offset)
      if (!cart.roll && cart.currentS === targetS) continue
      const p = cart.clone.position
      if (!cart.roll || cart.roll.toS !== targetS) {
        const distance = Math.abs(targetS - cart.currentS)
        cart.roll = {
          fromS: cart.currentS,
          toS: targetS,
          t: 0,
          duration: Math.max(0.05, distance / cartRollSpeed()),
        }
        if (!document.hidden)
          playCartRollSound(
            cart.roll.duration,
            Math.hypot(
              playerX - propsGroup.position.x - p.x,
              playerZ - propsGroup.position.z - p.z
            )
          )
      }
      const roll = cart.roll
      roll.t += deltaMs / 1000
      const u = Math.min(1, roll.t / roll.duration)
      const e = u * u
      cart.currentS = roll.fromS + (roll.toS - roll.fromS) * e
      const alongX = applyCartPose(
        cart.clone,
        cart.trackRef,
        cart.prop,
        cart.currentS
      )
      if (e >= 1) {
        cart.clone.userData.propAlongX = alongX
        cart.roll = undefined
      }
    }

    for (const lift of lifts) {
      updateLift(lift, 1 - Math.exp(-deltaMs / 90))
      const left = dungeonManager.liftSecondsLeft(lift.depth)
      const running = left > 0
      if (running && !lift.sounding && !document.hidden) {
        const at = lift.lever.position
        playLiftSound(
          left,
          Math.hypot(
            playerX - liftLeverGroup.position.x - at.x,
            playerZ - liftLeverGroup.position.z - at.z
          )
        )
      }
      lift.sounding = running
    }

    // Advance one-shot GLB clips; clamped actions hold their final poses.
    if (propMixers.length > 0) {
      const dt = deltaMs / 1000
      for (const m of propMixers) m.update(dt)
    }

    // (The entrance roof has no proximity hide — it's always shown at depth 0.)

    // Fade the up-shaft stairs to a ghost when they occlude the player.
    if (upShaftAABB && upShaftMeshes.length > 0) {
      const occ = isoCameraOccludesPlayer(
        upShaftAABB,
        playerX,
        playerY,
        playerZ,
        MIN_OCCLUSION_DEPTH
      )
      if (occ !== upShaftOccluded) {
        upShaftOccluded = occ
        for (const m of upShaftMeshes) {
          m.mesh.material = occ ? m.ghost : m.base
        }
      }
    }

    // Walls fade as if a lift's rider stood on this floor, or they would pop
    // back in mid-ride.
    const wallViewY =
      dungeonManager.liftAt($currentDungeonDepth, playerX, playerZ) === null
        ? playerY
        : dungeonManager.floorY($currentDungeonDepth)
    // Fade occluding walls together with their room or corridor corner group.
    fadedWallGroups.clear()
    for (const w of wallRuns) {
      w.occluded = isoCameraOccludesNearPlayer(
        w.aabb,
        playerX,
        wallViewY,
        playerZ,
        WALL_RUN_MIN_OCCLUSION,
        WALL_RUN_OCCLUSION_MARGIN
      )
      if (w.occluded && w.fadeGroup >= 0) fadedWallGroups.add(w.fadeGroup)
    }
    for (const w of wallRuns) {
      const occ = w.occluded || fadedWallGroups.has(w.fadeGroup)
      w.faded = occ
      if (w.weathering) w.weathering.visible = !occ
      if (w.ghostMesh) {
        w.mesh.visible = !occ
        w.ghostMesh.visible = occ
      } else if (occ !== (w.mesh.material === w.ghost)) {
        w.mesh.material = occ ? w.ghost : w.base
      }
    }
    for (const p of wallPosts) {
      if (p.wall === undefined && wallRuns.length > 0)
        p.wall = postWallRun(p.root)
      const occ = !!p.wall?.faded
      for (const m of p.meshes) {
        if (occ !== (m.mesh.material === m.ghost))
          m.mesh.material = occ ? m.ghost : m.base
      }
    }

    // Swing both door leaves toward their click-toggled, server-synced target
    // (~0.35s either way at 60fps). Driven by the door state, not proximity.
    if (entranceDoors.length > 0) {
      const target = dungeonManager.isDoorOpen(
        ENTRANCE_DOOR_DEPTH,
        ENTRANCE_DOOR_ID
      )
        ? 1
        : 0
      doorOpenAmount += (target - doorOpenAmount) * 0.12
      applyDoorRotation()
    }

    // Interior room doors swing toward their server-synced open/shut state
    // (set by click toggles, same ease as the entrance door). Settled doors
    // (the common case) snap and skip, so we don't re-write rotations forever.
    for (const door of interiorDoors) {
      const target = dungeonManager.isDoorOpen(door.depth, door.doorId) ? 1 : 0
      if (door.open !== target) {
        door.open += (target - door.open) * 0.12
        if (Math.abs(target - door.open) < 1e-3) door.open = target
        for (const leaf of door.leaves)
          leaf.pivot.rotation.y =
            leaf.closedAngle + (leaf.openAngle - leaf.closedAngle) * door.open
        refreshDoorBox(door)
      }
      const occ = isoCameraOccludesPlayer(
        door.aabb,
        playerX,
        wallViewY,
        playerZ,
        WALL_RUN_MIN_OCCLUSION
      )
      for (const leaf of door.leaves) {
        if (occ !== (leaf.mesh.material === door.ghost)) {
          leaf.mesh.material = occ ? door.ghost : door.base
        }
      }
    }

    if (!dungeonManager.active) return
    const depth = $currentDungeonDepth

    // Pending prop action: once the player is within range of the clicked
    // prop, hand off to the swing (break), the server (open), or the mining
    // cast. The server validates and broadcasts; visuals follow on receipt.
    // The final-floor treasure chest shares the open walk-up under its
    // sentinel id.
    const pending = dungeonManager.pendingProp
    const range =
      pending?.action === 'push'
        ? CART_PUSH_TRIGGER_RANGE
        : PROP_INTERACT_TRIGGER_RANGE
    if (
      pending &&
      pendingPropReached(pending, depth, playerX, playerZ, range)
    ) {
      const id = dungeonManager.dungeonId!
      const { action, depth: d, propId, x, z } = pending
      dungeonManager.clearPendingProp()
      if (action === 'break') onPropReady?.(id, d, propId, x, z)
      else if (action === 'mine') onMineReady?.(id, d, propId, x, z)
      else if (action === 'push') {
        const cart = railCarts.find((c) => c.propId === propId)?.clone
        if (cart) {
          const at = cart.getWorldPosition(new THREE.Vector3())
          onPushReady?.(id, d, propId, at.x, at.z)
        }
      } else if (propId === TREASURE_CHEST_PROP_ID)
        networkManager.sendOpenDungeonChest(id)
      else networkManager.sendOpenDungeonProp(id, d, propId)
    }
  }

  export function getGroup(): THREE.Group {
    return root
  }

  /** Flame world-positions of the current floor's wall torches, for the players
   *  layer's wall-torch light pool + unified shadow light. Returns the live array
   *  (swapped on rebuild, emptied on exit), so callers must read it per frame
   *  rather than caching it. */
  export function getWallTorchPositions(): THREE.Vector3[] {
    return wallTorchPositions
  }

  export function getEntranceBrazierPositions(): THREE.Vector3[] {
    return entranceVisible
      ? entranceLightPositions
      : NO_ENTRANCE_LIGHT_POSITIONS
  }

  /** World positions of the current floor's crystal cluster glows; live array
   *  like `getWallTorchPositions`. */
  export function getCrystalGlowPositions(): THREE.Vector3[] {
    return crystalGlowPositions
  }

  /**
   * The active floor's group — the click-to-move ground raycast target while
   * underground. Returns ONLY the current floor (its walkable slab + up/down
   * shaft stairs; the wall runs inside it are already non-pickable), NOT the
   * whole dungeon `root`. The root's sibling groups — the surface entrance
   * shell (hidden underground but, since THREE's raycaster does not skip
   * invisible objects, still pickable; its walls/roof sit well above the floor),
   * its swing doors, decorative props and debug overlays — would otherwise
   * intercept a click meant for the floor near the stairs and resolve it to a
   * bogus cell up at the entrance, sending the player back up. Touches the
   * dungeon stores so the binding refreshes on enter/exit and floor change.
   */
  export function getFloorGroup(): THREE.Group | null {
    void $currentDungeonId
    void $currentDungeonDepth
    return currentGroup
  }

  /** Raycast targets for clicking breakable props (barrels/crates). Only the
   *  breakable clones have raycast enabled, so chests/debris won't intercept. */
  export function getPropMeshes(): THREE.Object3D[] {
    return [propsGroup, liftLeverGroup, teleportCrystalGroup]
  }

  /**
   * Click raycast targets for the dungeon doors: the entrance doors at depth 0
   * (where the entrance is shown), and the interior room doors underground.
   * Reads the dungeon stores so the GameScene prop re-evaluates on enter/exit
   * and depth change.
   */
  export function getDoorMeshes(): THREE.Object3D[] {
    void $currentDungeonId
    if ($currentDungeonDepth === 0)
      return entranceDoors.map((leaf) => leaf.pivot)
    return interiorDoors.flatMap((door) => door.leaves.map((l) => l.pivot))
  }
</script>

<T is={root} />

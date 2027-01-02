import { Vector2, Raycaster } from 'three'
import * as THREE from 'three'
import { get } from 'svelte/store'
import { myFishing } from '../stores/fishingStore'
import { showAllGroundItemLabels } from '../stores/gameStore'
import { instrumentPanelVisible } from '../stores/instrumentStore'
import { pointInRect } from '../stores/dragStore'
import { sprintRequested } from '../stores/movementSettings'
import { pickupKeyCode } from '../stores/pickupSettings'
import { isTypingTarget } from '../utils/dom'
import { setupCanvasDragMove } from './canvasDragMove'
import {
  max_cast_distance_m,
  min_fishable_depth_m,
} from '../wasm/onlinerpg_shared'
import type { Position } from '../utils/movementUtils'
import type { WallDirection } from '../utils/house-geometry'

function isAltKeyCode(code: string): boolean {
  return code === 'AltLeft' || code === 'AltRight'
}

function isObjectVisible(obj: THREE.Object3D): boolean {
  for (let node: THREE.Object3D | null = obj; node; node = node.parent) {
    if (!node.visible) return false
  }
  return true
}

function hasAncestorBridge(obj: THREE.Object3D | null): boolean {
  for (let o = obj; o; o = o.parent) {
    if (o.userData?.objectKind === 'bridge') return true
  }
  return false
}

/** Walk up the parent chain to the first object carrying `key` in userData. */
export function findAncestorWithUserData(
  obj: THREE.Object3D | null,
  key: string
): THREE.Object3D | null {
  for (let o = obj; o; o = o.parent) {
    if (o.userData?.[key] != null) return o
  }
  return null
}

// Ignore exterior walls when walking inside a house.
function isHouseWall(obj: THREE.Object3D | null): boolean {
  return (
    findAncestorWithUserData(obj, 'housingSurface')?.userData.housingSurface ===
    'wall'
  )
}

function withinCastRange(hit: THREE.Vector3, player: Position): boolean {
  const dx = hit.x - player.x
  const dz = hit.z - player.z
  const max = max_cast_distance_m()
  return dx * dx + dz * dz <= max * max
}

// Indexed triangles and offset rays share the same pose for a single pick.
function withPickPose<T>(roots: THREE.Object3D[], pick: () => T): T {
  const restore: (() => void)[] = []
  function prepare(object: THREE.Object3D) {
    const mesh = object as THREE.SkinnedMesh
    if (!mesh.isSkinnedMesh) return
    const getPosition = mesh.getVertexPosition
    const own = Object.hasOwn(mesh, 'getVertexPosition')
    let vertices: Float64Array | undefined
    let ready: Uint8Array
    mesh.getVertexPosition = function (index, target) {
      if (!vertices) {
        const count = mesh.geometry.attributes.position.count
        vertices = new Float64Array(count * 3)
        ready = new Uint8Array(count)
      }
      if (ready[index]) return target.fromArray(vertices, index * 3)
      getPosition.call(mesh, index, target)
      target.toArray(vertices, index * 3)
      ready[index] = 1
      return target
    }
    restore.push(() => {
      if (own) mesh.getVertexPosition = getPosition
      else Reflect.deleteProperty(mesh, 'getVertexPosition')
    })
  }
  try {
    for (const root of roots) root.traverse(prepare)
    return pick()
  } finally {
    for (let i = restore.length - 1; i >= 0; i--) restore[i]()
  }
}

function monsterFilter(context: PickMonstersContext, seen?: Set<string>) {
  return (mesh: THREE.Object3D) => {
    const id = mesh.userData.monsterId as string | undefined
    return !id || (!seen?.has(id) && !context.isMonsterGone(id))
  }
}

const CLICK_RAY_OFFSETS = [
  { dx: 0, dy: 0 },
  { dx: 0, dy: -10 }, // Screen coordinates: -y is up
  { dx: 10, dy: 0 },
  { dx: 0, dy: 10 },
  { dx: -10, dy: 0 },
]

const STAIR_CLICK_RAY_OFFSETS = [
  { dx: 0, dy: 0 },
  { dx: 0, dy: -14 },
  { dx: 14, dy: 0 },
  { dx: 0, dy: 14 },
  { dx: -14, dy: 0 },
  { dx: 10, dy: -10 },
  { dx: 10, dy: 10 },
  { dx: -10, dy: 10 },
  { dx: -10, dy: -10 },
]

/** Catalog objects whose click opens a dialog; set as `userData.objectClickKind`. */
export type ObjectClickKind =
  | 'altar'
  | 'notice_board'
  | 'mailbox'
  | 'watch_rack'

export type ClickIntent =
  | { type: 'attack_monster'; monsterId: string }
  | {
      type: 'toggle_door'
      houseId: string
      roomIndex: number
      wallDir: WallDirection
      segmentIndex: number
      position: Position
      isWindow?: boolean
    }
  | {
      type: 'toggle_dungeon_door'
      depth: number
      doorId: number
      position: Position
    }
  | {
      type: 'interact_object'
      objectId: number
      objectType: string
      interaction: string
      position: Position
      rotation: number
      interactOffset?: Position
    }
  | {
      type: 'pickup_ground_item'
      instanceId: number
      position: Position
    }
  | {
      /** Clicked an offering altar: asks the server what it would take. */
      type: 'altar'
      objectId: number
      position: Position
    }
  | {
      type: 'notice_board'
      objectId: number
      position: Position
    }
  | {
      type: 'mailbox'
      objectId: number
      position: Position
    }
  | {
      /** The watch house rack a day recruit draws lent gear from. */
      type: 'watch_rack'
      objectId: number
      position: Position
    }
  | {
      type: 'object_door'
      objectId: number
      /** Door index of the clicked leaf: 0 is the entrance, side doors follow. */
      door: number
      position: Position
    }
  | {
      /** Clicked someone's tip hat: opens the tip dialog once in range. */
      type: 'tip_hat'
      hatId: number
      position: Position
    }
  | {
      /** Clicked a laid-out stall: opens a trade with its owner. */
      type: 'stall'
      stallId: number
      position: Position
    }
  | {
      /** Clicked a served plate: eaten in place when sitting at its chair. */
      type: 'meal'
      mealId: number
      position: Position
    }
  | {
      type: 'interact_npc'
      playerId: number
      position: Position
    }
  | {
      type: 'break_prop'
      entranceId: string
      depth: number
      propId: number
      position: Position
    }
  | {
      type: 'open_prop'
      entranceId: string
      depth: number
      propId: number
      position: Position
    }
  | {
      type: 'mine_prop'
      entranceId: string
      depth: number
      propId: number
      position: Position
    }
  | {
      /** `position` is the cart's center; it rolls along X or Z. */
      type: 'push_cart'
      entranceId: string
      depth: number
      propId: number
      position: Position
      alongX: boolean
    }
  | {
      /** A lift's lever; `depth` is the lift's upper floor. */
      type: 'pull_lift'
      entranceId: string
      depth: number
      position: Position
    }
  | {
      /** A teleport crystal; `depth` is the upper of its two floors. */
      type: 'use_crystal'
      entranceId: string
      depth: number
      position: Position
    }
  | {
      type: 'move_to_ground'
      position: Position
      sprinting: boolean
    }
  | {
      /** Rod equipped + clicked point is underwater terrain: cast, don't walk. */
      type: 'cast_fishing'
      position: Position
    }
  | { type: 'none' }

export type AttackMonsterIntent = Extract<
  ClickIntent,
  { type: 'attack_monster' }
>

export interface PickMonstersContext {
  camera: THREE.Camera
  monsterMeshes: THREE.Object3D[]
  monsterHoverMeshes?: THREE.Object3D[]
  isMonsterGone: (monsterId: string) => boolean
}

export function pickNextMonsterTarget(
  candidates: readonly AttackMonsterIntent[],
  currentTargetId: string | null
): AttackMonsterIntent | null {
  if (candidates.length === 0) return null
  if (!currentTargetId || candidates.length === 1) return candidates[0]
  if (!candidates.some((c) => c.monsterId === currentTargetId)) {
    return candidates[0]
  }
  const ordered = [...candidates].sort((a, b) =>
    a.monsterId < b.monsterId ? -1 : a.monsterId > b.monsterId ? 1 : 0
  )
  const index = ordered.findIndex((c) => c.monsterId === currentTargetId)
  return ordered[(index + 1) % ordered.length]
}

export interface RaycastContext {
  groundOnly?: boolean
  movementOnly?: boolean
  camera: THREE.Camera
  monsterMeshes: THREE.Group[]
  npcMeshes: THREE.Object3D[]
  doorMeshes: THREE.Object3D[]
  objectMeshes: THREE.Object3D[]
  /** Breakable dungeon props (barrels/crates). Clicked from any range — the
   *  player walks up before the break fires. */
  propMeshes: THREE.Object3D[]
  groundItemMeshes: THREE.Object3D[]
  tipHatMeshes: THREE.Object3D[]
  stallMeshes: THREE.Object3D[]
  mealMeshes: THREE.Object3D[]
  groundMeshes: THREE.Object3D[]
  playerPosition: Position
  /** Gates house door clicks to the door's own floor (0 = ground/outdoors). */
  playerVisualFloorLevel: number
  isMonsterGone: (monsterId: string) => boolean
  /** Rod in the main hand and standing on castable ground (surface, not a
   *  dungeon or upper house floor) — water clicks become casts. */
  canCastFishing?: boolean
  fishingTargeting?: boolean
  /** Baked water surface height at a world XZ (sea level where none). Lets a
   *  cast fire over rivers, whose beds sit above sea level, not just ocean. */
  waterSurfaceAt?: (x: number, z: number) => number
  resolveHousingStairTarget?: (
    floorLevel: number,
    x: number,
    y: number,
    z: number,
    stairFloor: number
  ) => Position | null
}

/** What the cursor is over: a placed object carrying display text (e.g. a
 *  signpost), an interactable prop carrying a display name (tip hat, stall,
 *  chest), a ground item, a monster, or a remote player (NPC or not).
 *  A 'name' position is the ground point under the prop's footprint center;
 *  the label floats `labelY` above it and the ring drapes around it. */
export type HoverTarget =
  | { kind: 'text'; position: Position; text: string }
  | {
      kind: 'name'
      position: Position
      text: string
      labelY: number
      ringRadius: number
      floorLevel: number
      /** Ring drape amplitude override; 0 for a thing on a table top. */
      drape?: number
    }
  | { kind: 'groundItem'; instanceId: number }
  | { kind: 'monster'; monsterId: string }
  | { kind: 'player'; playerId: number }

/** Stable identity for a hover target, used to dedupe store writes. */
export function hoverTargetKey(target: HoverTarget | null): string | null {
  if (!target) return null
  switch (target.kind) {
    case 'text':
      return `text:${target.text}@${target.position.x.toFixed(1)},${target.position.z.toFixed(1)}`
    case 'name':
      return `name:${target.text}@${target.position.x.toFixed(1)},${target.position.z.toFixed(1)}`
    case 'groundItem':
      return `item:${target.instanceId}`
    case 'monster':
      return `monster:${target.monsterId}`
    case 'player':
      return `player:${target.playerId}`
  }
}

/** Inputs for the pointermove hover raycast. `monsterMeshes` and
 *  `playerMeshes` should be the invisible hover proxies, not the skinned
 *  models — this runs at ~20 Hz. */
export interface HoverContext {
  camera: THREE.Camera
  objectMeshes: THREE.Object3D[]
  tipHatMeshes: THREE.Object3D[]
  stallMeshes: THREE.Object3D[]
  mealMeshes: THREE.Object3D[]
  propMeshes: THREE.Object3D[]
  groundItemMeshes: THREE.Object3D[]
  monsterMeshes: THREE.Object3D[]
  playerMeshes: THREE.Object3D[]
  /** False when the target can't be named right now (corpse, item mid-pickup):
   *  it occludes nothing and the ray looks past it. */
  isHoverable: (target: HoverTarget) => boolean
  /** Live display name for a player id (a stall's owner), or null if unknown. */
  ownerName: (playerId: number) => string | null
}

export function movementInput(keys: ReadonlySet<string>) {
  const forward =
    Number(keys.has('KeyW') || keys.has('ArrowUp')) -
    Number(keys.has('KeyS') || keys.has('ArrowDown'))
  const turn =
    Number(keys.has('KeyD') || keys.has('ArrowRight')) -
    Number(keys.has('KeyA') || keys.has('ArrowLeft'))
  return forward === 0 && turn === 0 ? null : { forward, turn }
}

class InputHandler {
  private keysPressed = new Set<string>()
  private _interactJustPressed = false
  private _pickupJustPressed = false
  private _hoverRaycaster = new Raycaster()
  private _clickRaycaster = new Raycaster()
  private readonly _rayNDC = new Vector2()
  private readonly _hoverWorldPos = new THREE.Vector3()
  private readonly _fallbackGroundPlane = new THREE.Plane()
  private readonly _fallbackGroundPoint = new THREE.Vector3()
  private readonly _fallbackGroundNormal = new THREE.Vector3(0, 1, 0)

  constructor() {
    // A key held since before the bite stays in keysPressed (no new keydown
    // fires), and held S walks backward — aborting the session server-side.
    myFishing.subscribe((f) => {
      if (f.phase === 'bite' || f.phase === 'fight') {
        this.clearTransientInput()
      }
    })
    instrumentPanelVisible.subscribe(() => this.clearTransientInput())
    pickupKeyCode.subscribe(() => (this._pickupJustPressed = false))
  }

  get hasKeysPressed(): boolean {
    return this.getMovementInput() !== null
  }

  get isSprintRequested(): boolean {
    return sprintRequested(
      this.keysPressed.has('ShiftLeft') || this.keysPressed.has('ShiftRight')
    )
  }

  clearTransientInput() {
    this.keysPressed.clear()
    this._interactJustPressed = false
    this._pickupJustPressed = false
    showAllGroundItemLabels.set(false)
  }

  consumePickup(): boolean {
    const pressed = this._pickupJustPressed
    this._pickupJustPressed = false
    return pressed
  }

  /** Returns true once per E key press, then resets. */
  consumeInteract(): boolean {
    if (this._interactJustPressed) {
      this._interactJustPressed = false
      return true
    }
    return false
  }

  getMovementInput(): { forward: number; turn: number } | null {
    return movementInput(this.keysPressed)
  }

  private setRayFromEvent(
    raycaster: Raycaster,
    event: MouseEvent,
    rect: DOMRect,
    camera: THREE.Camera,
    dx = 0,
    dy = 0
  ) {
    this._rayNDC.set(
      ((event.clientX - rect.left + dx) / rect.width) * 2 - 1,
      -((event.clientY - rect.top + dy) / rect.height) * 2 + 1
    )
    raycaster.setFromCamera(this._rayNDC, camera)
  }

  private raycastWithOffsets<T>(
    event: MouseEvent,
    rect: DOMRect,
    camera: THREE.Camera,
    meshes: THREE.Object3D[],
    resolve: (hits: THREE.Intersection[]) => T | null,
    accept?: (mesh: THREE.Object3D) => boolean
  ): T | null {
    let targets = accept ? meshes.filter(accept) : meshes
    if (!targets.length) return null
    return withPickPose(targets, () => {
      const hits: THREE.Intersection[] = []
      for (const { dx, dy } of CLICK_RAY_OFFSETS) {
        this.setRayFromEvent(this._clickRaycaster, event, rect, camera, dx, dy)
        hits.length = 0
        this._clickRaycaster.intersectObjects(targets, true, hits)
        if (!hits.length) continue
        const result = resolve(hits)
        if (result !== null) return result
        if (accept) targets = targets.filter(accept)
        if (!targets.length) break
      }
      return null
    })
  }

  private raycastHousingStair(
    event: MouseEvent,
    rect: DOMRect,
    context: RaycastContext
  ): Position | null {
    if (!context.resolveHousingStairTarget) return null
    const stairs: THREE.Object3D[] = []
    for (const root of context.groundMeshes) {
      root.traverse((object) => {
        if (object.userData.housingStairFloor != null) stairs.push(object)
      })
    }
    if (!stairs.length) return null
    for (const offset of STAIR_CLICK_RAY_OFFSETS) {
      this.setRayFromEvent(
        this._clickRaycaster,
        event,
        rect,
        context.camera,
        offset.dx,
        offset.dy
      )
      const hits = this._clickRaycaster.intersectObjects(stairs, true)
      for (const hit of hits) {
        const stair = findAncestorWithUserData(hit.object, 'housingStairFloor')
        if (!stair) continue
        const target = context.resolveHousingStairTarget(
          context.playerVisualFloorLevel,
          hit.point.x,
          hit.point.y,
          hit.point.z,
          stair.userData.housingStairFloor as number
        )
        if (target) return target
      }
    }
    return null
  }

  /** Remote players only participate in right-click picking. */
  pickPlayer(
    event: MouseEvent,
    camera: THREE.Camera,
    playerMeshes: THREE.Object3D[],
    rect?: DOMRect
  ): number | null {
    if (playerMeshes.length === 0) return null
    rect ??= (event.target as HTMLCanvasElement).getBoundingClientRect()
    return this.raycastWithOffsets<number>(
      event,
      rect,
      camera,
      playerMeshes,
      ([hit]) => {
        const owner = findAncestorWithUserData(hit.object, 'remotePlayerId')
        return owner ? (owner.userData.remotePlayerId as number) : null
      }
    )
  }

  private toAttackMonsterIntent(
    hit: THREE.Intersection,
    context: PickMonstersContext,
    seen?: Set<string>
  ): AttackMonsterIntent | null {
    const owner = findAncestorWithUserData(hit.object, 'monsterId')
    const monsterId = owner?.userData.monsterId as string | undefined
    if (!monsterId || seen?.has(monsterId) || context.isMonsterGone(monsterId))
      return null
    return { type: 'attack_monster', monsterId }
  }

  /** Collect every alive monster under the click for right-click target cycling. */
  pickMonsters(
    event: MouseEvent,
    context: PickMonstersContext,
    rect?: DOMRect
  ): AttackMonsterIntent[] {
    if (get(instrumentPanelVisible)) return []
    const hoverMeshes = context.monsterHoverMeshes ?? []
    if (context.monsterMeshes.length === 0 && hoverMeshes.length === 0)
      return []

    rect ??= (event.target as HTMLCanvasElement).getBoundingClientRect()
    const seen = new Set<string>()
    const results: AttackMonsterIntent[] = []
    const accept = monsterFilter(context, seen)
    const collect = (hits: THREE.Intersection[]) => {
      let lastObject: THREE.Object3D | null = null
      for (const hit of hits) {
        if (hit.object === lastObject) continue
        lastObject = hit.object
        const intent = this.toAttackMonsterIntent(hit, context, seen)
        if (!intent) continue
        seen.add(intent.monsterId)
        results.push(intent)
      }
      return null
    }

    this.raycastWithOffsets(
      event,
      rect,
      context.camera,
      context.monsterMeshes,
      collect,
      accept
    )
    const remaining = hoverMeshes.filter(accept)
    if (remaining.length) {
      this.setRayFromEvent(this._clickRaycaster, event, rect, context.camera)
      collect(this._clickRaycaster.intersectObjects(remaining, true))
    }
    return results
  }

  processCanvasClick(
    event: MouseEvent,
    context: RaycastContext,
    rect?: DOMRect
  ): ClickIntent {
    if (get(instrumentPanelVisible)) return { type: 'none' }
    rect ??= (event.target as HTMLCanvasElement).getBoundingClientRect()
    const raycaster = new Raycaster()
    this.setRayFromEvent(raycaster, event, rect, context.camera)
    if (context.movementOnly)
      return this.processMovementClick(event, rect, context, raycaster)
    if (context.groundOnly || context.fishingTargeting)
      return this.processGroundClick(event, context, raycaster)

    // Check intersection with monsters
    if (context.monsterMeshes.length > 0) {
      const monsterIntent = this.raycastWithOffsets<ClickIntent>(
        event,
        rect,
        context.camera,
        context.monsterMeshes,
        ([hit]) => this.toAttackMonsterIntent(hit, context),
        monsterFilter(context)
      )
      if (monsterIntent) return monsterIntent
    }

    // Check intersection with NPC models
    if (context.npcMeshes.length > 0) {
      const npcIntent = this.raycastWithOffsets<ClickIntent>(
        event,
        rect,
        context.camera,
        context.npcMeshes,
        ([hit]) => {
          const owner = findAncestorWithUserData(hit.object, 'npcPlayerId')
          if (!owner) return null

          const npcPosition = new THREE.Vector3()
          owner.getWorldPosition(npcPosition)
          return {
            type: 'interact_npc',
            playerId: owner.userData.npcPlayerId as number,
            position: {
              x: npcPosition.x,
              y: npcPosition.y,
              z: npcPosition.z,
            },
          }
        }
      )
      if (npcIntent) return npcIntent
    }

    // Check intersection with door meshes. No distance gate: the player walks
    // up to a far door and opens it on arrival. The door face is vertical, so
    // the walk-up target takes the player's own Y — the hit point's would
    // resolve to the wrong floor.
    if (context.doorMeshes?.length > 0) {
      const doorHits = raycaster.intersectObjects(context.doorMeshes, true)
      for (const hit of doorHits) {
        const hitPoint = hit.point
        const position = {
          x: hitPoint.x,
          y: context.playerPosition.y,
          z: hitPoint.z,
        }
        let obj: THREE.Object3D | null = hit.object
        while (obj) {
          const d = obj.userData
          if (d && d.dungeonDoorKey) {
            return {
              type: 'toggle_dungeon_door',
              depth: d.dungeonDoorKey.depth,
              doorId: d.dungeonDoorKey.doorId,
              position,
            }
          }
          if (
            d &&
            d.doorHouseId &&
            d.doorFloorLevel === context.playerVisualFloorLevel
          ) {
            const interactionPosition = d.doorInteractionPosition as
              | { x: number; z: number }
              | undefined
            return {
              type: 'toggle_door',
              houseId: d.doorHouseId,
              roomIndex: d.doorRoomIndex,
              wallDir: d.doorWallDir,
              segmentIndex: d.doorSegmentIndex,
              position: {
                x: interactionPosition?.x ?? position.x,
                y: position.y,
                z: interactionPosition?.z ?? position.z,
              },
              isWindow: d.doorIsWindow === true,
            }
          }
          obj = obj.parent
        }
      }
    }

    // Plates stand inside their table's hit volume, so they go before
    // furniture or the table would swallow the click.
    if (context.mealMeshes.length > 0) {
      const mealHits = raycaster.intersectObjects(context.mealMeshes, true)
      const plate = mealHits.length
        ? findAncestorWithUserData(mealHits[0].object, 'mealId')
        : null
      if (plate) {
        const platePosition = new THREE.Vector3()
        plate.getWorldPosition(platePosition)
        return {
          type: 'meal',
          mealId: plate.userData.mealId as number,
          position: {
            x: platePosition.x,
            y: platePosition.y,
            z: platePosition.z,
          },
        }
      }
    }

    // Check intersection with object meshes. No distance gate: the player walks
    // up to a far chair/bench and sits on arrival.
    if (context.objectMeshes.length > 0) {
      const objectHit = raycaster
        .intersectObjects(context.objectMeshes, true)
        .find((hit) => isObjectVisible(hit.object))
      if (objectHit) {
        const hitPoint = objectHit.point
        let obj: THREE.Object3D | null = objectHit.object
        while (obj) {
          const d = obj.userData
          if (d && d.objectId != null && d.objectDoor != null) {
            return {
              type: 'object_door',
              objectId: d.objectId as number,
              door: d.objectDoor as number,
              position: d.clickPosition as Position,
            }
          }
          if (d && d.objectId != null && d.objectClickKind) {
            return {
              type: d.objectClickKind as ObjectClickKind,
              objectId: d.objectId as number,
              position: (d.clickPosition as Position | undefined) ?? {
                x: obj.position.x,
                y: obj.position.y,
                z: obj.position.z,
              },
            }
          }
          if (d && d.objectId != null && d.objectType && d.objectInteraction) {
            return {
              type: 'interact_object',
              objectId: d.objectId as number,
              objectType: d.objectType,
              interaction: d.objectInteraction,
              position: {
                x: obj.position.x,
                y: obj.position.y,
                z: obj.position.z,
              },
              rotation: obj.rotation.y,
              interactOffset: d.objectInteractOffset,
            }
          }
          obj = obj.parent
        }
        const face = objectHit.face
        if (
          face &&
          face.normal.y > 0.5 &&
          hasAncestorBridge(objectHit.object)
        ) {
          return {
            type: 'move_to_ground',
            sprinting: sprintRequested(event.shiftKey),
            position: { x: hitPoint.x, y: hitPoint.y, z: hitPoint.z },
          }
        }
      }
    }

    // Check intersection with interactive dungeon props (breakable barrels/
    // crates, openable chests). No distance gate: the player walks up to the
    // prop and the break/open fires on arrival.
    if (context.propMeshes.length > 0) {
      const propHits = raycaster.intersectObjects(context.propMeshes, true)
      if (propHits.length > 0) {
        const lever = findAncestorWithUserData(propHits[0].object, 'liftDepth')
        if (lever) {
          const { x, y, z } = lever.getWorldPosition(new THREE.Vector3())
          return {
            type: 'pull_lift',
            entranceId: lever.userData.propEntranceId as string,
            depth: lever.userData.liftDepth as number,
            position: { x, y, z },
          }
        }
        const crystal = findAncestorWithUserData(
          propHits[0].object,
          'crystalDepth'
        )
        if (crystal) {
          const { x, y, z } = crystal.getWorldPosition(new THREE.Vector3())
          return {
            type: 'use_crystal',
            entranceId: crystal.userData.propEntranceId as string,
            depth: crystal.userData.crystalDepth as number,
            position: { x, y, z },
          }
        }
        const owner = findAncestorWithUserData(propHits[0].object, 'propId')
        if (owner) {
          const wp = new THREE.Vector3()
          owner.getWorldPosition(wp)
          const target = {
            entranceId: owner.userData.propEntranceId as string,
            depth: owner.userData.propDepth as number,
            propId: owner.userData.propId as number,
            position: { x: wp.x, y: wp.y, z: wp.z },
          }
          if (owner.userData.propOpenable) {
            return { type: 'open_prop', ...target }
          }
          if (owner.userData.propBreakable) {
            return { type: 'break_prop', ...target }
          }
          if (owner.userData.propMinable) {
            return { type: 'mine_prop', ...target }
          }
          if (owner.userData.propPushable) {
            return {
              type: 'push_cart',
              ...target,
              alongX: owner.userData.propAlongX as boolean,
            }
          }
        }
      }
    }

    // Check intersection with ground items
    if (context.groundItemMeshes.length > 0) {
      const itemHits = raycaster.intersectObjects(
        context.groundItemMeshes,
        true
      )
      if (itemHits.length > 0) {
        let obj: THREE.Object3D | null = itemHits[0].object
        while (obj) {
          if (obj.userData && obj.userData.groundItemId != null) {
            const itemPosition = new THREE.Vector3()
            obj.getWorldPosition(itemPosition)
            return {
              type: 'pickup_ground_item',
              instanceId: obj.userData.groundItemId as number,
              position: {
                x: itemPosition.x,
                y: itemPosition.y,
                z: itemPosition.z,
              },
            }
          }
          obj = obj.parent
        }
      }
    }

    // Check intersection with tip hats. No distance gate: the player walks
    // into range and the tip dialog opens there.
    if (context.tipHatMeshes.length > 0) {
      const hatHits = raycaster.intersectObjects(context.tipHatMeshes, true)
      const owner = hatHits.length
        ? findAncestorWithUserData(hatHits[0].object, 'tipHatId')
        : null
      if (owner) {
        const hatPosition = new THREE.Vector3()
        owner.getWorldPosition(hatPosition)
        return {
          type: 'tip_hat',
          hatId: owner.userData.tipHatId as number,
          position: { x: hatPosition.x, y: hatPosition.y, z: hatPosition.z },
        }
      }
    }

    // Stalls, same shape as tip hats. The walk-up targets the table, which is
    // what the server checks too, rather than the owner behind it.
    if (context.stallMeshes.length > 0) {
      const stallHits = raycaster.intersectObjects(context.stallMeshes, true)
      const table = stallHits.length
        ? findAncestorWithUserData(stallHits[0].object, 'stallId')
        : null
      if (table) {
        const stallPosition = new THREE.Vector3()
        table.getWorldPosition(stallPosition)
        return {
          type: 'stall',
          stallId: table.userData.stallId as number,
          position: {
            x: stallPosition.x,
            y: stallPosition.y,
            z: stallPosition.z,
          },
        }
      }
    }

    return this.processMovementClick(event, rect, context, raycaster)
  }

  private processMovementClick(
    event: MouseEvent,
    rect: DOMRect,
    context: RaycastContext,
    raycaster: Raycaster
  ): ClickIntent {
    const stairTarget = this.raycastHousingStair(event, rect, context)
    if (stairTarget) {
      return {
        type: 'move_to_ground',
        sprinting: sprintRequested(event.shiftKey),
        position: stairTarget,
      }
    }

    return this.processGroundClick(event, context, raycaster)
  }

  private processGroundClick(
    event: MouseEvent,
    context: RaycastContext,
    raycaster: Raycaster
  ): ClickIntent {
    const intersects = raycaster.intersectObjects(context.groundMeshes, true)

    // Skip walls and roofs to select the walkable surface behind them.
    const groundHit = intersects.find((hit) => !isHouseWall(hit.object))
    if (groundHit) {
      const waterSurface =
        !context.groundOnly && !context.movementOnly && context.canCastFishing
          ? context.waterSurfaceAt?.(groundHit.point.x, groundHit.point.z)
          : undefined
      // Distant water remains a move request.
      if (
        waterSurface !== undefined &&
        waterSurface - groundHit.point.y > min_fishable_depth_m() &&
        withinCastRange(groundHit.point, context.playerPosition)
      ) {
        return {
          type: 'cast_fishing',
          position: {
            x: groundHit.point.x,
            y: groundHit.point.y,
            z: groundHit.point.z,
          },
        }
      }
      if (context.fishingTargeting && !context.groundOnly)
        return { type: 'none' }
      return {
        type: 'move_to_ground',
        sprinting: sprintRequested(event.shiftKey),
        position: {
          x: groundHit.point.x,
          y: groundHit.point.y,
          z: groundHit.point.z,
        },
      }
    }

    if (context.fishingTargeting && !context.groundOnly) return { type: 'none' }
    this._fallbackGroundPlane.set(
      this._fallbackGroundNormal,
      -context.playerPosition.y
    )
    if (
      raycaster.ray.intersectPlane(
        this._fallbackGroundPlane,
        this._fallbackGroundPoint
      )
    ) {
      return {
        type: 'move_to_ground',
        sprinting: sprintRequested(event.shiftKey),
        position: {
          x: this._fallbackGroundPoint.x,
          y: this._fallbackGroundPoint.y,
          z: this._fallbackGroundPoint.z,
        },
      }
    }

    return { type: 'none' }
  }

  /**
   * Raycast the pointer against the placed-object, tip-hat, stall, dungeon-
   * prop, ground-item and monster meshes only, returning what the frontmost hoverable hit belongs
   * to: an object's display text (userData.objectText), an interactable
   * prop's name (userData.hoverName), a ground item (userData.groundItemId)
   * or a monster (userData.monsterId). Hits the
   * context deems unhoverable (a corpse, an item mid-pickup) are looked past —
   * loot often lands exactly where a monster died.
   * Cheap enough to run on pointermove: it intersects those groups, not
   * the whole scene. Returns null when the cursor is over none of them.
   */
  processHover(event: MouseEvent, context: HoverContext): HoverTarget | null {
    const targets = [
      ...context.objectMeshes,
      ...context.tipHatMeshes,
      ...context.stallMeshes,
      ...context.mealMeshes,
      ...context.propMeshes,
      ...context.groundItemMeshes,
      ...context.monsterMeshes,
      ...context.playerMeshes,
    ]
    if (targets.length === 0) return null
    const rect = (event.target as HTMLCanvasElement).getBoundingClientRect()
    this.setRayFromEvent(this._hoverRaycaster, event, rect, context.camera)
    const hits = this._hoverRaycaster.intersectObjects(targets, true)

    // A mesh yields one hit per intersected triangle; skip repeats.
    let lastObject: THREE.Object3D | null = null
    for (const hit of hits) {
      if (hit.object === lastObject) continue
      lastObject = hit.object
      const target = this.resolveHoverTarget(hit.object, context)
      if (target && context.isHoverable(target)) return target
    }
    return null
  }

  /** One walk up the parent chain, checking every hover key per ancestor. */
  private resolveHoverTarget(
    obj: THREE.Object3D,
    context: HoverContext
  ): HoverTarget | null {
    for (let o: THREE.Object3D | null = obj; o; o = o.parent) {
      const data = o.userData
      if (data?.groundItemId != null) {
        return { kind: 'groundItem', instanceId: data.groundItemId as number }
      }
      if (data?.monsterId != null) {
        return { kind: 'monster', monsterId: data.monsterId as string }
      }
      if (data?.remotePlayerId != null) {
        return { kind: 'player', playerId: data.remotePlayerId as number }
      }
      if (data?.hoverName) {
        // Anchor at the footprint center on the ground plane, in the prop's
        // local frame (hoverCenter), carried to world space with its yaw.
        const center = data.hoverCenter as { x: number; y: number; z: number }
        this._hoverWorldPos.set(center.x, center.y, center.z)
        o.localToWorld(this._hoverWorldPos)
        // A stall is named for its live owner, resolved at hover time so the
        // layer's userData stays static (no store reads on the render path).
        let text = data.hoverName as string
        const ownerId = data.hoverOwnerId as number | undefined
        if (ownerId != null) {
          const owner = context.ownerName(ownerId)
          if (owner) text = `${owner}'s ${text}`
        }
        return {
          kind: 'name',
          position: {
            x: this._hoverWorldPos.x,
            y: this._hoverWorldPos.y,
            z: this._hoverWorldPos.z,
          },
          text,
          labelY: data.hoverLabelY as number,
          ringRadius: data.hoverRingRadius as number,
          floorLevel: data.hoverFloorLevel as number,
          drape: data.hoverDrape as number | undefined,
        }
      }
      if (data?.objectText) {
        // World position (robust if the overlay group is ever transformed);
        // equals obj.position today since the group sits at the scene root.
        o.getWorldPosition(this._hoverWorldPos)
        return {
          kind: 'text',
          position: {
            x: this._hoverWorldPos.x,
            y: this._hoverWorldPos.y,
            z: this._hoverWorldPos.z,
          },
          text: data.objectText as string,
        }
      }
    }
    return null
  }

  handleKeyDown(event: KeyboardEvent): boolean {
    if (isTypingTarget(event.target)) {
      return false
    }
    if (event.ctrlKey) return false
    if (get(instrumentPanelVisible)) return true

    // SPACE and S belong to the fishing minigame during a bite/fight;
    // treating S as backward movement would abort the session server-side.
    const fishingPhase = get(myFishing).phase
    if (
      (fishingPhase === 'bite' || fishingPhase === 'fight') &&
      (event.code === 'Space' || event.code === 'KeyS')
    ) {
      return true
    }

    if (
      event.code === 'KeyE' &&
      !event.repeat &&
      !event.altKey &&
      !event.metaKey
    ) {
      this._interactJustPressed = true
    }
    if (
      event.code === get(pickupKeyCode) &&
      !event.repeat &&
      !event.altKey &&
      !event.metaKey
    ) {
      this._pickupJustPressed = true
    }
    if (isAltKeyCode(event.code)) {
      if (event.metaKey) return false
      this.keysPressed.add(event.code)
      if (!event.repeat) showAllGroundItemLabels.set(true)
      return true
    }
    this.keysPressed.add(event.code)
    return true
  }

  handleKeyUp(event: KeyboardEvent): boolean {
    // Always remove from tracked keys on keyup, to prevent stuck keys
    // especially when focus changes (e.g. Enter to open chat)
    if (this.keysPressed.has(event.code)) {
      this.keysPressed.delete(event.code)
    }
    if (
      event.altKey === false &&
      (this.keysPressed.has('AltLeft') || this.keysPressed.has('AltRight'))
    ) {
      this.keysPressed.delete('AltLeft')
      this.keysPressed.delete('AltRight')
      showAllGroundItemLabels.set(false)
    } else if (
      isAltKeyCode(event.code) &&
      !this.keysPressed.has('AltLeft') &&
      !this.keysPressed.has('AltRight')
    ) {
      showAllGroundItemLabels.set(false)
    }

    if (isTypingTarget(event.target)) {
      return false
    }
    return true
  }

  setupEventListeners(
    canvas: HTMLCanvasElement,
    onCanvasClick: (event: MouseEvent) => boolean | void,
    onCanvasDragMove: (event: MouseEvent) => void,
    onInputReset: () => void
  ): () => void {
    const onKeyDown = (event: KeyboardEvent) => {
      if (this.handleKeyDown(event)) {
        event.preventDefault()
      }
    }
    const onKeyUp = (event: KeyboardEvent) => {
      if (this.handleKeyUp(event)) {
        event.preventDefault()
      }
    }

    const onWindowBlur = () => {
      this.clearTransientInput()
      onInputReset()
    }
    const onVisibilityChange = () => {
      if (document.hidden) onWindowBlur()
    }

    document.addEventListener('keydown', onKeyDown)
    document.addEventListener('keyup', onKeyUp)
    window.addEventListener('blur', onWindowBlur)
    document.addEventListener('visibilitychange', onVisibilityChange)

    const onContextMenu = (event: MouseEvent) => {
      const canvasTarget = event.target instanceof HTMLCanvasElement
      const suppress = shouldSuppressContextMenu({
        canvasTarget,
        typingTarget: isTypingTarget(event.target),
        selectionAtPointer:
          !canvasTarget &&
          hasSelectionAtPoint(
            window.getSelection(),
            event.clientX,
            event.clientY
          ),
      })
      if (suppress) event.preventDefault()
    }
    const removeCanvasListeners = setupCanvasDragMove(
      canvas,
      onCanvasClick,
      onCanvasDragMove
    )
    document.addEventListener('contextmenu', onContextMenu, true)

    return () => {
      this.clearTransientInput()
      document.removeEventListener('keydown', onKeyDown)
      document.removeEventListener('keyup', onKeyUp)
      window.removeEventListener('blur', onWindowBlur)
      document.removeEventListener('visibilitychange', onVisibilityChange)
      removeCanvasListeners()
      document.removeEventListener('contextmenu', onContextMenu, true)
    }
  }
}

function hasSelectionAtPoint(
  selection: Selection | null,
  x: number,
  y: number
): boolean {
  if (!selection || selection.isCollapsed) return false
  for (let i = 0; i < selection.rangeCount; i++) {
    for (const rect of selection.getRangeAt(i).getClientRects()) {
      if (pointInRect(x, y, rect)) return true
    }
  }
  return false
}

/** Suppress native menus except when editing or copying selected text.
 *  Canvases are never exempt — a selection elsewhere must not leak the
 *  browser menu into the 3D view. */
export function shouldSuppressContextMenu(state: {
  canvasTarget: boolean
  typingTarget: boolean
  selectionAtPointer: boolean
}): boolean {
  if (state.canvasTarget) return true
  return !state.typingTarget && !state.selectionAtPointer
}

export const inputHandler = new InputHandler()

/**
 * dungeonManager.ts — client-side dungeon state singleton.
 *
 * Layouts come from the shared wasm generator (same code the server runs
 * natively), so entering a dungeon never downloads geometry: the manager
 * generates layouts from the entrance id, registers the passability entry
 * in the shared wasm cache (movement collision, click-to-move A* and
 * monster pathing then work unchanged), and answers height queries —
 * including the stair-shaft ramps that let the player physically walk
 * between floors. Module-level singleton like bridgeManager so
 * player-physics can consult it without prop drilling.
 */
import { get } from 'svelte/store'
import { preloadDungeonSounds, type PropSound } from './sfxManager'
import {
  dungeon_layout,
  dungeon_set_layout_variants,
  dungeon_constants,
  world_constants,
  dungeon_add_passability,
  dungeon_remove_passability,
  dungeon_passability_floor_cells,
  dungeon_rebuild_floor,
  dungeon_interior_doors,
  dungeon_floor_height_at,
  dungeon_floor_level_for_passability,
  dungeon_entrance_ramp_height_at,
  dungeon_shaft_run_pos,
  passability_start_floor_at,
} from '../wasm/onlinerpg_shared'
import {
  currentDungeonDepth,
  currentDungeonId,
  dungeonLayoutRevision,
  dungeonPropsResetRevision,
  dungeonPropsRevision,
} from '../stores/dungeonStore'
import {
  DUNGEON_ENTRANCES,
  getDungeonEntrance,
  type DungeonEntranceDef,
} from '../data/dungeonDefs'
import { shortestWrappedDeltaX } from '../terrain/world-wrap'
import type { DungeonWall } from '../utils/dungeon-geo-constants'
import { shaftContains, shaftRect } from '../utils/dungeon-shaft'

export interface DungeonRoom {
  x: number
  z: number
  w: number
  d: number
}

export interface DungeonShaft {
  x: number
  z: number
  alongZ: boolean
  reversed: boolean
  /** Set on a lift: its square car and the cells it is worked from. */
  lift?: {
    size: number
    boarding: [number, number]
    landing: [number, number]
    lever: [number, number]
  } | null
  /** Set on a teleport crystal: its square base and where users arrive. */
  crystal?: { size: number; landing: [number, number] } | null
}

/** Where a lift's car is (shared `dungeon::LiftState`). */
export type LiftState =
  | 'Upper'
  | 'Lower'
  | 'BoardingUpper'
  | 'BoardingLower'
  | 'DescendingUpper'
  | 'DescendingLower'
  | 'AscendingLower'
  | 'AscendingUpper'

interface LiftFacts {
  /** The floor the car counts as on. */
  upper: boolean
  moving: boolean
  /** Bound for the lower floor, or resting there. */
  down: boolean
}

const facts = (upper: boolean, moving: boolean, down: boolean): LiftFacts => ({
  upper,
  moving,
  down,
})

export const LIFT_FACTS: Record<LiftState, LiftFacts> = {
  Upper: facts(true, false, false),
  Lower: facts(false, false, true),
  BoardingUpper: facts(true, false, true),
  BoardingLower: facts(false, false, false),
  DescendingUpper: facts(true, true, true),
  DescendingLower: facts(false, true, true),
  AscendingLower: facts(false, true, false),
  AscendingUpper: facts(true, true, false),
}

interface LiftView {
  entranceId: string
  /** The lift's upper floor. */
  depth: number
  state: LiftState
  /** `performance.now()` when the car set off. */
  movedAt: number
}

export interface DungeonSpawn {
  x: number
  z: number
  monsterType: string
  isBoss: boolean
}

/** Room clutter (matches shared PropSpec). Solid kinds seal the `w`×`d`
 *  cells from `x`/`z`, as does the treasure chest. `kind` is an
 *  object-catalog id. */
export interface DungeonProp {
  x: number
  z: number
  kind:
    | 'barrel'
    | 'crate'
    | 'chest'
    | 'torch_wall'
    | 'mine_timber_post'
    | 'mine_rail'
    | 'mine_cart'
    | 'mine_rail_cart'
    | 'mine_tool_rack'
    | 'mine_ore_heap'
    | 'mine_rubble'
    | 'mine_crystal_cluster'
    | 'temple_column'
    | 'temple_fallen_column'
    | 'cave_crystal'
  /** Vertical stack count (1 or 2); chests are always 1. */
  stack: number
  /** Yaw in whole degrees (0..360). */
  rotation: number
  /** Cells covered along X and Z at this yaw. */
  w: number
  d: number
}

/** A pending click-to-interact (break a barrel/crate, open a chest, mine
 *  ore): which prop, and the world XZ to close in on. */
export interface PendingPropBreak {
  depth: number
  propId: number
  x: number
  z: number
}

/** Average cart roll speed (m/s), shared with the server. */
export const cartRollSpeed = () => constants().cartRollSpeed

/** Mined with a pickaxe; they sink to a stub instead of breaking into debris. */
export const MINABLE_PROP_KINDS: ReadonlySet<string> = new Set([
  'mine_ore_heap',
  'mine_crystal_cluster',
])

export type PendingPropAction = PendingPropBreak & {
  action: 'break' | 'open' | 'mine' | 'push'
}

/** Depth/id under which the surface entrance door's open state is keyed in the
 *  synced door map (depth 0 is the surface; interior doors live at depth ≥1).
 *  The id is wire protocol — the server rejects any other id at depth 0; keep
 *  it in step with `ENTRANCE_DOOR_ID` in shared/src/dungeon/doors.rs. */
export const ENTRANCE_DOOR_DEPTH = 0
export const ENTRANCE_DOOR_ID = 0

/** Sentinel propId for the final-floor treasure chest in the click walk-up
 *  flow. Never sent to the server — the dungeon layer routes it to
 *  OpenDungeonChest instead of OpenDungeonProp. */
export const TREASURE_CHEST_PROP_ID = -1

/** One interior door placement from wasm `dungeon_interior_doors`. `wall` is
 *  0/1/2/3 for the room's N/E/S/W wall; `doorId` is the toggle-packet id.
 *  `locked` doors take the floor's key (server-checked) and shut themselves. */
export interface InteriorDoorSpec {
  wall: DungeonWall
  lat0: number
  len: number
  wallLine: number
  doorId: number
  locked: boolean
}

export interface DungeonFloorLayout {
  depth: number
  rooms: DungeonRoom[]
  carved: boolean[]
  upShaft: DungeonShaft
  /** serde Option — arrives as undefined (not null) over wasm. */
  downShaft?: DungeonShaft | null
  chest?: [number, number] | null
  spawns: DungeonSpawn[]
  props: DungeonProp[]
  /** Openings in the walls rooms share; set only where rooms stand edge to
   *  edge, and every other edge between two rooms is then a wall. */
  doorways?: InteriorDoorSpec[]
  /** South-west cells of a boss hall's 2×2 rock pillars. */
  pillars?: [number, number][]
}

export interface DungeonConstants {
  grid: number
  floorHeight: number
  wallHeight: number
  floorIndexBase: number
  shaftW: number
  shaftLen: number
  /** Flat landing length (in cells) at each end of a stair-shaft ramp. */
  landingCells: number
  maxDepth: number
  pathMaxNodes: number
  eventDeliveryRadius: number
  cartRollSpeed: number
  liftTravelMs: number
}

export interface DungeonEntrance {
  x: number
  y: number
  z: number
}

/** Hysteresis (in run cells) around the switch point for floor switches. */
// Wall-click snap: a hit this far outside a down-shaft's footprint (its side
// wall) still counts, and the snapped target lands this far inside the edge.
// Only hits below the current floor's walking surface qualify.
const SHAFT_SNAP_MARGIN = 0.5
const SHAFT_SNAP_INSET = 0.3
const SHAFT_SNAP_Y_EPS = 0.2

/** Player collision footprint radius (m) — matches player-physics. */
const PLAYER_RADIUS = 0.3
/** Least gap between door re-pulls triggered by position corrections. */
/** Entrance wall thickness (m). Single source of truth, shared with the mesh
 *  builder (buildDungeonEntranceGroup imports this) so the collision line sits
 *  on the wall's outer face — the player stops short of the *visible* wall, not
 *  its inner footprint edge. */
export const ENTRANCE_WALL_T = 0.25
/** Drop a surface-level dungeon registration beyond this distance (m). The
 *  wide band past the delivery radius keeps boundary walking from re-running
 *  registration (layouts + passability + entrance rebuild). */
const ENTRANCE_UNREGISTER_DIST = 80

/** Shared immutable empty set returned for floors with no broken props. */
const EMPTY_BROKEN: ReadonlySet<number> = new Set<number>()

/** True if `prev` holds any member missing from `next` (the set shrank). */
function hasRemovedMember(
  prev: ReadonlySet<number>,
  next: ReadonlySet<number>
): boolean {
  for (const id of prev) if (!next.has(id)) return true
  return false
}

let consts: DungeonConstants | null = null

function constants(): DungeonConstants {
  if (!consts)
    consts = {
      ...dungeon_constants(),
      ...world_constants(),
    } as DungeonConstants
  return consts
}

/** World min-corner of an entrance's cell grid (matches shared dungeon_origin). */
export function dungeonOriginX(e: { x: number }): number {
  return Math.floor(e.x) - constants().grid / 2
}

export function dungeonOriginZ(e: { z: number }): number {
  return Math.floor(e.z) - constants().grid / 2
}

/** World Y of an entrance's floor at `depth` (matches shared floor_world_y). */
export function dungeonFloorY(e: { y: number }, depth: number): number {
  return e.y - depth * constants().floorHeight
}

/** World-space center of a grid cell on one of an entrance's floors. */
export function dungeonCellCenter(
  e: { x: number; y: number; z: number },
  depth: number,
  cell: { x: number; z: number }
) {
  return {
    x: dungeonOriginX(e) + cell.x + 0.5,
    y: dungeonFloorY(e, depth),
    z: dungeonOriginZ(e) + cell.z + 0.5,
  }
}

/** Grid cell of a shaft's exit landing (deeper floor). */
function shaftExitCell(shaft: DungeonShaft): { x: number; z: number } {
  const landing = (shaft.lift ?? shaft.crystal)?.landing
  if (landing) return { x: landing[0], z: landing[1] }
  const run = shaft.reversed ? 0 : constants().shaftLen - 1
  return shaft.alongZ
    ? { x: shaft.x, z: shaft.z + run }
    : { x: shaft.x + run, z: shaft.z }
}

/** Where a player arriving on a floor stands: its up-shaft's deep landing. */
export function dungeonFloorLanding(
  e: { x: number; y: number; z: number },
  layout: DungeonFloorLayout
) {
  return dungeonCellCenter(e, layout.depth, shaftExitCell(layout.upShaft))
}

/** Registry entrance whose grid footprint covers the position (shared
 *  `footprint_contains`: the server decides underground-ness by this test). */
export function entranceCovering(
  x: number,
  z: number
): DungeonEntranceDef | undefined {
  const grid = constants().grid
  return DUNGEON_ENTRANCES.find((e) => {
    const ox = dungeonOriginX(e)
    const oz = dungeonOriginZ(e)
    return x >= ox && x < ox + grid && z >= oz && z < oz + grid
  })
}

export interface DungeonRect {
  minX: number
  minZ: number
  maxX: number
  maxZ: number
}

/** One floor's passability edge bits + world placement (debug overlay). */
export interface DungeonFloorCells {
  /** World min-corner X (= originX). */
  originX: number
  originZ: number
  width: number
  depth: number
  /** World Y of the floor. */
  yBase: number
  /** Per-cell edge bitmask (N=1, E=2, S=4, W=8), indexed [gx + gz*width]. */
  cells: number[]
}

/**
 * Covered run-range of a shaft's surface opening, along the run axis: the
 * inset from the shaft origin to the covered span's near edge, plus the span
 * length. Anchored at the entry (shallow) end — a one-cell landing gap, then
 * half the tread span toward the deep end. Shared by shaftHoleRect (terrain
 * hole) and buildDungeonEntranceGroup (parapet/roof footprint) so the two
 * never desync. Purely cosmetic geometry, but it keys off the same landing
 * length as the shared ramp profile, so it reads it from the wasm constants.
 */
export function shaftCoverRun(
  shaftLen: number,
  reversed: boolean
): { inset: number; coverLen: number } {
  const landing = constants().landingCells
  const coverLen = (shaftLen - landing * 2) / 2
  // Reversed → entry is the high-coordinate end, so the cover sits one
  // landing gap plus its own length in from the low (deep) side.
  const deepInset = landing + coverLen
  return { inset: reversed ? deepInset : landing, coverLen }
}

/**
 * World-space XZ rect of a shaft's surface opening (see shaftCoverRun for the
 * covered span). Matches the covered entrance structure
 * (buildDungeonEntranceGroup), so terrain/grass meet the parapet on every side;
 * the lower stairs stay under the terrain past the deep end.
 */
function shaftHoleRect(
  shaft: DungeonShaft,
  originX: number,
  originZ: number,
  shaftW: number,
  shaftLen: number
): DungeonRect {
  const { inset, coverLen } = shaftCoverRun(shaftLen, shaft.reversed)
  let minX: number, maxX: number, minZ: number, maxZ: number
  if (shaft.alongZ) {
    minX = shaft.x
    maxX = shaft.x + shaftW
    minZ = shaft.z + inset
    maxZ = shaft.z + inset + coverLen
  } else {
    minX = shaft.x + inset
    maxX = shaft.x + inset + coverLen
    minZ = shaft.z
    maxZ = shaft.z + shaftW
  }
  return {
    minX: originX + minX,
    minZ: originZ + minZ,
    maxX: originX + maxX,
    maxZ: originZ + maxZ,
  }
}

/** Squared distance from point (px,pz) to segment a→b. */
function distSqPointToSegment(
  px: number,
  pz: number,
  ax: number,
  az: number,
  bx: number,
  bz: number
): number {
  const dx = bx - ax
  const dz = bz - az
  const len2 = dx * dx + dz * dz
  let t = len2 > 0 ? ((px - ax) * dx + (pz - az) * dz) / len2 : 0
  t = Math.max(0, Math.min(1, t))
  const cx = ax + t * dx
  const cz = az + t * dz
  const ex = px - cx
  const ez = pz - cz
  return ex * ex + ez * ez
}

/** True when segment p1→p2 properly crosses segment p3→p4 (touching ignored). */
function segmentsCross(
  p1x: number,
  p1z: number,
  p2x: number,
  p2z: number,
  p3x: number,
  p3z: number,
  p4x: number,
  p4z: number
): boolean {
  const side = (
    ax: number,
    az: number,
    bx: number,
    bz: number,
    cx: number,
    cz: number
  ) => (bx - ax) * (cz - az) - (bz - az) * (cx - ax)
  const d1 = side(p3x, p3z, p4x, p4z, p1x, p1z)
  const d2 = side(p3x, p3z, p4x, p4z, p2x, p2z)
  const d3 = side(p1x, p1z, p2x, p2z, p3x, p3z)
  const d4 = side(p1x, p1z, p2x, p2z, p4x, p4z)
  return (
    ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) &&
    ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))
  )
}

/** Whether stepping from→to is blocked by the wall/door segment a→b: it crosses
 *  the line outright (anti-tunneling), or it brings the player within
 *  PLAYER_RADIUS of it from farther out (so you can slide along or back away).
 *  Shared by the entrance shed and interior door collision. */
function segmentBlocksMovement(
  fromX: number,
  fromZ: number,
  toX: number,
  toZ: number,
  ax: number,
  az: number,
  bx: number,
  bz: number
): boolean {
  if (segmentsCross(fromX, fromZ, toX, toZ, ax, az, bx, bz)) return true
  const r2 = PLAYER_RADIUS * PLAYER_RADIUS
  const dTo = distSqPointToSegment(toX, toZ, ax, az, bx, bz)
  const dFrom = distSqPointToSegment(fromX, fromZ, ax, az, bx, bz)
  return dTo < r2 && dFrom >= r2
}

function onLift(
  shaft: DungeonShaft | null | undefined,
  x: number,
  z: number
): boolean {
  if (!shaft?.lift) return false
  const dx = x - shaft.x
  const dz = z - shaft.z
  const { size } = shaft.lift
  return dx >= 0 && dx < size && dz >= 0 && dz < size
}

class DungeonManager {
  private id: string | null = null
  private entrance: DungeonEntrance | null = null
  /** Loaded on first entry: the themes pull three/webgpu, kept out of the login bundle. */
  private caveThemes: typeof import('../utils/dungeon-cave-themes') | null =
    null
  private layouts: DungeonFloorLayout[] = []
  /** Cached surface-opening rects per entrance id (see allEntranceHoleRects). */
  private entranceRectCache = new Map<string, DungeonRect>()
  /** Broken props per depth (indices into that floor's `props`). Server-driven;
   *  cleared on enter/exit since it's scoped to the active dungeon instance. */
  private brokenProps = new Map<number, Set<number>>()
  /** Opened chest props per depth (indices into that floor's `props`). Same
   *  lifetime/scope as `brokenProps`; drives the lid-open animation, not
   *  passability (chests stay solid when open). */
  private openedProps = new Map<number, Set<number>>()
  /** Pushed rail carts per depth: prop index → cells along the rail. Same
   *  lifetime/scope as `brokenProps`. */
  private cartOffsets = new Map<number, Map<number, number>>()
  /** Lifts by `entrance:upper depth`, kept across dungeons like the subjects. */
  private lifts = new Map<string, LiftView>()
  /** A prop the player clicked and is walking toward; the dungeon layer fires
   *  the action once the player is within range (see GameSceneDungeonLayer
   *  update). Cleared on arrival, a new movement click, or leaving the dungeon. */
  private pendingPropState: PendingPropAction | null = null
  /** Whether this session saw the treasure chest open (DungeonChestOpened
   *  broadcast). Drives the lid pose across floor rebuilds. Kept out of
   *  `openedProps` because the chest claim is per-character per night, not
   *  an instance-wide fact like the prop sets (which server snapshots
   *  replace wholesale). */
  private treasureChestOpenedState = false
  /** Open doors by depth → set of door ids, synced from the server. depth 0 is
   *  the surface entrance door; ≥1 are interior room doors. Cleared on
   *  enter/exit; (re)populated by the snapshot + live toggle broadcasts. */
  private openDoors = new Map<number, Set<number>>()
  private doorSubjects = new Map<
    string,
    { entranceId: string; depth: number; doorId: number; open: boolean }
  >()
  private propSubjects = new Map<
    string,
    {
      entranceId: string
      depth: number
      propId: number
      broken: boolean
      opened: boolean
      offset: number
    }
  >()

  resetDynamicView() {
    this.doorSubjects.clear()
    this.propSubjects.clear()
    this.lifts.clear()
    this.openDoors.clear()
    this.brokenProps.clear()
    this.openedProps.clear()
    this.cartOffsets.clear()
    for (let depth = 0; depth <= this.layouts.length; depth++)
      this.rebuildFloorPassability(depth)
    dungeonPropsResetRevision.update((n) => n + 1)
    dungeonPropsRevision.update((n) => n + 1)
  }

  get active(): boolean {
    return this.id !== null
  }

  get dungeonId(): string | null {
    return this.id
  }

  get entrancePos(): DungeonEntrance | null {
    return this.entrance
  }

  get floors(): DungeonFloorLayout[] {
    return this.layouts
  }

  get consts(): DungeonConstants {
    return constants()
  }

  /** World min-corner of the cell grid (matches shared dungeon_origin). */
  get originX(): number {
    return dungeonOriginX(this.entrance!)
  }

  get originZ(): number {
    return dungeonOriginZ(this.entrance!)
  }

  floorY(depth: number): number {
    return dungeonFloorY(this.entrance!, depth)
  }

  /** World-space centre of a cell of the active dungeon. */
  cellCenter(depth: number, cell: { x: number; z: number }) {
    return dungeonCellCenter(this.entrance!, depth, cell)
  }

  /** World point `height` above the middle of prop `propId`'s footprint. */
  propAnchor(depth: number, propId: number, height: number) {
    const prop = this.layouts[depth - 1]?.props[propId]
    if (!prop || !this.entrance) return null
    return {
      x: this.originX + prop.x + prop.w / 2,
      y: this.floorY(depth) + height,
      z: this.originZ + prop.z + prop.d / 2,
    }
  }

  /** Passability floor index for path queries at a given depth. */
  passabilityFloor(depth: number): number {
    return constants().floorIndexBase + depth - 1
  }

  /** Passability floor a monster on `floorLevel` uses; 0 above ground. */
  passabilityFloorFor(floorLevel: number): number {
    return floorLevel < 0 && this.active
      ? this.passabilityFloor(-floorLevel)
      : 0
  }

  floorLevelForPassability(floor: number): number {
    return dungeon_floor_level_for_passability(floor)
  }

  /**
   * A* endpoint floor for a world position. Off the stairs this is the usual
   * closest-y-base lookup, but the shared stairwell model keys a shaft's
   * intermediate steps to its LOWER connected floor (surface=0 for the entrance
   * shaft), and A* can only enter them under that key — start (or aim) a search
   * mid-flight under the floor you are nearest and it routes the player the
   * whole way down the stairs first. Resolved in wasm, so the browser, the
   * agent-client and the server all answer it identically.
   */
  startFloorAt(x: number, z: number, y: number): number {
    return passability_start_floor_at(x, z, y)
  }

  /**
   * A* floor for a click target on one of the rendered stair shafts at `depth`,
   * or null when it lands on neither (the caller then falls back to its own
   * surface-vs-floor heuristic). The shaft membership test is what this adds
   * over `startFloorAt`.
   */
  shaftPathfindingFloorAt(
    x: number,
    z: number,
    y: number,
    depth: number
  ): number | null {
    const onShaft =
      this.shaftRunPos(depth, false, x, z) !== null ||
      this.shaftRunPos(depth, true, x, z) !== null
    return onShaft ? this.startFloorAt(x, z, y) : null
  }

  /**
   * Whether (x, z) sits on the entrance shaft's footprint (floor 1's up-shaft,
   * which connects the surface to floor 1). True even on the top landing, so a
   * player standing at the very mouth of the stairs counts as "in the dungeon
   * view" — the floor-1 room is what's shown there, so clicks should target it
   * rather than the surface, regardless of the still-zero logical depth.
   */
  isOnEntranceShaft(x: number, z: number): boolean {
    return this.shaftRunPos(1, false, x, z) !== null
  }

  private onStairShaft(
    shaft: DungeonShaft | null | undefined,
    x: number,
    z: number
  ): boolean {
    return (
      !!shaft &&
      !shaft.lift &&
      !shaft.crystal &&
      shaftContains(shaft, constants(), x - this.originX, z - this.originZ)
    )
  }

  /** Connected `[deepFloor, shallowFloor]` when `(x, y, z)` lies on a stair shaft of `floorLevel`. */
  stairFloorSpan(
    floorLevel: number,
    x: number,
    y: number,
    z: number
  ): [number, number] | null {
    if (!this.id || !this.entrance || floorLevel > 0) return null
    if (floorLevel === 0) {
      if (!this.onStairShaft(this.layouts[0]?.upShaft, x, z)) return null
      const rampY = this.entranceRampHeightAt(x, z)
      return rampY !== null && Math.abs(y - rampY) < 0.5 ? [-1, 0] : null
    }
    const layout = this.layoutAt(-floorLevel)
    if (!layout) return null
    if (this.onStairShaft(layout.upShaft, x, z)) {
      return [floorLevel, floorLevel + 1]
    }
    if (this.onStairShaft(layout.downShaft, x, z)) {
      return [floorLevel - 1, floorLevel]
    }
    return null
  }

  /**
   * A click on a descending stair-shaft's side wall, snapped onto the ramp.
   * The wall hides most of the stairs from the iso camera, so a hit just
   * outside the shaft footprint and below the current walking surface counts
   * as a click on the stairs. Null when no snap applies.
   */
  snapDescentWallClick(
    x: number,
    z: number,
    y: number
  ): { x: number; y: number; z: number } | null {
    if (!this.active) return null
    const depth = get(currentDungeonDepth)
    if (depth < 1) return null
    const shaft = this.layoutAt(depth)?.downShaft
    if (!shaft || shaft.lift || shaft.crystal) return null
    if (y >= this.floorY(depth) - SHAFT_SNAP_Y_EPS) return null
    const r = shaftRect(shaft, constants())
    const x0 = this.originX + r.x
    const z0 = this.originZ + r.z
    if (x < x0 - SHAFT_SNAP_MARGIN || x >= x0 + r.w + SHAFT_SNAP_MARGIN) {
      return null
    }
    if (z < z0 - SHAFT_SNAP_MARGIN || z >= z0 + r.d + SHAFT_SNAP_MARGIN) {
      return null
    }
    const sx = Math.min(
      Math.max(x, x0 + SHAFT_SNAP_INSET),
      x0 + r.w - SHAFT_SNAP_INSET
    )
    const sz = Math.min(
      Math.max(z, z0 + SHAFT_SNAP_INSET),
      z0 + r.d - SHAFT_SNAP_INSET
    )
    if (sx === x && sz === z) return null
    const sy = this.floorHeightAt(depth, sx, sz)
    return sy === null ? null : { x: sx, y: sy, z: sz }
  }

  /**
   * Debug: per-cell passability edge bits for the registered dungeon's floor
   * at the given passability floor level (see passabilityFloor). Null when no
   * dungeon is registered or the level isn't present.
   */
  floorPassabilityCells(floorLevel: number): DungeonFloorCells | null {
    if (!this.id) return null
    return dungeon_passability_floor_cells(
      this.id,
      floorLevel
    ) as DungeonFloorCells | null
  }

  layoutAt(depth: number): DungeonFloorLayout | null {
    return this.layouts[depth - 1] ?? null
  }

  /** Interior-door placements for one floor, from the shared wasm scan. */
  interiorDoorsAt(depth: number): InteriorDoorSpec[] {
    if (!this.id) return []
    return dungeon_interior_doors(this.id, depth) as InteriorDoorSpec[]
  }

  /**
   * Generate layouts and register passability for a dungeon. Idempotent
   * per entrance id.
   */
  enter(id: string, entrance: DungeonEntrance) {
    if (this.id === id) return
    preloadDungeonSounds()
    if (this.id) this.exit()
    this.load(id, entrance)
  }

  private load(id: string, entrance: DungeonEntrance) {
    if (!this.caveThemes)
      void import('../utils/dungeon-cave-themes').then(
        (themes) => (this.caveThemes = themes)
      )
    this.layouts = dungeon_layout(id) as DungeonFloorLayout[]
    dungeon_add_passability(id, entrance.x, entrance.y, entrance.z)
    this.brokenProps.clear()
    this.openedProps.clear()
    this.cartOffsets.clear()
    this.treasureChestOpenedState = false
    this.openDoors.clear()
    this.id = id
    this.entrance = entrance
    currentDungeonId.set(id)
    for (const door of this.doorSubjects.values()) {
      if (door.entranceId === id)
        this.applyDoorToggle(id, door.depth, door.doorId, door.open)
    }
    for (const prop of this.propSubjects.values()) {
      if (prop.entranceId === id)
        this.applySubjectProp(
          id,
          prop.depth,
          prop.propId,
          true,
          prop.broken,
          prop.opened,
          prop.offset
        )
    }
    for (const lift of this.lifts.values()) {
      if (lift.entranceId === id)
        this.rebuildLiftFloors(lift.depth, 'Upper', lift.state)
    }
  }

  /** Adopt the server's maze variants; reload the entered dungeon in place
   *  if its maze changed. */
  applyLayoutVariants(variants: [string, number][]) {
    const changed = dungeon_set_layout_variants(
      variants.map(([id]) => id),
      Uint32Array.from(variants, ([, variant]) => variant)
    )
    const id = this.id
    const entrance = this.entrance
    if (!id || !entrance || !changed.includes(id)) return
    dungeon_remove_passability(id)
    this.pendingPropState = null
    this.load(id, entrance)
    dungeonLayoutRevision.update((n) => n + 1)
  }

  /** Drop dungeon state (passability included). Depth resets to surface. */
  exit() {
    if (this.id) dungeon_remove_passability(this.id)
    this.id = null
    this.entrance = null
    this.layouts = []
    this.brokenProps.clear()
    this.openedProps.clear()
    this.cartOffsets.clear()
    this.treasureChestOpenedState = false
    this.openDoors.clear()
    this.pendingPropState = null
    currentDungeonId.set(null)
    currentDungeonDepth.set(0)
  }

  /** Prop indices broken on a floor (empty set when none/unknown). */
  brokenPropsForDepth(depth: number): ReadonlySet<number> {
    return this.brokenProps.get(depth) ?? EMPTY_BROKEN
  }

  /** Prop indices (chests) opened on a floor (empty set when none/unknown). */
  openedPropsForDepth(depth: number): ReadonlySet<number> {
    return this.openedProps.get(depth) ?? EMPTY_BROKEN
  }

  private propKind(depth: number, propId: number): string | undefined {
    return this.layouts[depth - 1]?.props[propId]?.kind
  }

  isMinableProp(depth: number, propId: number): boolean {
    const kind = this.propKind(depth, propId)
    return kind !== undefined && MINABLE_PROP_KINDS.has(kind)
  }

  /** The sound of prop `propId` shattering, in this floor's theme. */
  breakSound(depth: number, propId: number): PropSound {
    const kind = this.propKind(depth, propId)
    const sounds = this.caveThemes?.dungeonCaveTheme(
      this.dungeonId ?? '',
      depth
    ).breakSounds
    return (kind && sounds?.[kind]) || 'break'
  }

  /** Cells rail cart `propId` stands pushed along its rail. */
  cartOffset(depth: number, propId: number): number {
    return this.cartOffsets.get(depth)?.get(propId) ?? 0
  }

  /** Record where a rail cart now stands (live push broadcast). */
  setCartOffset(
    entranceId: string,
    depth: number,
    propId: number,
    offset: number
  ) {
    if (!this.storeCartOffset(entranceId, depth, propId, offset)) return
    this.rebuildFloorPassability(depth)
    dungeonPropsRevision.update((n) => n + 1)
  }

  private storeCartOffset(
    entranceId: string,
    depth: number,
    propId: number,
    offset: number
  ): boolean {
    const subject = this.propSubjects.get(`${entranceId}:${depth}:${propId}`)
    if (subject) subject.offset = offset
    if (entranceId !== this.id || this.cartOffset(depth, propId) === offset)
      return false
    let carts = this.cartOffsets.get(depth)
    if (!carts) {
      carts = new Map()
      this.cartOffsets.set(depth, carts)
    }
    if (offset === 0) carts.delete(propId)
    else carts.set(propId, offset)
    return true
  }

  /** Whether a specific prop is already known opened (skip a redundant walk-up). */
  isPropOpened(depth: number, propId: number): boolean {
    return this.openedProps.get(depth)?.has(propId) ?? false
  }

  /**
   * Replace the broken + opened prop sets for a floor from the server's
   * on-entry snapshot, refresh that floor's passability (broken only) and
   * signal the render layer.
   */
  setPropsState(
    entranceId: string,
    depth: number,
    broken: number[],
    opened: number[]
  ) {
    if (entranceId !== this.id) return
    const previousBroken = this.brokenProps.get(depth) ?? EMPTY_BROKEN
    const previousOpened = this.openedProps.get(depth) ?? EMPTY_BROKEN
    const nextBroken = new Set(broken)
    const nextOpened = new Set(opened)
    const removedState =
      hasRemovedMember(previousBroken, nextBroken) ||
      hasRemovedMember(previousOpened, nextOpened)
    this.brokenProps.set(depth, nextBroken)
    this.openedProps.set(depth, nextOpened)
    this.rebuildFloorPassability(depth)
    if (removedState) {
      dungeonPropsResetRevision.update((n) => n + 1)
    }
    dungeonPropsRevision.update((n) => n + 1)
  }

  /** Record a live prop break and report whether it was new. */
  markPropBroken(entranceId: string, depth: number, propId: number): boolean {
    const subject = this.propSubjects.get(`${entranceId}:${depth}:${propId}`)
    if (subject) subject.broken = true
    if (entranceId !== this.id) return false
    let set = this.brokenProps.get(depth)
    if (!set) {
      set = new Set()
      this.brokenProps.set(depth, set)
    }
    if (set.has(propId)) return false
    set.add(propId)
    this.rebuildFloorPassability(depth)
    dungeonPropsRevision.update((n) => n + 1)
    return true
  }

  /** Record a live chest open and report whether it was new. */
  markPropOpened(entranceId: string, depth: number, propId: number): boolean {
    const subject = this.propSubjects.get(`${entranceId}:${depth}:${propId}`)
    if (subject) subject.opened = true
    if (entranceId !== this.id) return false
    let set = this.openedProps.get(depth)
    if (!set) {
      set = new Set()
      this.openedProps.set(depth, set)
    }
    if (set.has(propId)) return false
    set.add(propId)
    dungeonPropsRevision.update((n) => n + 1)
    return true
  }

  get treasureChestOpened(): boolean {
    return this.treasureChestOpenedState
  }

  /** Record the treasure chest opening (live broadcast); the render layer
   *  plays the lid animation off the revision bump. */
  markTreasureChestOpened(entranceId: string): boolean {
    if (entranceId !== this.id || this.treasureChestOpenedState) return false
    this.treasureChestOpenedState = true
    dungeonPropsRevision.update((n) => n + 1)
    return true
  }

  /**
   * Rebuild a floor's wasm passability from its current dynamic state — broken
   * props (open their cells) plus shut interior doors (seal the corridor
   * mouth; the wasm side derives the segments from the layout). Both must go
   * through one call: the floor is regenerated from the layout each time, so
   * applying one set alone would drop the other.
   */
  private rebuildFloorPassability(depth: number) {
    if (!this.id || depth < 1) return
    const broken = Uint32Array.from(this.brokenProps.get(depth) ?? [])
    const open = Uint32Array.from(this.openDoors.get(depth) ?? [])
    const carts = this.cartOffsets.get(depth) ?? new Map<number, number>()
    dungeon_rebuild_floor(
      this.id,
      depth,
      broken,
      open,
      Uint32Array.from(carts.keys()),
      Int32Array.from(carts.values()),
      this.liftState(depth - 1),
      this.liftState(depth)
    )
  }

  private lift(depth: number): LiftView | undefined {
    return this.lifts.get(`${this.id}:${depth}`)
  }

  /** State of the lift whose upper floor is `depth`. */
  liftState(depth: number): LiftState {
    return this.lift(depth)?.state ?? 'Upper'
  }

  setLift(
    entranceId: string,
    depth: number,
    state: LiftState,
    active: boolean
  ) {
    const key = `${entranceId}:${depth}`
    const old = this.lifts.get(key)
    const was = old?.state ?? 'Upper'
    if (!active) this.lifts.delete(key)
    else {
      const underway = LIFT_FACTS[was].moving && LIFT_FACTS[state].moving
      this.lifts.set(key, {
        entranceId,
        depth,
        state,
        movedAt: old && underway ? old.movedAt : performance.now(),
      })
    }
    if (entranceId === this.id) this.rebuildLiftFloors(depth, was, state)
  }

  /** Rebuild the floors a lift's change opens, shuts or clears. */
  private rebuildLiftFloors(depth: number, from: LiftState, to: LiftState) {
    const a = LIFT_FACTS[from]
    const b = LIFT_FACTS[to]
    const moved = a.upper !== b.upper
    const gateMoved = a.moving !== b.moving
    if (moved || (gateMoved && b.upper)) this.rebuildFloorPassability(depth)
    if (moved || (gateMoved && !b.upper))
      this.rebuildFloorPassability(depth + 1)
  }

  /** How far the car of the lift under `depth` stands above its lower floor. */
  liftHeight(depth: number): number {
    const { floorHeight, liftTravelMs } = constants()
    const { upper, moving, down } = LIFT_FACTS[this.liftState(depth)]
    if (!moving) return upper ? floorHeight : 0
    const elapsed = performance.now() - this.lift(depth)!.movedAt
    const t = Math.min(1, elapsed / liftTravelMs)
    const eased = t * t * (3 - 2 * t)
    return floorHeight * (down ? 1 - eased : eased)
  }

  /** Seconds left of a ride under way, else 0. */
  liftSecondsLeft(depth: number): number {
    const lift = this.lift(depth)
    if (!lift || !LIFT_FACTS[lift.state].moving) return 0
    const left = constants().liftTravelMs - (performance.now() - lift.movedAt)
    return Math.max(0, left / 1000)
  }

  /** Upper floor of the lift whose footprint covers this point of `depth`. */
  liftAt(depth: number, x: number, z: number): number | null {
    const layout = this.layoutAt(depth)
    if (!layout || !this.entrance) return null
    const cx = x - this.originX
    const cz = z - this.originZ
    if (onLift(layout.downShaft, cx, cz)) return depth
    return onLift(layout.upShaft, cx, cz) ? depth - 1 : null
  }

  /** Height of the lift car under (x, z), or null off every lift. */
  liftGroundAt(depth: number, x: number, z: number): number | null {
    const upper = this.liftAt(depth, x, z)
    return upper === null
      ? null
      : this.floorY(upper + 1) + this.liftHeight(upper)
  }

  get pendingProp(): PendingPropAction | null {
    return this.pendingPropState
  }

  setPendingProp(pending: PendingPropAction) {
    this.pendingPropState = pending
  }

  clearPendingProp() {
    this.pendingPropState = null
  }

  setDepth(depth: number) {
    currentDungeonDepth.set(depth)
  }

  /** Grid cell of a shaft's entry landing (shallower floor). */
  shaftEntryCell(shaft: DungeonShaft): { x: number; z: number } {
    if (shaft.lift || shaft.crystal) return shaftExitCell(shaft)
    const run = shaft.reversed ? constants().shaftLen - 1 : 0
    return shaft.alongZ
      ? { x: shaft.x, z: shaft.z + run }
      : { x: shaft.x + run, z: shaft.z }
  }

  /** Where a player arriving on `layout`'s floor of this dungeon stands. */
  floorLanding(layout: DungeonFloorLayout) {
    return dungeonFloorLanding(this.entrance!, layout)
  }

  /**
   * World-space XZ rect of the currently-registered dungeon's surface
   * opening. Used by the terrain shader to discard fragments there, opening
   * up the descending stairs. Null when no dungeon is registered.
   */
  entranceHoleRect(): DungeonRect | null {
    const first = this.layoutAt(1)
    if (!first || !this.entrance) return null
    const { shaftW, shaftLen } = constants()
    return shaftHoleRect(
      first.upShaft,
      this.originX,
      this.originZ,
      shaftW,
      shaftLen
    )
  }

  /**
   * Surface entrance structure walls block movement (the player would otherwise
   * walk straight into the open shaft). The covered footprint is a little shed
   * around the stair hole with stone walls on its two run-axis sides and far
   * (deep) end, and a doorway at the entry end; this seals all four so the only
   * way in is the doorway — and that, only while the door is open.
   *
   * Client-only collision at surface Y (the dungeon's own stairwell walls are
   * registered below the surface so they don't catch players walking above).
   * Never blocks underground (depth ≥ 1) or with no dungeon registered.
   *
   * Per edge, mirrors housing's circle test so the player stops ~PLAYER_RADIUS
   * short of the wall instead of burying into it: blocked if the step crosses
   * the wall line outright (anti-tunneling), or if it brings the player within
   * PLAYER_RADIUS of the line from farther out (the escape clause — already
   * inside the radius doesn't block, so you can slide along it or back away).
   */
  entranceBlocksMovement(
    fromX: number,
    fromZ: number,
    toX: number,
    toZ: number
  ): boolean {
    if (!this.active) return false
    if (get(currentDungeonDepth) !== 0) return false
    const first = this.layoutAt(1)
    if (!first) return false

    const shaft = first.upShaft
    const { shaftW, shaftLen } = constants()
    const { inset, coverLen } = shaftCoverRun(shaftLen, shaft.reversed)

    // Covered footprint rect in world space (matches buildDungeonEntranceGroup).
    let x0: number, x1: number, z0: number, z1: number
    if (shaft.alongZ) {
      x0 = this.originX + shaft.x
      x1 = x0 + shaftW
      z0 = this.originZ + shaft.z + inset
      z1 = z0 + coverLen
    } else {
      x0 = this.originX + shaft.x + inset
      x1 = x0 + coverLen
      z0 = this.originZ + shaft.z
      z1 = z0 + shaftW
    }

    // Wall edges: the two run-axis sides + the far (deep) end are always solid;
    // the entry end is the doorway, solid only while the door is shut. Walls use
    // their outer faces (footprint inflated by T) so the 0.3m margin keeps the
    // player off the *visible* wall; the doorway stays on the door panel plane.
    const T = ENTRANCE_WALL_T
    const nonrev = !shaft.reversed
    const doorClosed = !this.isDoorOpen(ENTRANCE_DOOR_DEPTH, ENTRANCE_DOOR_ID)
    const edges: [number, number, number, number][] = []
    if (shaft.alongZ) {
      const xa = x0 - T
      const xb = x1 + T
      const farZ = nonrev ? z1 + T : z0 - T
      const entryZ = nonrev ? z0 : z1
      const sz0 = Math.min(entryZ, farZ)
      const sz1 = Math.max(entryZ, farZ)
      edges.push([xa, sz0, xa, sz1], [xb, sz0, xb, sz1]) // sides
      edges.push([xa, farZ, xb, farZ]) // deep end
      if (doorClosed) edges.push([x0, entryZ, x1, entryZ]) // doorway
    } else {
      const za = z0 - T
      const zb = z1 + T
      const farX = nonrev ? x1 + T : x0 - T
      const entryX = nonrev ? x0 : x1
      const sx0 = Math.min(entryX, farX)
      const sx1 = Math.max(entryX, farX)
      edges.push([sx0, za, sx1, za], [sx0, zb, sx1, zb]) // sides
      edges.push([farX, za, farX, zb]) // deep end
      if (doorClosed) edges.push([entryX, z0, entryX, z1]) // doorway
    }

    for (const [ax, az, bx, bz] of edges) {
      if (segmentBlocksMovement(fromX, fromZ, toX, toZ, ax, az, bx, bz))
        return true
    }
    return false
  }

  /** Whether a door (depth, id) is currently open (default shut). */
  isDoorOpen(depth: number, doorId: number): boolean {
    return this.openDoors.get(depth)?.has(doorId) ?? false
  }

  private setDoorOpen(depth: number, doorId: number, open: boolean) {
    let set = this.openDoors.get(depth)
    if (!set) {
      set = new Set()
      this.openDoors.set(depth, set)
    }
    if (open) set.add(doorId)
    else set.delete(doorId)
  }

  applySubjectDoor(
    entranceId: string,
    depth: number,
    doorId: number,
    isOpen: boolean | null
  ) {
    const key = `${entranceId}:${depth}:${doorId}`
    if (isOpen === null) this.doorSubjects.delete(key)
    else this.doorSubjects.set(key, { entranceId, depth, doorId, open: isOpen })
    if (isOpen !== null && entranceId !== this.id) {
      const entry = getDungeonEntrance(entranceId)
      if (entry) this.enter(entry.id, entry)
    }
    this.applyDoorToggle(entranceId, depth, doorId, isOpen ?? false)
  }

  applySubjectProp(
    entranceId: string,
    depth: number,
    propId: number,
    active: boolean,
    broken: boolean,
    opened: boolean,
    offset: number
  ) {
    const key = `${entranceId}:${depth}:${propId}`
    if (active)
      this.propSubjects.set(key, {
        entranceId,
        depth,
        propId,
        broken,
        opened,
        offset,
      })
    else this.propSubjects.delete(key)
    if (active && entranceId !== this.id) {
      const entry = getDungeonEntrance(entranceId)
      if (entry) this.enter(entry.id, entry)
    }
    if (entranceId !== this.id) return
    const brokenSet = new Set(this.brokenPropsForDepth(depth))
    const openedSet = new Set(this.openedPropsForDepth(depth))
    if (active && broken) brokenSet.add(propId)
    else brokenSet.delete(propId)
    if (active && opened) openedSet.add(propId)
    else openedSet.delete(propId)
    // Out of interest, a cart stays where it was last seen.
    if (active) this.storeCartOffset(entranceId, depth, propId, offset)
    this.setPropsState(entranceId, depth, [...brokenSet], [...openedSet])
  }

  private applyDoorToggle(
    entranceId: string,
    depth: number,
    doorId: number,
    isOpen: boolean
  ) {
    const subject = this.doorSubjects.get(`${entranceId}:${depth}:${doorId}`)
    if (subject) subject.open = isOpen
    if (entranceId !== this.id) return
    this.setDoorOpen(depth, doorId, isOpen)
    // Reflect the new open/shut state into pathfinding so monster AI stops
    // walking through (or now routes around) the door.
    this.rebuildFloorPassability(depth)
  }

  /**
   * Surface-opening rects for *all* registry dungeons, independent of
   * proximity registration. Layouts are generated once (deterministic from
   * the entrance id) and the resulting rects cached. Used to suppress grass
   * over entrances so the opening is always visible, even before the dungeon
   * registers.
   */
  allEntranceHoleRects(): DungeonRect[] {
    const out: DungeonRect[] = []
    for (const e of DUNGEON_ENTRANCES) {
      let rect = this.entranceRectCache.get(e.id)
      if (!rect) {
        // Defensive: if wasm isn't ready yet, skip this entrance without
        // caching so a later call retries (rather than throwing and aborting
        // the grass tile load).
        try {
          const { shaftW, shaftLen } = constants()
          const layouts = dungeon_layout(e.id) as DungeonFloorLayout[]
          const first = layouts[0]
          if (!first) continue
          rect = shaftHoleRect(
            first.upShaft,
            dungeonOriginX(e),
            dungeonOriginZ(e),
            shaftW,
            shaftLen
          )
          this.entranceRectCache.set(e.id, rect)
        } catch {
          continue
        }
      }
      out.push(rect)
    }
    return out
  }

  /**
   * Run position along one of floor `depth`'s shafts, in [0, shaftLen) from the
   * entry (shallow) end, or null off the footprint. `down` picks the shaft
   * descending to `depth + 1` instead of the one arriving at `depth`.
   */
  private shaftRunPos(
    depth: number,
    down: boolean,
    x: number,
    z: number
  ): number | null {
    if (!this.id) return null
    const t = dungeon_shaft_run_pos(this.id, depth, down, x, z)
    return Number.isNaN(t) ? null : t
  }

  /**
   * Ground height on a specific dungeon floor (stair-shaft ramps
   * included), independent of the local player's depth — used for
   * monsters and other entities on arbitrary floors. Null when inactive.
   *
   * The ramp profile itself lives in the shared crate (`dungeon::stairs`):
   * the server accepts a declared dungeon floor only when the reported Y is
   * within its tolerance band, so every client has to compute the same height.
   */
  floorHeightAt(depth: number, x: number, z: number): number | null {
    if (!this.id) return null
    const liftY = this.liftGroundAt(depth, x, z)
    if (liftY !== null) return liftY
    const y = dungeon_floor_height_at(this.id, depth, x, z)
    return Number.isNaN(y) ? null : y
  }

  /**
   * Surface entrance ramp height, or null when (x, z) is off the shaft.
   * Independent of any observer's depth, unlike `sampleHeightAt`.
   */
  entranceRampHeightAt(x: number, z: number): number | null {
    if (!this.id) return null
    const y = dungeon_entrance_ramp_height_at(this.id, x, z)
    return Number.isNaN(y) ? null : y
  }

  /**
   * Ground height for the local player while the dungeon is active, or
   * null when terrain should be used instead (surface, outside shafts).
   */
  sampleHeightAt(x: number, z: number): number | null {
    if (!this.active) return null
    const depth = get(currentDungeonDepth)
    if (depth === 0) return this.entranceRampHeightAt(x, z)
    return this.floorHeightAt(depth, x, z)
  }

  /** Cache static entrance geometry by proximity. */
  updateAutoRegister(x: number, z: number) {
    const r = constants().eventDeliveryRadius
    if (!this.active) {
      for (const e of DUNGEON_ENTRANCES) {
        const dx = shortestWrappedDeltaX(e.x, x)
        const dz = z - e.z
        if (dx * dx + dz * dz < r * r) {
          this.enter(e.id, { x: e.x, y: e.y, z: e.z })
          return
        }
      }
      return
    }
    if (get(currentDungeonDepth) === 0 && this.entrance) {
      const dx = shortestWrappedDeltaX(this.entrance.x, x)
      const dz = z - this.entrance.z
      const d2 = dx * dx + dz * dz
      if (d2 > ENTRANCE_UNREGISTER_DIST * ENTRANCE_UNREGISTER_DIST) {
        this.exit()
      }
    }
  }

  /**
   * Adopt a server-driven floor change (teleport/respawn): activate the
   * covering registry dungeon when needed and set the depth.
   */
  syncFromFloorLevel(floorLevel: number, x: number, z: number) {
    if (floorLevel >= 0) {
      if (this.active) {
        currentDungeonDepth.set(0)
        // Surfacing via a server sync (respawn/teleport) shuts the entrance
        // door locally, mirroring enter()/exit() (the snapshot reply corrects
        // it to the authoritative state if someone left it open).
      }
      return
    }
    const covering = entranceCovering(x, z)
    if (!covering) return
    // Teleports can land in a different dungeon; enter() no-ops on the same id.
    this.enter(covering.id, { x: covering.x, y: covering.y, z: covering.z })
    currentDungeonDepth.set(-floorLevel)
  }
}

export const dungeonManager = new DungeonManager()

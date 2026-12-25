import { unwrapWorldXNear, wrapWorldX } from '../terrain/world-wrap'
import { bridgeManager } from './bridgeManager'
import { dungeonManager } from './dungeonManager'
import { housingManager } from './housingManager'
import { passability_storey_ground_y } from '../wasm/onlinerpg_shared'
import type { TerrainHeightManager } from './terrainHeightManager'
import { FLOOR_THICKNESS } from '../utils/house-dimensions'

export function localPlayerRenderY(
  floorLevel: number,
  x: number,
  y: number,
  z: number
): number {
  if (floorLevel < 0) return y
  const surfaceY = housingManager.floorHeightAt(floorLevel, wrapWorldX(x), z)
  if (surfaceY === null || Math.abs(surfaceY - y) > FLOOR_THICKNESS) return y
  return Math.max(y, surfaceY)
}

/**
 * Ground Y for an entity whose floor level is known but whose Y is not
 * (remote players, NPCs). The local-player equivalent is `sampleHeight` in
 * player-physics, which resolves the dungeon/house floor from the local
 * player's own depth and offset state; here the floor comes in explicitly,
 * so nothing depends on where the *observer* is standing.
 */
export function entityGroundY(
  heightManager: TerrainHeightManager | null,
  floorLevel: number,
  x: number,
  z: number,
  fallbackY: number,
  bridgeReferenceY: number | null = null
): number {
  const wx = wrapWorldX(x)

  if (floorLevel < 0) {
    return dungeonManager.floorHeightAt(-floorLevel, wx, z) ?? fallbackY
  }
  if (floorLevel > 0) {
    return housingManager.floorHeightAt(floorLevel, wx, z) ?? fallbackY
  }

  // Floor 0 still checks both structures: the dungeon entrance ramp and a
  // house stairwell (which spans floors 0..1) are both reported as floor 0
  // until the climber crosses into the floor above.
  const rampY = dungeonManager.entranceRampHeightAt(wx, z)
  if (rampY !== null) return rampY
  const houseY = housingManager.floorHeightAt(0, wx, z)
  if (houseY !== null) return houseY
  const builtY = passability_storey_ground_y(0, wx, z, fallbackY)
  if (!Number.isNaN(builtY)) return builtY
  const deckY = bridgeManager.findDeckYAt(wx, z, bridgeReferenceY)
  if (deckY !== null) return deckY

  // getHeightAtWorldPosition returns 0 for unloaded tiles rather than null,
  // so the guard is what keeps an entity from snapping to sea level.
  if (heightManager?.hasHeightData(wx, z)) {
    return heightManager.getHeightAtWorldPosition(wx, z)
  }
  return fallbackY
}

export function isEntitySegmentBlocked(
  floorLevel: number,
  x0: number,
  z0: number,
  x1: number,
  z1: number,
  y: number
): boolean {
  if (x0 === x1 && z0 === z1) return false
  if (floorLevel < 0 && !dungeonManager.active) return false
  const wx0 = wrapWorldX(x0)
  const wx1 = unwrapWorldXNear(wx0, x1)
  const floor =
    floorLevel < 0 ? dungeonManager.passabilityFloor(-floorLevel) : floorLevel
  if (housingManager.isMovementBlocked(wx0, z0, wx1, z1, floor, y)) return true
  if (floorLevel === 0) {
    if (bridgeManager.isMovementBlocked(wx0, z0, wx1, z1, y)) return true
    if (dungeonManager.entranceBlocksMovement(wx0, z0, wx1, z1)) return true
  }
  return false
}

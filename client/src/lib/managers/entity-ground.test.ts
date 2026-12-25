import { afterEach, describe, expect, it, vi } from 'vitest'
import { bridgeManager } from './bridgeManager'
import { dungeonManager } from './dungeonManager'
import { TerrainHeightManager } from './terrainHeightManager'
import { VERTS_PER_SIDE, encodeHeight } from './terrain-height-types'
import {
  entityGroundY,
  isEntitySegmentBlocked,
  localPlayerRenderY,
} from './entity-ground'
import { housingManager } from './housingManager'
import { houseFloorHeightAt } from './housing-queries'
import { collectFloorGeometry } from '../utils/house-geo-floor'
import { makeRoom } from '../utils/house-room.fixture'
import type { HouseData } from '../types/housing'
import * as terrainFiles from '../network/terrainFileSource'
import { passability_storey_ground_y } from '../wasm/onlinerpg_shared'

vi.mock('../wasm/onlinerpg_shared', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  passability_storey_ground_y: vi.fn(() => NaN),
}))

function fakeHeightManager(
  loaded: boolean,
  height: number
): TerrainHeightManager {
  return {
    hasHeightData: vi.fn(() => loaded),
    getHeightAtWorldPosition: vi.fn(() => height),
  } as unknown as TerrainHeightManager
}

describe('entityGroundY', () => {
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('stands on a built object floor before falling back to terrain', () => {
    vi.mocked(passability_storey_ground_y).mockReturnValueOnce(1.48)
    expect(entityGroundY(fakeHeightManager(true, 1.0), 0, 5, 5, 0)).toBe(1.48)
    expect(entityGroundY(fakeHeightManager(true, 1.0), 0, 5, 5, 0)).toBe(1.0)
  })

  it('renders authoritative house floor centers on the actual slab surface', () => {
    for (const floorLevel of [0, 1]) {
      const room = makeRoom({ floorLevel, sizeX: 4, sizeZ: 4, wallHeight: 3 })
      const house = { origin: { x: 0, y: 0, z: 0 }, rooms: [room] } as HouseData
      const floors: Parameters<typeof collectFloorGeometry>[1] = []
      collectFloorGeometry(room, floors, [])
      floors[0].geo.computeBoundingBox()
      const surfaceY = floors[0].geo.boundingBox!.max.y
      vi.spyOn(housingManager, 'floorHeightAt').mockImplementation(
        (floor, x, z) =>
          houseFloorHeightAt(new Map([['house', house]]), floor, x, z)
      )
      const serverY = floorLevel * 3.1
      expect(localPlayerRenderY(floorLevel, 2, serverY, 2)).toBeCloseTo(
        surfaceY,
        6
      )
      expect(localPlayerRenderY(floorLevel, 2, surfaceY, 2)).toBeCloseTo(
        surfaceY,
        6
      )
      expect(localPlayerRenderY(floorLevel, 2, surfaceY + 0.4, 2)).toBe(
        surfaceY + 0.4
      )
      for (const floor of floors) floor.geo.dispose()
    }
  })

  it('preserves terrain, dungeon and hidden player heights', () => {
    const query = vi
      .spyOn(housingManager, 'floorHeightAt')
      .mockReturnValue(null)
    expect(localPlayerRenderY(0, 2, 8, 2)).toBe(8)
    expect(localPlayerRenderY(-1, 2, -4, 2)).toBe(-4)
    query.mockReturnValue(0.05)
    expect(localPlayerRenderY(0, 2, -10000, 2)).toBe(-10000)
  })

  it('uses loaded terrain at the query coordinates', () => {
    const manager = fakeHeightManager(true, 8.5)

    expect(entityGroundY(manager, 0, 12, 20, 3)).toBe(8.5)
    expect(manager.hasHeightData).toHaveBeenCalledWith(12, 20)
    expect(manager.getHeightAtWorldPosition).toHaveBeenCalledWith(12, 20)
  })

  it('keeps the fallback until terrain data is loaded', () => {
    const manager = fakeHeightManager(false, 8.5)

    expect(entityGroundY(manager, 0, 12, 20, 3)).toBe(3)
    expect(manager.getHeightAtWorldPosition).not.toHaveBeenCalled()
  })

  it('does not snap dungeon entities to outdoor terrain', () => {
    const manager = fakeHeightManager(true, 8.5)

    expect(entityGroundY(manager, -1, 12, 20, 3)).toBe(3)
    expect(manager.hasHeightData).not.toHaveBeenCalled()
  })

  it('passes the reference Y through to the bridge deck query', () => {
    const manager = fakeHeightManager(true, 2.5)
    const findDeck = vi
      .spyOn(bridgeManager, 'findDeckYAt')
      .mockReturnValue(null)

    expect(entityGroundY(manager, 0, 12, 20, 2, 2)).toBe(2.5)
    expect(findDeck).toHaveBeenCalledWith(12, 20, 2)
  })

  it('updates from fallback when height tiles load', async () => {
    const manager = new TerrainHeightManager()
    const heightmap = new Uint16Array(VERTS_PER_SIDE ** 2).fill(
      encodeHeight(8.5)
    )
    vi.spyOn(terrainFiles, 'loadTerrainFile').mockImplementation(async () => ({
      bytes: new Uint8Array(heightmap.buffer.slice(0)),
      cleared: new Uint8Array(512),
    }))
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => ({
        ok: true,
        status: 200,
        arrayBuffer: async () => heightmap.buffer.slice(0),
      }))
    )

    const x = 12
    const z = 20
    const fallbackY = 3
    let renderedY = entityGroundY(manager, 0, x, z, fallbackY)
    const unsubscribe = manager.onHeightChanged(() => {
      renderedY = entityGroundY(manager, 0, x, z, fallbackY)
    })

    expect(renderedY).toBe(fallbackY)

    await Promise.all([
      manager.loadHeightmap(0, 0),
      manager.loadHeightmap(1, 0),
      manager.loadHeightmap(0, 1),
      manager.loadHeightmap(1, 1),
    ])

    expect(renderedY).toBe(8.5)
    unsubscribe()
  })
})

describe('isEntitySegmentBlocked', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('checks the dungeon passability floor when underground', () => {
    vi.spyOn(dungeonManager, 'active', 'get').mockReturnValue(true)
    vi.spyOn(dungeonManager, 'passabilityFloor').mockReturnValue(9)
    const moveSpy = vi
      .spyOn(housingManager, 'isMovementBlocked')
      .mockReturnValue(true)
    const bridgeSpy = vi.spyOn(bridgeManager, 'isMovementBlocked')

    expect(isEntitySegmentBlocked(-3, 1, 2, 3, 4, -12)).toBe(true)
    expect(dungeonManager.passabilityFloor).toHaveBeenCalledWith(3)
    expect(moveSpy).toHaveBeenCalledWith(1, 2, 3, 4, 9, -12)
    expect(bridgeSpy).not.toHaveBeenCalled()
  })

  it('checks surface walls, bridges and dungeon entrance on floor 0', () => {
    vi.spyOn(housingManager, 'isMovementBlocked').mockReturnValue(false)
    const bridgeSpy = vi
      .spyOn(bridgeManager, 'isMovementBlocked')
      .mockReturnValue(false)
    const entranceSpy = vi
      .spyOn(dungeonManager, 'entranceBlocksMovement')
      .mockReturnValue(true)

    expect(isEntitySegmentBlocked(0, 1, 2, 3, 4, 0)).toBe(true)
    expect(bridgeSpy).toHaveBeenCalledWith(1, 2, 3, 4, 0)
    expect(entranceSpy).toHaveBeenCalledWith(1, 2, 3, 4)
  })
})

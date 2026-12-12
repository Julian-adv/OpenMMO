import { describe, expect, it, vi } from 'vitest'
import { currentDungeonDepth, sceneFloorLevel } from '../stores/dungeonStore'
import { playerVisualFloorLevel } from '../stores/housingStore'
import { syncOwnFloor } from './ownFloor'

vi.mock('../managers/dungeonManager', () => ({
  dungeonManager: {
    syncFromFloorLevel: (floor: number) =>
      currentDungeonDepth.set(Math.max(0, -floor)),
  },
}))

function reportedFloors(startFloor: number, destinationFloor?: number) {
  currentDungeonDepth.set(Math.max(0, -startFloor))
  playerVisualFloorLevel.set(Math.max(0, startFloor))
  const reported: number[] = []
  const unsubscribe = sceneFloorLevel.subscribe((floor) => reported.push(floor))
  try {
    syncOwnFloor(destinationFloor, -1451.5, 4754.05)
    return reported.slice(1)
  } finally {
    unsubscribe()
  }
}

describe('server floor synchronization', () => {
  it('matches ability effect floors when descending between dungeon levels', () => {
    expect(reportedFloors(-20, -24)).toEqual([-24])
  })

  it('respawns from a dungeon directly onto the inn storey', () => {
    expect(reportedFloors(-18, 1)).toEqual([1])
  })

  it('teleports from an upper storey directly into a dungeon', () => {
    expect(reportedFloors(1, -2)).toEqual([-2])
  })

  it('keeps an in-place dungeon revive on the same floor', () => {
    expect(reportedFloors(-18, -18)).toEqual([])
  })

  it('defaults an omitted floor to the surface', () => {
    expect(reportedFloors(-18)).toEqual([0])
  })
})

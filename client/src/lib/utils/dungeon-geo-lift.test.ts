import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from 'vitest'
import * as THREE from 'three'
import { dungeonManager } from '../managers/dungeonManager'
import { getDungeonEntrance } from '../data/dungeonDefs'
import { buildDungeonLift, poseDungeonLift } from './dungeon-geo-lift'
import { initSharedWasm } from './ability.fixture'
import { dungeonCtx } from './dungeon-layout.fixture'

const MINE = 'blackvein_mine'

describe('mine lift', () => {
  beforeAll(() => initSharedWasm())
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['performance'] })
    dungeonManager.enter(MINE, getDungeonEntrance(MINE)!)
  })
  afterEach(() => {
    dungeonManager.resetDynamicView()
    dungeonManager.exit()
    vi.useRealTimers()
  })

  const shaft = () => dungeonManager.layoutAt(1)!.downShaft!
  const onCar = () => {
    const [x, z] = shaft().lift!.boarding
    return dungeonManager.cellCenter(1, { x, z })
  }

  it('joins every floor below the first by a 4×4 lift', () => {
    const floors = dungeonManager.floors
    expect(floors[0].upShaft.lift).toBeFalsy()
    for (const floor of floors.slice(1))
      expect(floor.upShaft.lift?.size).toBe(4)
  })

  it('carries whoever stands on it without a jump between the floors', () => {
    const { x, z } = onCar()
    const { liftTravelMs, floorHeight } = dungeonManager.consts
    const top = dungeonManager.floorY(1)
    expect(dungeonManager.floorHeightAt(1, x, z)).toBeCloseTo(top)

    dungeonManager.setLift(MINE, 1, 'DescendingUpper', true)
    vi.advanceTimersByTime(liftTravelMs / 2)
    const before = dungeonManager.floorHeightAt(1, x, z)!
    dungeonManager.setLift(MINE, 1, 'DescendingLower', true)
    expect(dungeonManager.floorHeightAt(2, x, z)).toBeCloseTo(before)
    expect(before).toBeCloseTo(top - floorHeight / 2)

    vi.advanceTimersByTime(liftTravelMs / 2)
    dungeonManager.setLift(MINE, 1, 'Lower', true)
    expect(dungeonManager.floorHeightAt(2, x, z)).toBeCloseTo(
      dungeonManager.floorY(2)
    )
  })

  it('puts the lever outside the car and opens its gates only when docked', () => {
    const ctx = dungeonCtx(dungeonManager.consts.grid)
    const group = new THREE.Group()
    const lift = buildDungeonLift(group, shaft(), 1, true, ctx, 0)!
    const at = lift.lever.position
    expect(
      dungeonManager.liftAt(
        1,
        dungeonManager.originX + at.x,
        dungeonManager.originZ + at.z
      )
    ).toBeNull()
    poseDungeonLift(lift, 0, true, false, 1)
    expect(lift.gates.every((g) => Math.abs(g.pivot.rotation.z) > 1)).toBe(true)
    poseDungeonLift(lift, -2, false, true, 1)
    expect(lift.gates.every((g) => g.pivot.rotation.z === 0)).toBe(true)
    expect(lift.car.position.y).toBe(-2)
  })
})

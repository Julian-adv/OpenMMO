import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import type { InstancedMesh } from 'three'
import { getDungeonEntrance } from '../data/dungeonDefs'
import { dungeonManager, type DungeonShaft } from '../managers/dungeonManager'
import { initSharedWasm } from '../utils/ability.fixture'
import { shaftStepCell } from '../utils/dungeon-shaft'

let module: typeof import('./wet-footprints')

beforeAll(async () => {
  initSharedWasm()
  const ctx = { beginPath: vi.fn(), ellipse: vi.fn(), fill: vi.fn() }
  vi.stubGlobal('document', {
    createElement: () => ({ getContext: () => ctx }),
  })
  module = await import('./wet-footprints')
})

afterAll(() => {
  dungeonManager.exit()
  vi.unstubAllGlobals()
})

function shaftStepWorld(
  depth: number,
  shaft: DungeonShaft,
  stepFromEntry: number
) {
  return dungeonManager.cellCenter(
    depth,
    shaftStepCell(shaft, dungeonManager.consts, stepFromEntry, 0)
  )
}

describe('WetFootprints', () => {
  it('shows prints only across their visible floor range', () => {
    const prints = new module.WetFootprints()
    const mesh = prints.group.children[0] as InstancedMesh
    const opacity = mesh.geometry.getAttribute('aFootprintOpacity')
    const shown = (floorLevel: number) => {
      prints.update(0.01, floorLevel)
      return [
        opacity.getX(0) > 0,
        opacity.getX(1) > 0,
        opacity.getX(2) > 0,
        opacity.getX(3) > 0,
        opacity.getX(4) > 0,
      ]
    }

    prints.emit(0, 1, 0, 0, 1, 1, 0.9, false, 0, Infinity) // surface / 1F
    prints.emit(0, 4, 0, 0, 1, -1, 0.9, false, 1, Infinity) // house 2F
    prints.emit(0, -1, 0, 0, 1, 1, 0.9, false, -1, Infinity) // entrance stairs
    prints.emit(0, -3, 0, 0, 1, -1, 0.9, false, -1, -1) // dungeon floor 1
    prints.emit(0, -5, 0, 0, 1, 1, 0.9, false, -2, -1) // floor 1<->2 stairs

    expect(shown(1)).toEqual([true, true, true, false, false])
    expect(shown(0)).toEqual([true, false, true, false, false])
    expect(shown(-1)).toEqual([false, false, true, true, true])
    expect(shown(-2)).toEqual([false, false, false, false, true])
    expect(shown(-3)).toEqual([false, false, false, false, false])
    expect(mesh.visible).toBe(false)
    expect(shown(0)).toEqual([true, false, true, false, false])
    expect(mesh.visible).toBe(true)
    prints.dispose()
  })

  it('resolves floor ranges for stairs, house storeys, and dungeon rooms', () => {
    const { resolveFootprintFloorRange } = module
    expect(resolveFootprintFloorRange(0, null, null)).toEqual([0, Infinity])
    expect(resolveFootprintFloorRange(1, null, 1)).toEqual([1, Infinity])
    expect(resolveFootprintFloorRange(1, null, 0)).toEqual([0, Infinity])
    expect(resolveFootprintFloorRange(0, [-1, 0], null)).toEqual([-1, Infinity])
    expect(resolveFootprintFloorRange(-1, [-1, 0], null)).toEqual([
      -1,
      Infinity,
    ])
    expect(resolveFootprintFloorRange(-1, [-2, -1], null)).toEqual([-2, -1])
    expect(resolveFootprintFloorRange(-2, null, null)).toEqual([-2, -2])
  })

  it('detects dungeon stair spans without capturing surface grass or mine lifts', () => {
    const crypt = getDungeonEntrance('old_crypt')!
    dungeonManager.enter(crypt.id, crypt)
    const floor1 = dungeonManager.layoutAt(1)!

    // Deep step on the entrance ramp sits below sea level while floorLevel is still 0.
    const deepEntranceStep = shaftStepWorld(1, floor1.upShaft, 5)
    const rampY = dungeonManager.entranceRampHeightAt(
      deepEntranceStep.x,
      deepEntranceStep.z
    )!
    expect(rampY).toBeLessThan(0)
    expect(
      dungeonManager.stairFloorSpan(
        0,
        deepEntranceStep.x,
        rampY,
        deepEntranceStep.z
      )
    ).toEqual([-1, 0])
    // Walking on the surface terrain above the buried end of the entrance shaft is not on the ramp.
    expect(
      dungeonManager.stairFloorSpan(
        0,
        deepEntranceStep.x,
        crypt.y,
        deepEntranceStep.z
      )
    ).toBeNull()

    const bottomLanding = dungeonManager.floorLanding(floor1)
    expect(
      dungeonManager.stairFloorSpan(
        -1,
        bottomLanding.x,
        bottomLanding.y,
        bottomLanding.z
      )
    ).toEqual([-1, 0])

    const interFloorStep = shaftStepWorld(1, floor1.downShaft!, 3)
    const interFloorY = dungeonManager.floorHeightAt(
      1,
      interFloorStep.x,
      interFloorStep.z
    )!
    expect(
      dungeonManager.stairFloorSpan(
        -1,
        interFloorStep.x,
        interFloorY,
        interFloorStep.z
      )
    ).toEqual([-2, -1])

    const floor2 = dungeonManager.layoutAt(2)!
    const floor2Landing = dungeonManager.floorLanding(floor2)
    expect(
      dungeonManager.stairFloorSpan(
        -2,
        floor2Landing.x,
        floor2Landing.y,
        floor2Landing.z
      )
    ).toEqual([-2, -1])

    // Mine lifts move vertically and should not share static stair spans.
    const mine = getDungeonEntrance('blackvein_mine')!
    dungeonManager.enter(mine.id, mine)
    const liftFloor = dungeonManager.floors.find((f) => f.downShaft?.lift)
    expect(liftFloor).toBeDefined()
    const liftCell = dungeonManager.cellCenter(liftFloor!.depth, {
      x: liftFloor!.downShaft!.x,
      z: liftFloor!.downShaft!.z,
    })
    expect(
      dungeonManager.stairFloorSpan(
        -liftFloor!.depth,
        liftCell.x,
        liftCell.y,
        liftCell.z
      )
    ).toBeNull()
  })
})

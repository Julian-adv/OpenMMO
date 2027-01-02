import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { dungeonManager } from '../managers/dungeonManager'
import { getDungeonEntrance } from '../data/dungeonDefs'
import { dungeonKillGoal, titleStrBonus } from '../data/titleDefs'
import { initSharedWasm } from './ability.fixture'
import { buildCaveCrystals, buildTeleportCrystal } from './dungeon-crystals'
import { DUNGEON_CRYSTAL_THEME, dungeonCaveTheme } from './dungeon-cave-themes'
import { buildDungeonFloorGroup, disposeDungeonGroup } from './dungeon-geometry'
import { dungeonCtx } from './dungeon-layout.fixture'
import { HOUSING_TEXTURES } from './housing-textures'

const HALL = 'echo_hall'

describe('crystal cave', () => {
  beforeAll(() => {
    initSharedWasm()
    dungeonManager.enter(HALL, getDungeonEntrance(HALL)!)
  })
  afterAll(() => dungeonManager.exit())

  it('joins its floors by crystals and the surface by stairs', () => {
    const floors = dungeonManager.floors
    expect(floors).toHaveLength(3)
    expect(buildTeleportCrystal(floors[0].upShaft)).toBeNull()
    for (const [upper, lower] of [
      [floors[0], floors[1]],
      [floors[1], floors[2]],
    ]) {
      const down = buildTeleportCrystal(upper.downShaft)!
      const up = buildTeleportCrystal(lower.upShaft)!
      expect(down.position).toEqual(up.position)
      expect(dungeonManager.floorLanding(lower)).toMatchObject(
        dungeonManager.cellCenter(lower.depth, {
          x: down.position.x - 1,
          z: down.position.z + 1,
        })
      )
    }
    expect(floors[2].downShaft).toBeFalsy()
  })

  it('draws every floor in violet rock without stairs or a hole', () => {
    const ctx = dungeonCtx(dungeonManager.consts.grid)
    for (const floor of dungeonManager.floors) {
      const cave = dungeonCaveTheme(HALL, floor.depth)
      expect(cave).toBe(DUNGEON_CRYSTAL_THEME)
      expect(HOUSING_TEXTURES[cave.wallTexture].mapUrl).toContain(
        'cave-crystal'
      )
      const built = buildDungeonFloorGroup(floor, ctx, [], HALL)
      expect(built.lifts).toHaveLength(0)
      for (const run of built.wallRuns)
        expect(run.mesh.userData.textureIndex).toBe(cave.wallTexture)
      const box = new THREE.Box3().setFromObject(built.group.children[0])
      expect(box.min.y).toBeGreaterThan(-1)
      const shaft = floor.downShaft
      if (shaft) {
        const ray = new THREE.Raycaster(
          new THREE.Vector3(shaft.x + 1, 5, shaft.z + 1),
          new THREE.Vector3(0, -1, 0)
        )
        built.group.updateMatrixWorld(true)
        expect(ray.intersectObject(built.group, true)[0].point.y).toBeCloseTo(0)
      }
      disposeDungeonGroup(built.group)
    }
  })

  it('stands one cluster and one light on every wall crystal', () => {
    for (const { props } of dungeonManager.floors) {
      const { meshes, glows } = buildCaveCrystals(props)
      const count = props.filter((p) => p.kind === 'cave_crystal').length
      expect(count).toBeGreaterThan(20)
      expect(glows).toHaveLength(count)
      expect(meshes.reduce((n, m) => n + m.count, 0)).toBe(count)
      expect(meshes.length).toBeLessThanOrEqual(3)
    }
  })

  it('knows the kills its title takes and what the title lends', () => {
    expect(dungeonKillGoal(HALL)).toBe(10_000)
    expect(dungeonKillGoal('old_crypt')).toBeUndefined()
    expect(titleStrBonus('echo_hall_10000')).toBe(1)
    expect(titleStrBonus('goblin_slayer')).toBe(0)
  })
})

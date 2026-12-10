import { beforeAll, describe, expect, it } from 'vitest'
import { initSharedWasm } from './ability.fixture'
import { dungeonCtx } from './dungeon-layout.fixture'
import {
  buildEntranceDecorLayout,
  MINE_ENTRANCE_MODELS,
} from './dungeon-entrance-decor'

beforeAll(() => initSharedWasm())

const CTX = dungeonCtx(80)

describe('dungeon entrance decor', () => {
  it('delegates crypt dungeons to graveyard layouts', () => {
    const shaft = { x: 37, z: 39, alongZ: false, reversed: false }
    const layout = buildEntranceDecorLayout('skeleton_crypt', shaft, CTX)
    expect(layout).not.toBeNull()
    expect(layout!.shell?.model).toBe('objects/entrance_shell_crypt.glb')
    expect(layout!.lights).toHaveLength(2)
    expect(layout!.props.some((p) => p.model.includes('graveyard_'))).toBe(true)
  })

  it('builds blackvein_mine entrance with all 12 models and an unobstructed walkway', () => {
    const shaft = { x: 37, z: 39, alongZ: false, reversed: false }
    const layout = buildEntranceDecorLayout('blackvein_mine', shaft, CTX)
    expect(layout).not.toBeNull()
    expect(layout!.shell?.model).toBe('objects/entrance_shell_mine.glb')

    const models = new Set(layout!.props.map((p) => p.model))
    expect([...models].sort()).toEqual(
      Object.values(MINE_ENTRANCE_MODELS).sort()
    )
    expect(layout!.lights).toHaveLength(2)

    const pads = layout!.props.filter(
      (p) => p.model === MINE_ENTRANCE_MODELS.mine_gravel_pad
    )
    expect(pads.length).toBeGreaterThanOrEqual(4)

    const blockingProps = layout!.props.filter(
      (p) =>
        p.model !== MINE_ENTRANCE_MODELS.mine_gravel_pad &&
        p.model !== MINE_ENTRANCE_MODELS.mine_yard_gate
    )
    for (const pad of pads) {
      for (const prop of blockingProps) {
        const d = Math.hypot(prop.x - pad.x, prop.z - pad.z)
        expect(d, `${prop.model} blocks mine walkway`).toBeGreaterThan(1.3)
      }
    }
  })

  it('returns null for undecorated dungeons', () => {
    const shaft = { x: 39, z: 37, alongZ: true, reversed: true }
    expect(buildEntranceDecorLayout('orc_warrens', shaft, CTX)).toBeNull()
  })
})

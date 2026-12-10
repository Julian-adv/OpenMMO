import { beforeAll, describe, expect, it } from 'vitest'
import { initSharedWasm } from './ability.fixture'
import { dungeonCtx } from './dungeon-layout.fixture'
import {
  buildGraveyardLayout,
  GRAVEYARD_PROP_MODELS,
  isGraveyardDungeon,
  type GraveyardPropKind,
} from './dungeon-graveyard'

beforeAll(() => initSharedWasm())

const CTX = dungeonCtx(80)

describe('dungeon graveyard layout', () => {
  it('enables graveyard layouts for old_crypt, skeleton_crypt, and bone_ossuary only', () => {
    expect(isGraveyardDungeon('old_crypt')).toBe(true)
    expect(isGraveyardDungeon('skeleton_crypt')).toBe(true)
    expect(isGraveyardDungeon('bone_ossuary')).toBe(true)
    expect(isGraveyardDungeon('orc_warrens')).toBe(false)
    expect(isGraveyardDungeon('stone_garden')).toBe(false)
    expect(
      buildGraveyardLayout(
        'orc_warrens',
        { x: 39, z: 37, alongZ: true, reversed: true },
        CTX
      )
    ).toBeNull()
  })

  it.each([
    ['old_crypt', { x: 37, z: 39, alongZ: false, reversed: false }],
    ['skeleton_crypt', { x: 37, z: 39, alongZ: false, reversed: false }],
    ['bone_ossuary', { x: 39, z: 37, alongZ: true, reversed: true }],
  ] as const)(
    '%s uses all 9 prop models and keeps the central doorway walkway clear',
    (dungeonId, shaft) => {
      const layout = buildGraveyardLayout(dungeonId, shaft, CTX)
      expect(layout).not.toBeNull()
      const kinds = new Set<GraveyardPropKind>(layout!.props.map((p) => p.kind))
      expect([...kinds].sort()).toEqual(
        Object.keys(GRAVEYARD_PROP_MODELS).sort()
      )
      expect(
        layout!.props.filter((p) => p.kind === 'graveyard_iron_gate')
      ).toHaveLength(2)
      expect(layout!.braziers).toHaveLength(2)
      expect(layout!.flagstones.length).toBeGreaterThanOrEqual(3)

      for (const stone of layout!.flagstones) {
        for (const prop of layout!.props) {
          const d = Math.hypot(prop.x - stone.x, prop.z - stone.z)
          expect(d, `${dungeonId} ${prop.kind} blocks walkway`).toBeGreaterThan(
            1.25
          )
        }
      }
    }
  )

  it('keeps old_crypt compact so it stays clear of surrounding Aldermark houses', () => {
    const shaft = { x: 37, z: 39, alongZ: false, reversed: false }
    const layout = buildGraveyardLayout('old_crypt', shaft, CTX)!
    for (const prop of layout.props) {
      const d = Math.hypot(prop.x - 40, prop.z - 40)
      expect(d, `${prop.kind} too far from old_crypt center`).toBeLessThan(10.5)
    }
  })
})

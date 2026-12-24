import { readFileSync, writeFileSync } from 'node:fs'
import { beforeAll, expect, it } from 'vitest'
import dungeons from '../../../../data/dungeons.json'
import type { DungeonFloorLayout } from '../managers/dungeonManager'
import { dungeon_layout } from '../wasm/onlinerpg_shared'
import { initSharedWasm } from './ability.fixture'
import { dungeonCtx } from './dungeon-layout.fixture'
import { buildYardObstacles } from './dungeon-yard-obstacles'

const TABLE = new URL(
  '../../../../shared/src/dungeon/yards.json',
  import.meta.url
)

beforeAll(() => initSharedWasm())

// After moving entrance decor: UPDATE_YARDS=1 npx vitest run dungeon-yard-obstacles, then build:wasm.
it('keeps the embedded yard collision in step with the decor', () => {
  const table = Object.fromEntries(
    Object.keys(dungeons).flatMap((id) => {
      const [first] = dungeon_layout(id) as DungeonFloorLayout[]
      const yard = buildYardObstacles(id, first.upShaft, dungeonCtx(80))
      return yard ? [[id, yard]] : []
    })
  )
  if (process.env.UPDATE_YARDS)
    writeFileSync(TABLE, JSON.stringify(table, null, 2) + '\n')
  expect(JSON.parse(readFileSync(TABLE, 'utf8'))).toEqual(table)
})

/** Entrance metadata; shared WASM generates layouts from the source CSV. */
import dungeonsJson from '../../../../data/dungeons.json'

export interface DungeonEntranceDef {
  id: string
  name: string
  x: number
  y: number
  z: number
  /** Semicolon-separated guaranteed chest drops. */
  chestDrops?: string
  /** Layout settings are embedded separately in shared WASM. */
  floors?: number
  boss?: string
  chestTier?: number
  entranceDir?: string
  keyPrefix?: string
  spawnGroup?: string
  /** Semicolon-separated `item:chance` rolls only this chest makes. */
  chestRolls?: string
  /** Floor plan generator; blank = rooms, `mine` = corridors and forks,
   *  `temple` = wide marble chambers. */
  layoutStyle?: string
  /** Kill XP in percent; blank = 100. */
  xpPercent?: number
  /** Kills and floors here yield no items or gold. */
  noLoot?: boolean
}

const entrancesById: Record<string, DungeonEntranceDef> = dungeonsJson
export const DUNGEON_ENTRANCES = Object.values(entrancesById)

export function getDungeonEntrance(id: string | null) {
  return id !== null && Object.hasOwn(entrancesById, id)
    ? entrancesById[id]
    : undefined
}

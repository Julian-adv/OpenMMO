import { DUNGEON_ENTRANCES } from '../data/dungeonDefs'
import { HOUSING_TEXTURES } from './housing-textures'
import type { PropSound } from '../managers/sfxManager'
import {
  DUNGEON_DOOR_TEXTURE_IDX,
  DUNGEON_WALL_TEXTURE_IDX,
} from './dungeon-geo-constants'

function theme(
  id: string,
  {
    masonry = false,
    propModels = {},
    treasureChest,
    hallColumn,
    entrance,
    roomDoor,
    bareRooms = false,
    breakSounds = {},
  }: {
    masonry?: boolean
    propModels?: Record<string, string>
    treasureChest?: string
    hallColumn?: string
    entrance?: { door: string; column: string }
    /** Rooms walled in this theme's stone, with doors of this texture. */
    roomDoor?: string
    /** Rooms in this theme's rock too, without doors. */
    bareRooms?: boolean
    breakSounds?: Record<string, PropSound>
  } = {}
) {
  const dungeonTexture = (name: string) =>
    HOUSING_TEXTURES.findIndex(
      (entry) => entry.mapUrl === `/textures/dungeon/${name}.webp`
    )
  const texture = (surface: string) => dungeonTexture(`cave-${id}-${surface}`)
  return {
    id,
    /** Laid blocks and tiles rather than bare rock. */
    masonry,
    wallTexture: texture('wall'),
    floorTexture: texture('floor'),
    /** Catalog ids drawn in place of a prop's usual model. */
    propModels,
    /** The final floor's chest, when not the plain animated one. */
    treasureChest,
    /** Drawn over a hall's rock pillars, which still block as rock. */
    hallColumn,
    /** Rooms take the theme's own wall and floor. */
    themedRooms: !!roomDoor || bareRooms,
    roomWallTexture:
      roomDoor || bareRooms ? texture('wall') : DUNGEON_WALL_TEXTURE_IDX,
    roomDoorTexture: roomDoor
      ? dungeonTexture(roomDoor)
      : DUNGEON_DOOR_TEXTURE_IDX,
    /** Heard when a breakable prop of a kind shatters, if not wood. */
    breakSounds,
    /** A temple-style surface entrance in this theme's stone. */
    entrance: entrance && {
      wallTexture: texture('wall'),
      roofTexture: texture('floor'),
      doorTexture: dungeonTexture(entrance.door),
      column: entrance.column,
    },
  }
}

export const DUNGEON_CAVE_THEMES = [
  theme('limestone'),
  theme('moss'),
  theme('masonry', { masonry: true }),
]

/** Marble for every floor of a `layoutStyle=temple` dungeon, rooms included. */
export const DUNGEON_TEMPLE_THEME = theme('temple', {
  masonry: true,
  propModels: {
    barrel: 'temple_amphora',
    barrel_broken: 'temple_amphora_broken',
    crate: 'garden_petrified_adventurer',
    crate_pieces: 'garden_petrified_adventurer_rubble',
    chest_animated: 'garden_stone_chest',
  },
  treasureChest: 'garden_relic_chest',
  hallColumn: 'temple_column',
  entrance: { door: 'temple-door', column: 'temple_column' },
  roomDoor: 'temple-door',
  breakSounds: { crate: 'breakStatue', barrel: 'breakPottery' },
})

/** Violet rock for every floor of a `layoutStyle=crystal` dungeon. */
export const DUNGEON_CRYSTAL_THEME = theme('crystal', { bareRooms: true })

const styleThemes = {
  temple: DUNGEON_TEMPLE_THEME,
  crystal: DUNGEON_CRYSTAL_THEME,
}
const THEMES_BY_DUNGEON = new Map(
  DUNGEON_ENTRANCES.flatMap(({ id, layoutStyle }) =>
    layoutStyle === 'temple' || layoutStyle === 'crystal'
      ? [[id, styleThemes[layoutStyle]] as const]
      : []
  )
)

export function dungeonCaveSeed(dungeonId: string, depth: number): number {
  let hash = 2166136261
  for (const char of dungeonId) {
    hash = Math.imul(hash ^ char.charCodeAt(0), 16777619)
  }
  return ((hash >>> 0) + depth - 1) >>> 0
}

export function dungeonCaveTheme(dungeonId: string, depth: number) {
  return (
    THEMES_BY_DUNGEON.get(dungeonId) ??
    DUNGEON_CAVE_THEMES[
      dungeonCaveSeed(dungeonId, depth) % DUNGEON_CAVE_THEMES.length
    ]
  )
}

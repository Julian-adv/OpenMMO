import { clearBundle } from '../../stores/bundleStore'
import { manaState } from '../../stores/manaStore'
import { tempHealth } from '../../stores/playerHealthDisplay'
import { resetChargeStrikes } from '../../stores/chargeStrikeStore'
import { resetTeleportEffects } from '../../stores/teleportEffectStore'
import { get, type Readable } from 'svelte/store'
import {
  WATCHER_SELF_ID,
  clearWatchMarker,
  setWatchMarker,
  watchMode,
  watchWaiting,
  watchedPlayerId,
} from '../../stores/watchStore'
import {
  gameStore,
  resetGameStore,
  isAdminUser,
  localInvisible,
  serverNotice,
} from '../../stores/gameStore'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import { monsterManager } from '../../managers/monsterManager'
import { housingManager } from '../../managers/housingManager'
import { objectManager } from '../../managers/objectManager'
import { applySeasonalEvents } from '../../stores/seasonalEventStore'
import { groundItemManager } from '../../managers/groundItemManager'
import { dungeonManager } from '../../managers/dungeonManager'
import { resetFences } from '../../stores/fenceStore'
import { resetEstateStorage } from '../../stores/estateStorageStore'
import { resetHousePlacement } from '../../stores/housePlacementStore'
import { setCapeUploadToken, getTerrainApiUrl } from '../../utils/networkUtils'
import { campfireManager } from '../../managers/campfireManager'
import { stallManager } from '../../managers/stallManager'
import { tipHatManager } from '../../managers/tipHatManager'
import { mealManager } from '../../managers/mealManager'
import { closeInteractionWindows } from '../../stores/interactionWindows'
import { removeBobber } from '../../stores/fishingStore'
import { resetPartyStores } from '../../stores/partyStore'
import { resetFriendStores } from '../../stores/friendStore'
import { setAdminFollow } from '../../stores/followStore'
import { resetBookmarks } from '../../stores/bookmarkStore'
import {
  editorHeightManager,
  editorTreeDataManager,
  editorGrassDataManager,
  editorSplatManager,
} from '../../stores/editorStore'
import { setServerGameTime } from '../../stores/timeStore'
import { setWeather } from '../../stores/weatherStore'
import { stopMusicPerformance } from '../../managers/musicPerformance'
import { refreshBardZone } from '../../managers/bardZone'
import { clearDanceBeat } from '../../stores/danceBeatStore'
import { syncOwnFloor } from '../ownFloor'
import { shortestWrappedDeltaX } from '../../terrain/world-wrap'
import type {
  AccountCharacter,
  CharacterAttributes,
  ServerGroundItem,
  ServerMonster,
  ServerPlayer,
} from '../networkTypes'
import { worldView, type WorldUpdate } from '../worldView'
import { TerrainSnapshots, type TerrainSnapshot } from '../terrainSnapshots'
import {
  type HandlerMap,
  addRemotePlayerToState,
  addSystemMessage,
  attachRemotePlayer,
  remoteObjectInteractions,
  resetRemotePlayers,
  toLocalPlayer,
} from './context'
import { stopPlayerInstrument } from './audio'

function clearWorldEntities() {
  housingManager.resetView()
  resetTerrainDownloads()
  resetFences()
  resetEstateStorage()
  dungeonManager.resetDynamicView()
  clearDynamicEntities()
}

function clearDynamicEntities() {
  gameStore.update((state) => {
    for (const id of state.otherPlayers.keys()) {
      stopMusicPerformance(id)
      stopPlayerInstrument(id)
      removeBobber(id)
      clearDanceBeat(id)
    }
    state.otherPlayers.clear()
    return state
  })
  resetRemotePlayers()
  monsterManager.reset()
  clearBundle()
  groundItemManager.reset()
  campfireManager.reset()
  stallManager.reset()
  tipHatManager.reset()
  mealManager.reset()
}

function replaceEntities<T>(
  manager: { reset(): void; spawn(item: T): void },
  items: T[] | undefined
) {
  manager.reset()
  if (items) for (const item of items) manager.spawn(item)
}

function refreshTilesAfterHeights(
  store: Readable<{
    refreshTiles(tiles: [number, number][]): Promise<void> | void
  } | null>,
  tiles: [number, number][] | undefined
) {
  const manager = get(store)
  if (!manager) return
  void pendingHeightTileRefresh
    .catch(() => {})
    .then(() => manager.refreshTiles(tiles ?? []))
}

const terrainSnapshots = new Map<string, TerrainSnapshot>()
const terrainDownloads = new TerrainSnapshots(
  getTerrainApiUrl,
  (tile) => {
    terrainSnapshots.set(`${tile.tile_x},${tile.tile_z}`, tile)
    applyTerrainSnapshots([tile])
  },
  () => resyncWorld()
)
export function terrainSnapshotKeys(): Iterable<string> {
  return terrainSnapshots.keys()
}
export function resetTerrainDownloads() {
  if (resyncTimer !== undefined) {
    clearTimeout(resyncTimer)
    resyncTimer = undefined
  }
  terrainDownloads.reset()
  terrainSnapshots.clear()
  worldView.pendingTerrain.clear()
}
let requestResync = () => {}
let resyncTimer: ReturnType<typeof setTimeout> | undefined
function scheduleResync() {
  if (resyncTimer !== undefined) return
  resyncTimer = setTimeout(() => {
    resyncTimer = undefined
    if (!worldView.synchronized) {
      requestResync()
      scheduleResync()
    }
  }, 1000)
}
function resyncWorld() {
  worldView.synchronized = false
  requestResync()
  scheduleResync()
}
function applyTerrainSnapshots(
  tiles: Iterable<TerrainSnapshot> = terrainSnapshots.values()
) {
  const heights = get(editorHeightManager)
  const trees = get(editorTreeDataManager)
  const grass = get(editorGrassDataManager)
  const splat = get(editorSplatManager)
  if (!heights || !trees || !grass || !splat) return
  try {
    for (const tile of tiles) {
      heights.applySnapshot(tile.tile_x, tile.tile_z, tile.height)
      splat.setSplatmap(tile.tile_x, tile.tile_z, new Uint8Array(tile.splat))
      const mask = tile.cleared
      trees.applyLandscapingMask(tile.tile_x, tile.tile_z, mask)
      grass.applyLandscapingMask(tile.tile_x, tile.tile_z, mask)
      trees.applySnapshot(tile.tile_x, tile.tile_z, tile.trees)
      grass.applySnapshot(tile.tile_x, tile.tile_z, tile.grass)
      worldView.pendingTerrain.delete(`${tile.tile_x},${tile.tile_z}`)
    }
  } catch (error) {
    console.error('Terrain snapshot remains pending', error)
    resyncWorld()
  }
}
editorHeightManager.subscribe(() => applyTerrainSnapshots())
editorTreeDataManager.subscribe(() => applyTerrainSnapshots())
editorGrassDataManager.subscribe(() => applyTerrainSnapshots())
editorSplatManager.subscribe(() => applyTerrainSnapshots())

let pendingHeightTileRefresh: Promise<void> = Promise.resolve()

export function setResyncCallback(resync: () => void) {
  requestResync = resync
}

export const sessionWorldHandlers: HandlerMap = {
  TerrainTileVersion(data) {
    const key = `${data.tile_x},${data.tile_z}`
    terrainSnapshots.delete(key)
    worldView.pendingTerrain.add(key)
    terrainDownloads.set(data)
  },
  WorldUpdate(data, ctx) {
    const update = data as WorldUpdate
    const previousEpoch = worldView.epoch
    if (!worldView.accept(update)) {
      if (!worldView.synchronized) resyncWorld()
      return
    }
    if (update.reset) {
      if (previousEpoch !== worldView.epoch) {
        worldView.staticReady = false
        objectManager.resetWorld()
      }
      clearWorldEntities()
    }
    for (const event of update.events) {
      if (
        (event.change === 'Leave' || event.change === 'Delete') &&
        event.subject.startsWith('terrain:')
      ) {
        const key = event.subject.slice(8)
        terrainDownloads.remove(key)
        terrainSnapshots.delete(key)
        worldView.pendingTerrain.delete(key)
      }
      for (const message of event.messages) {
        if (
          event.change === 'Leave' &&
          typeof message === 'object' &&
          message &&
          ('PlayerDisappeared' in message || 'MonsterRemoved' in message)
        ) {
          const generation = worldView.generation
          const epoch = worldView.epoch
          const deadline = performance.now() + 10000
          const isPlayer = event.subject.startsWith('player:')
          const id = event.subject.slice(event.subject.indexOf(':') + 1)
          const playerId = isPlayer ? Number(id) : 0
          const finish = () => {
            if (
              worldView.epoch !== epoch ||
              worldView.generation !== generation ||
              worldView.subjects.has(event.subject)
            )
              return
            let interpolating = false
            if (isPlayer) {
              interpolating = remotePlayerManager.isInterpolating(playerId)
            } else {
              const monster = monsterManager.monsters.get(id)
              const target = monster?.targetPosition
              interpolating =
                !!monster &&
                !!target &&
                (monster.state === 'walk' || monster.state === 'run') &&
                Math.hypot(
                  shortestWrappedDeltaX(monster.position.x, target.x),
                  monster.position.z - target.z
                ) > 0.2
            }
            if (interpolating && performance.now() < deadline)
              setTimeout(finish, 50)
            else ctx.dispatch(message)
          }
          setTimeout(finish, 0)
        } else ctx.dispatch(message)
      }
    }
    if (update.reset && worldView.synchronized)
      housingManager.completeSnapshot()
    if (!worldView.synchronized) resyncWorld()
  },
  AuthSuccess(data, ctx) {
    const characters = (data.characters as AccountCharacter[]) ?? []
    setCapeUploadToken(data.cape_upload_token || null)
    ctx.events.authSuccess.emit({
      accountName: data.account_name,
      characters,
      playing: data.playing ?? null,
    })
  },
  AuthError(data, ctx) {
    console.warn('Authentication error:', data.message)
    ctx.events.authError.emit(data.message)
  },
  WatchWaiting(_data, ctx) {
    watchWaiting.set(true)
    clearWatchMarker()
    closeInteractionWindows()
    resetBookmarks()
    resetTeleportEffects()
    worldView.synchronized = false
    // The last place stays on screen until the next character joins.
    clearDynamicEntities()
    ctx.events.watchWaiting.emit()
  },
  WatchTarget(data, ctx) {
    ctx.events.watchTarget.emit(data.character as AccountCharacter)
  },
  WatchMarker(data) {
    setWatchMarker(data.x, data.y, data.z, data.floor_level)
  },
  JoinSuccess(data, ctx) {
    if (watchMode) {
      closeInteractionWindows()
      resetBookmarks()
      clearWorldEntities()
      watchedPlayerId.set(data.player.id)
    }
    watchWaiting.set(false)
    clearWatchMarker()
    resetTeleportEffects()
    remoteObjectInteractions.clear()
    worldView.synchronized = false
    housingManager.resetView()
    scheduleResync()
    manaState.set(null)
    tempHealth.set(0)
    resetChargeStrikes()
    resetFences()
    resetHousePlacement()
    resetEstateStorage()
    const serverPlayer: ServerPlayer = data.player
    console.log('Join successful, received player data:', serverPlayer)
    isAdminUser.set(data.is_admin === true)
    localInvisible.set(false)
    const player = toLocalPlayer(
      watchMode ? { ...serverPlayer, id: WATCHER_SELF_ID } : serverPlayer
    )
    gameStore.update((state) => {
      if (watchMode) addRemotePlayerToState(state, serverPlayer)
      return { ...state, currentPlayer: player }
    })
    // Players who logged out inside a dungeon reconnect there.
    syncOwnFloor(
      serverPlayer.floor_level,
      serverPlayer.position.x,
      serverPlayer.position.z
    )
    ctx.events.joinSuccess.emit()
  },
  CharacterCreated(data, ctx) {
    const character: AccountCharacter = data.character
    ctx.events.characterCreated.emit(character)
  },
  CharacterStatsRolled(data, ctx) {
    const attributes: CharacterAttributes = data.attributes
    ctx.events.characterStatsRolled.emit({
      attributes,
      maxHp: data.max_hp,
    })
  },
  CharacterDeletionScheduled(data, ctx) {
    ctx.events.characterDeletionChanged.emit({
      characterId: data.character_id,
      deletionDueAt: data.deletion_due_at,
    })
  },
  CharacterDeletionCancelled(data, ctx) {
    ctx.events.characterDeletionChanged.emit({
      characterId: data.character_id,
      deletionDueAt: null,
    })
  },
  CharacterDeleted(data, ctx) {
    ctx.events.characterDeleted.emit(data.character_id)
  },
  CharacterRenameRequired(data, ctx) {
    ctx.events.characterRenameRequired.emit(data.character_id)
  },
  CharacterRenamed(data, ctx) {
    ctx.events.characterRenamed.emit({
      characterId: data.character_id,
      name: data.name,
    })
  },
  CharacterError(data, ctx) {
    ctx.events.characterError.emit(data.message)
  },
  GameState(data) {
    // Clear stale party/friend state from any previous session.
    resetPartyStores()
    resetFriendStores()
    setAdminFollow(null)
    gameStore.update((state) => {
      state.otherPlayers.clear()
      resetRemotePlayers()
      const serverPlayers = data.players as ServerPlayer[]
      for (const serverPlayer of serverPlayers) {
        if (serverPlayer.id !== state.currentPlayer?.id) {
          attachRemotePlayer(state, serverPlayer)
        }
      }
      refreshBardZone(state.otherPlayers)
      return state
    })

    monsterManager.reset()
    if (data.monsters) {
      for (const monster of Object.values(
        data.monsters as Record<string, ServerMonster>
      )) {
        monsterManager.spawnWithId(monster)
      }
    }

    replaceEntities(
      groundItemManager,
      data.ground_items as ServerGroundItem[] | undefined
    )
    replaceEntities(campfireManager, data.campfires)
    replaceEntities(stallManager, data.stalls)
    replaceEntities(tipHatManager, data.tip_hats)
    replaceEntities(mealManager, data.meals)
  },
  GameTimeSync(data) {
    setServerGameTime({
      year: data.datetime.year,
      month: data.datetime.month,
      day: data.datetime.day,
      hour: data.datetime.hour,
      minute: data.datetime.minute,
      isNight: data.is_night,
    })
  },
  WeatherSync(data) {
    setWeather({
      seed: data.seed,
      bias: data.bias,
      sectorsTag: data.sectors_tag,
      rainOverride: data.rain_override ?? null,
      snowOverride: data.snow_override ?? false,
      snowLaid: data.snow_laid ?? false,
    })
  },
  Kicked(data, ctx) {
    console.warn('Kicked from server:', data.reason)
    ctx.events.kicked.emit(data.reason)
    resetGameStore()
    monsterManager.reset()
    resetRemotePlayers()
    ctx.disconnect()
  },
  ServerNotice(data) {
    serverNotice.set(data.message ?? null)
  },
  SeasonalEvents(data) {
    applySeasonalEvents(data)
  },
  ObjectRegionsChanged(data) {
    for (const [rx, rz] of data.regions as [number, number][])
      objectManager.invalidate(rx, rz)
  },
  DebugPreviewUi(data) {
    void import('../../utils/debugUiPreview').then(({ runDebugUiCommand }) => {
      addSystemMessage(runDebugUiCommand(data.name))
    })
  },
  AdminFollowChanged(data) {
    setAdminFollow(
      data.target == null ? null : { id: data.target, name: data.name }
    )
  },
  HeightTilesInvalidated(data) {
    const heightManager = get(editorHeightManager)
    if (heightManager) {
      pendingHeightTileRefresh = pendingHeightTileRefresh
        .catch(() => {})
        .then(() => heightManager.refreshTiles(data.tiles ?? []))
      void pendingHeightTileRefresh.catch((error) =>
        console.warn('Failed to refresh terrain height tiles:', error)
      )
    }
  },
  TreeTilesInvalidated(data) {
    refreshTilesAfterHeights(editorTreeDataManager, data.tiles)
  },
  GrassTilesInvalidated(data) {
    refreshTilesAfterHeights(editorGrassDataManager, data.tiles)
  },
}

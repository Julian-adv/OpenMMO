import { translate } from '../../i18n'
import { get } from 'svelte/store'
import {
  closeWatchAutoPanel,
  openWatchAutoPanel,
} from '../../stores/watchStore'
import {
  landAccount,
  landAccountError,
  landTransferPending,
} from '../../stores/landAccountStore'
import { addChatBubble } from '../../stores/gameStore'
import { Vector3 } from 'three'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import { playDungeonSound, playPropSound } from '../../managers/sfxManager'
import { PROP_SWING_IMPACT_MS } from '../../data/combatTiming'
import { monsterManager } from '../../managers/monsterManager'
import { housingManager } from '../../managers/housingManager'
import { playerVisualFloorLevel } from '../../stores/housingStore'
import { syncOwnFloor } from '../ownFloor'
import { watchMode } from '../../stores/watchStore'
import { cartRollSpeed, dungeonManager } from '../../managers/dungeonManager'
import { cartRollDistance } from '../../utils/dungeon-mine-rail'
import { setDoorState } from '../../stores/objectDoorStore'
import { parseDoorId } from '../doorId'
import { recordCartPush } from '../../stores/cartPushStore'
import { applyRoadSnowCleared, recordSnowDig } from '../../stores/roadSnowStore'
import {
  applyFenceVisibility,
  fencePending,
  fenceError,
  stopFenceMode,
} from '../../stores/fenceStore'
import {
  openLandscapingMode,
  landscapingMode,
  landscapingPending,
  landscapingError,
  selectLandscapingTool,
} from '../../stores/landscapingStore'
import type { LandscapingTile } from '../../terrain/landscaping'
import {
  applyEstateChestVisibility,
  estateChestError,
  estateChestPending,
  openEstateChest,
  stopEstateChestMode,
} from '../../stores/estateStorageStore'
import {
  characterPanelVisible,
  inventoryVisible,
} from '../../stores/debugStore'
import {
  landClaimDialog,
  applyLandClaimPreview,
} from '../../stores/landClaimStore'
import {
  applyHousePlacementResult,
  applyHouseDemolitionResult,
  openHousePlacement,
  resetHousePlacement,
} from '../../stores/housePlacementStore'
import { maidDuty, maidRoster, uniformWardrobe } from '../../stores/maidStore'
import {
  mercenaryDuty,
  mercenaryRoster,
  queueMercenaryOffer,
} from '../../stores/mercenaryStore'
import { shopSession } from '../../stores/tradeStore'
import { watchDuty, watchOffer, watchRack } from '../../stores/watchDutyStore'
import {
  editorTreeDataManager,
  editorGrassDataManager,
  editorSplatManager,
} from '../../stores/editorStore'
import {
  discoveredDungeonIds,
  dungeonKills,
  floorStatues,
} from '../../stores/dungeonStore'
import { formatCalendarDate } from '../../data/gameCalendar'
import type {
  ServerStatue,
  EstateChest,
  EstateTrophyRecord,
} from '../networkTypes'
import {
  selectedEstateFurniture,
  showEstateFurnitureCatalog,
  startEstateFurniturePlacement,
  applyEstateFurnitureEditResult,
} from '../../stores/estateFurniturePlacementStore'
import { receiveTrophyRecord } from '../../stores/estateTrophyStore'
import {
  furniturePurchasePending,
  furnitureShopError,
  clearFurnitureBasket,
} from '../../stores/furnitureShopStore'
import {
  type HandlerMap,
  actorName,
  addSystemMessage,
  aliasHandlers,
  applyObjectInteraction,
  getGameState,
  isSelfPlayer,
  logSpokenLine,
  remoteObjectInteractions,
  toRemotePlayer,
} from './context'
import { reactToMonsterBlow } from './combat'

function applyDoorState(door: string, isOpen: boolean | null) {
  const ref = parseDoorId(door)
  if (ref?.kind === 'house')
    housingManager.setDoorOpen(
      ref.houseId,
      ref.roomIndex,
      ref.wallDir,
      ref.segmentIndex,
      isOpen ?? false
    )
  else if (ref?.kind === 'dungeon')
    dungeonManager.applySubjectDoor(
      ref.entranceId,
      ref.depth,
      ref.doorId,
      isOpen
    )
  else if (ref) setDoorState(door, isOpen ?? false)
}

export const estateDungeonHandlers: HandlerMap = {
  EstateTrophyRecord(data) {
    receiveTrophyRecord(
      data.item_id,
      (data.record as EstateTrophyRecord | null) ?? null
    )
  },
  PlayerShovelled(data) {
    recordSnowDig(data.player_id)
  },
  RoadSnowCleared(data) {
    applyRoadSnowCleared(data.reset, data.stretches)
  },
  LandClaimPrompt(data) {
    resetHousePlacement()
    applyLandClaimPreview(data)
  },
  LandscapingMode(data) {
    resetHousePlacement()
    if (get(playerVisualFloorLevel) > 0) {
      stopFenceMode()
      showEstateFurnitureCatalog()
    } else {
      stopEstateChestMode()
      openLandscapingMode(data)
      fenceError.set(null)
    }
    inventoryVisible.set(false)
  },
  LandscapingPaletteUnlocked(data) {
    landscapingMode.update((mode) =>
      mode ? { ...mode, palette: data.palette } : null
    )
  },
  LandscapeChanged(data) {
    const splat = get(editorSplatManager)
    const grass = get(editorGrassDataManager)
    const trees = get(editorTreeDataManager)
    for (const tile of data.tiles as LandscapingTile[]) {
      splat?.setSplatmap(tile.tile_x, tile.tile_z, new Uint8Array(tile.splat))
      const mask = new Uint8Array(tile.cleared)
      grass?.applyLandscapingMask(tile.tile_x, tile.tile_z, mask)
      trees?.applyLandscapingMask(tile.tile_x, tile.tile_z, mask)
    }
  },
  LandscapeInvalidated(data) {
    const splat = get(editorSplatManager)
    const grass = get(editorGrassDataManager)
    const trees = get(editorTreeDataManager)
    for (const [tx, tz] of data.tiles as [number, number][]) {
      splat?.invalidateLandscaping(tx, tz)
      grass?.invalidateLandscaping(tx, tz)
      trees?.invalidateLandscaping(tx, tz)
    }
  },
  LandscapeEditResult(data) {
    landscapingPending.set(false)
    landscapingError.set(data.error ?? null)
  },
  FenceVisibility(data) {
    applyFenceVisibility(data.added, data.removed)
  },
  WatchOffered(data) {
    watchOffer.set({
      npcPlayerId: data.npc_player_id,
      sergeant: data.sergeant,
      departsMinute: data.departs_minute,
      wage: Number(data.wage),
    })
  },
  WatchRackState(data) {
    if (!get(watchRack)) openWatchAutoPanel(inventoryVisible)
    watchRack.set({
      objectId: data.object_id,
      onRack: data.on_rack ?? [],
      owed: data.owed ?? [],
      returnable: data.returnable,
    })
  },
  WatchDuty(data) {
    watchDuty.set(data.duty ?? null)
    if (data.duty) {
      watchOffer.set(null)
    } else {
      watchRack.set(null)
      closeWatchAutoPanel(inventoryVisible)
    }
  },
  MaidRoster(data) {
    const opening = !get(maidRoster)
    mercenaryRoster.set(null)
    maidRoster.set({
      npcPlayerId: data.npc_player_id,
      entries: data.entries,
      intro: data.intro ?? null,
      offers: data.offers,
      contracts: data.contracts,
      ownsEstate: data.owns_estate,
    })
    if (opening && !getGameState().chatBubbles.has(data.npc_player_id)) {
      const line = translate('maid.greeting')
      logSpokenLine(data.npc_player_id, line)
      addChatBubble(data.npc_player_id, line)
    }
  },
  MaidContracts(data) {
    maidRoster.update((roster) =>
      roster ? { ...roster, contracts: data.contracts } : roster
    )
  },
  MaidDuty(data) {
    maidDuty.set(data.duty ? { ...data.duty, receivedAt: Date.now() } : null)
    if (!data.duty) {
      uniformWardrobe.set(null)
      closeWatchAutoPanel(characterPanelVisible)
    }
  },
  UniformWardrobeState(data) {
    if (data.error) addSystemMessage(data.error)
    if (data.state && !get(uniformWardrobe)) {
      openWatchAutoPanel(characterPanelVisible)
    }
    uniformWardrobe.set(data.state ?? null)
    if (!data.state) closeWatchAutoPanel(characterPanelVisible)
  },
  MercenaryRoster(data) {
    const opening = !get(mercenaryRoster)
    maidRoster.set(null)
    mercenaryRoster.set({
      npcPlayerId: data.npc_player_id,
      employerLevel: data.employer_level,
      entries: data.entries,
      listed: data.listed,
      hourlyRate: data.hourly_rate,
      minRate: data.min_rate,
      maxRate: data.max_rate,
      intro: data.intro ?? null,
      offers: data.offers,
      contracts: data.contracts,
    })
    if (opening && !getGameState().chatBubbles.has(data.npc_player_id)) {
      const line = translate('mercenary.greeting')
      logSpokenLine(data.npc_player_id, line)
      addChatBubble(data.npc_player_id, line)
    }
  },
  MercenaryOfferReceived(data) {
    queueMercenaryOffer(data.offer)
  },
  MercenaryDuty(data) {
    mercenaryDuty.set(
      data.duty ? { ...data.duty, receivedAt: Date.now() } : null
    )
  },
  FenceEditResult(data) {
    fencePending.set(false)
    fenceError.set(data.error ?? null)
  },
  EstateChestMode(data) {
    stopFenceMode()
    selectedEstateFurniture.set(null)
    startEstateFurniturePlacement({ ...data, kind: 'place' })
    inventoryVisible.set(false)
  },
  EstateFurnitureMoveMode(data) {
    if (get(selectedEstateFurniture)?.id !== data.furniture.id) return
    stopFenceMode()
    startEstateFurniturePlacement({
      kind: 'move',
      furniture: data.furniture,
      item_def_id: data.furniture.item_def_id,
      owner_id: data.furniture.owner_id,
      plots: data.plots,
    })
    inventoryVisible.set(false)
  },
  EstateChestVisibility(data) {
    applyEstateChestVisibility(data.added, data.removed)
    for (const [playerId, interaction] of remoteObjectInteractions) {
      if (
        !(data.added as EstateChest[]).some(
          (chest) =>
            chest.id === interaction.objectId &&
            chest.item_def_id === interaction.objectType
        )
      )
        continue
      const player = remotePlayerManager.players.get(playerId)
      if (player)
        void applyObjectInteraction(
          playerId,
          interaction.objectType,
          player.position.x,
          player.position.z,
          interaction.objectId
        )
    }
  },
  EstateChestEditResult(data) {
    applyEstateFurnitureEditResult(data.error ?? null)
  },
  FurniturePurchaseResult(data) {
    furniturePurchasePending.set(false)
    furnitureShopError.set(data.error ?? null)
    if (!data.error) clearFurnitureBasket()
  },
  EstateChestState(data) {
    estateChestPending.set(false)
    if (data.error) estateChestError.set(data.error)
    if (data.state) {
      const opening = get(openEstateChest) === null
      openEstateChest.set(data.state)
      if (opening) openWatchAutoPanel(inventoryVisible)
    }
  },
  LandClaimed() {
    landClaimDialog.update((claim) =>
      claim ? { ...claim, status: 'claimed' } : null
    )
    addSystemMessage(translate('system.landClaimed'))
  },
  LandRejected(data) {
    landClaimDialog.update((claim) =>
      claim ? { ...claim, status: 'rejected', reason: data.reason } : null
    )
    addSystemMessage(data.reason, { autoTranslate: true })
  },
  DungeonChestOpened(data) {
    if (dungeonManager.markTreasureChestOpened(data.entrance_id))
      playPropSound('chestOpen')
    const empty = (data.item_def_ids as string[]).length === 0 && !data.gold
    addSystemMessage(
      empty
        ? translate('system.chestEmpty')
        : translate('system.chestOpened', {
            name: actorName(data.player_id),
            gold: data.gold,
          })
    )
  },
  DungeonStatues(data) {
    floorStatues.set({
      entranceId: data.entrance_id,
      depth: data.depth,
      statues: (data.statues as ServerStatue[]).map((statue) => ({
        id: statue.id,
        label: statue.name
          ? translate('statue.named', {
              name: statue.name,
              date: formatCalendarDate(translate, statue),
            })
          : translate('statue.nameless'),
        player: toRemotePlayer(statue.look),
        position: new Vector3(
          statue.look.position.x,
          statue.look.position.y,
          statue.look.position.z
        ),
        rotation: statue.look.rotation ?? 0,
      })),
    })
  },
  DungeonPropsState(data) {
    dungeonManager.setPropsState(
      data.entrance_id,
      data.depth,
      data.broken,
      data.opened
    )
  },
  DungeonPropBroken(data) {
    const isLocal = isSelfPlayer(data.player_id)
    const mined = dungeonManager.isMinableProp(data.depth, data.prop_id)
    const applyBreak = () => {
      const isNew = dungeonManager.markPropBroken(
        data.entrance_id,
        data.depth,
        data.prop_id
      )
      if (isNew && !mined)
        playPropSound(dungeonManager.breakSound(data.depth, data.prop_id))
    }
    if (!mined) {
      const scheduleBreak = () => setTimeout(applyBreak, PROP_SWING_IMPACT_MS)
      if (isLocal) {
        scheduleBreak()
        return
      }
      if (remotePlayerManager.handleAttack(data.player_id, scheduleBreak)) {
        return
      }
    }
    applyBreak()
  },
  DungeonPropOpened(data) {
    const isNew = dungeonManager.markPropOpened(
      data.entrance_id,
      data.depth,
      data.prop_id
    )
    if (isNew) playPropSound('chestOpen')
  },
  DoorState(data) {
    applyDoorState(data.door, data.is_open ?? null)
  },
  DungeonPropState(data) {
    dungeonManager.applySubjectProp(
      data.entrance_id,
      data.depth,
      data.prop_id,
      data.active,
      data.broken,
      data.opened,
      data.offset
    )
  },
  DungeonLift(data) {
    dungeonManager.setLift(
      data.entrance_id,
      data.depth,
      data.state,
      data.active
    )
  },
  DungeonLiftFloor(data, ctx) {
    const player = getGameState().currentPlayer
    if (watchMode || !player) return
    syncOwnFloor(data.floor_level, data.position.x, data.position.z)
    ctx.events.playerRelocated.emit(data.position, player.rotation)
  },
  DungeonKills(data) {
    dungeonKills.set({ entranceId: data.entrance_id, kills: data.kills })
  },
  CartStruckPlayer(data) {
    reactToMonsterBlow(data.player_id, true, data.damage, data.health, 0)
  },
  DungeonCartPushed(data) {
    recordCartPush(data.pusher_id)
    const oldOffset = dungeonManager.cartOffset(data.depth, data.prop_id)
    dungeonManager.setCartOffset(
      data.entrance_id,
      data.depth,
      data.prop_id,
      data.offset
    )
    if (data.struck_monster) {
      const rolled = cartRollDistance(
        dungeonManager.layoutAt(data.depth),
        dungeonManager.consts.grid,
        data.prop_id,
        oldOffset,
        data.offset
      )
      const impactMs = (rolled / cartRollSpeed()) * 1000
      monsterManager.handleStruck(
        data.struck_monster,
        data.pusher_id,
        data.damage,
        impactMs
      )
    }
  },
  DungeonDiscoveries(data) {
    discoveredDungeonIds.set(new Set(data.entrance_ids as string[]))
  },
  ...aliasHandlers(['HouseSpawned', 'HouseUpdated'], (data) => {
    housingManager.handleRemoteHouseSpawned(data.house)
  }),
  HousePlacementStarted(data) {
    landClaimDialog.set(null)
    selectLandscapingTool('House')
    openHousePlacement(data.instance_id, data.item_name, data.house, data.plots)
  },
  HousePlacementResult(data) {
    applyHousePlacementResult(data.error ?? null)
  },
  HouseDemolitionResult(data) {
    applyHouseDemolitionResult(data.house_id, data.error ?? null)
  },
  HouseRemoved(data) {
    housingManager.handleRemoteHouseRemoved(data.house_id)
  },
  HousesInArea(data) {
    housingManager.handleRemoteHousesBatch(data.houses)
  },
  LandAccountState(data) {
    if (get(shopSession)?.merchantPlayerId !== data.merchant_player_id) return
    landTransferPending.set(false)
    landAccountError.set(data.error ?? null)
    if (!data.error) landAccount.set(data)
  },
  DungeonReset() {
    playDungeonSound('reset')
  },
  DungeonLayoutVariants(data) {
    dungeonManager.applyLayoutVariants(data.variants)
  },
}

import {
  handleEstateDefenseEnded,
  handleEstateDefenseStatus,
  handleEstateDefenseWave,
  warHornBlown,
} from '../stores/estateDefenseStore'
import { manaState } from '../stores/manaStore'
import { respawnOptions } from '../stores/respawnStore'
import { tempHealth } from '../stores/playerHealthDisplay'
import {
  beginChargeStrike,
  chargeImpactMs,
  resetChargeStrikes,
} from '../stores/chargeStrikeStore'
import {
  showAnnouncement,
  showOperatorNotice,
} from '../stores/announcementStore'
import { translate, type MessageKey } from '../i18n'
import { endMining, noteMiningSwing, setMining } from '../stores/miningStore'
import { showPropText } from '../effects/prop-text-queue'
import { isCoinPileJackpot } from './coinPileJackpot'
import {
  handleAltarStatus,
  handleFieldBossSleeping,
  handleFieldBossWaking,
  handleFieldRaidNotice,
} from './altarMessages'
import {
  handleNoticeBoard,
  handleNoticeBoardPapers,
  handleNoticeBoardRefused,
  handleNoticePostView,
} from '../stores/noticeBoardStore'
import {
  handleMailbox,
  handleMailLetter,
  handleMailNotice,
  handleMailRefused,
  handleMailSent,
} from '../stores/mailStore'
import {
  playTeleportEffect,
  finishTeleportArrival,
  resetTeleportEffects,
} from '../stores/teleportEffectStore'
import { playGroundEruption } from '../stores/groundEruptionStore'
import { MONSTER_SKILL_DEFS } from '../data/monsterSkills'
import {
  inspectionResult,
  type InspectionResult,
} from '../stores/inspectionStore'
import { get } from 'svelte/store'
import {
  WATCHER_SELF_ID,
  clearWatchMarker,
  closeWatchAutoPanel,
  openWatchAutoPanel,
  setWatchMarker,
  watchMode,
  watchWaiting,
  watchedPlayerId,
} from '../stores/watchStore'
import { attackLog, daggerSkippedLog } from './combatLog'
import {
  acknowledgeDaggerSkill,
  clearDaggerCast,
  daggerSkillState,
  playDaggerSkill,
} from '../stores/daggerSkillStore'
import {
  applyAbilityCooldowns,
  abilityPending,
  activeBuffs,
  updateBowMark,
  timerSnapshot,
  queueAbilityEffect,
  queuePrayerPose,
  type AbilityEffectEvent,
} from '../stores/abilityStore'
import {
  DOUBLE_SLASH,
  GUARDIAN_WARD,
  abilityRequirementsNotMet,
  abilityEquipmentNotMet,
  abilityDisplayName,
  type AbilityTimer,
} from '../data/abilities'
import {
  landAccount,
  landAccountError,
  landTransferPending,
} from '../stores/landAccountStore'
import {
  gameStore,
  updatePlayer,
  addChatMessage,
  reportSkillFailure,
  addCombatMessage,
  addChatBubble,
  resetGameStore,
  isAdminUser,
  localInvisible,
  serverNotice,
} from '../stores/gameStore'
import type { GameState, LocalPlayer, RemotePlayer } from '../stores/gameStore'
import { playerHealthDisplay } from '../stores/playerHealthDisplay'
import { Vector3 } from 'three'
import { remotePlayerManager } from '../managers/remotePlayerManager'
import { FishingAnimationName } from '../types/animations'
import {
  cancelPendingFishingSounds,
  playFishingSound,
  playDungeonSound,
  playPetrifySound,
  playPlayerDeathSound,
  playPlayerHurtSound,
  playPropSound,
  playSwordHitSound,
  playSwordMissSound,
  playBattleHymn,
  stopBattleHymn,
} from '../managers/sfxManager'
import {
  FISHING_CAST_SWING_DELAY_MS,
  MINING_SWING_IMPACT_MS,
  MINING_SWING_MS,
  PROP_SWING_IMPACT_MS,
} from '../data/combatTiming'
import { monsterManager } from '../managers/monsterManager'
import { housingManager } from '../managers/housingManager'
import { bridgeManager } from '../managers/bridgeManager'
import { objectManager } from '../managers/objectManager'
import { applySeasonalEvents } from '../stores/seasonalEventStore'
import { groundItemManager } from '../managers/groundItemManager'
import { cartRollSpeed, dungeonManager } from '../managers/dungeonManager'
import { setDoorState } from '../stores/objectDoorStore'
import { parseDoorId } from './doorId'
import { recordCartPush } from '../stores/cartPushStore'
import { applyRoadSnowCleared, recordSnowDig } from '../stores/roadSnowStore'
import { queueXpArrival, releaseXpArrival } from '../managers/xpArrival'
import {
  setInventory,
  playerGold,
  playerEffectiveStats,
} from '../stores/inventoryStore'
import { queueEnchantSuccess } from '../stores/enchantSuccessStore'
import { queueLevelUp } from '../stores/levelUpEffectStore'
import { queueMergerCelebration } from '../stores/mergerCelebrationStore'
import { capeDyeDialog } from '../stores/capeDyeStore'
import {
  applyFenceVisibility,
  fencePending,
  fenceError,
  resetFences,
  stopFenceMode,
} from '../stores/fenceStore'
import {
  openLandscapingMode,
  landscapingMode,
  landscapingPending,
  landscapingError,
  selectLandscapingTool,
} from '../stores/landscapingStore'
import type { LandscapingTile } from '../terrain/landscaping'
import {
  applyEstateChestVisibility,
  estateChestError,
  estateChestPending,
  openEstateChest,
  resetEstateStorage,
  stopEstateChestMode,
} from '../stores/estateStorageStore'
import { characterPanelVisible, inventoryVisible } from '../stores/debugStore'
import {
  landClaimDialog,
  applyLandClaimPreview,
} from '../stores/landClaimStore'
import {
  applyHousePlacementResult,
  applyHouseDemolitionResult,
  openHousePlacement,
  resetHousePlacement,
} from '../stores/housePlacementStore'
import { capeTextureDialog } from '../stores/capeTextureStore'
import { setCapeUploadToken } from '../utils/networkUtils'
import { hungerState, grilling, type HungerBand } from '../stores/hungerStore'
import { maidDuty, maidRoster, uniformWardrobe } from '../stores/maidStore'
import { setXpRecovery } from '../stores/xpRecoveryStore'
import { activeDebuffs, type ActiveDebuff } from '../stores/debuffStore'
import { debuffPresentation } from '../data/debuffPresentation'
import { campfireManager } from '../managers/campfireManager'
import { stallManager } from '../managers/stallManager'
import { tipHatManager } from '../managers/tipHatManager'
import { closeStallPanel, openStall } from '../stores/stallStore'
import { mealManager } from '../managers/mealManager'
import { catchMessage } from './fishingMessages'
import { closeInteractionWindows } from '../stores/interactionWindows'
import { earnedTitles } from '../stores/titleStore'
import { titleNameNow } from '../data/titleDefs'
import { skillsStore } from '../stores/skillsStore'
import {
  myFishing,
  applyFightUpdate,
  upsertBobber,
  markBobberBite,
  updateBobberFight,
  landFishingCatch,
  removeBobber,
} from '../stores/fishingStore'
import { getItemDef, itemDisplayName } from '../data/itemDefs'
import { getMonsterDef } from '../data/monsterDefs'
import { getMaterialMissSoundUrl } from '../data/materialImpactSounds'
import {
  shopSession,
  applyDealUpdate,
  setMerchantDeals,
  wasShopRequested,
  pendingTradeOffer,
  type BuybackEntry,
} from '../stores/tradeStore'
import {
  partyRoster,
  partyPanelVisible,
  applyPartyPositions,
  applyPartyVitals,
  resetPartyPositions,
  resetPartyStores,
  pendingPartyInvites,
  pendingPartySummons,
  SUMMON_TTL_MS,
  MAX_PENDING_PARTY_INVITES,
  type PartyMemberEntry,
  type PartyMemberPositionEntry,
  type PartyMemberVitalsEntry,
} from '../stores/partyStore'
import {
  dismissTradeRequest,
  enqueueTradeRequest,
  playerTrade,
  playerTradeError,
} from '../stores/playerTradeStore'
import {
  applyFriendList,
  applyFriendsOnline,
  type OnlineFriendWire,
  friendList,
  friendOnlineNoticeEnabled,
  pendingFriendRequests,
  resetFriendStores,
  MAX_PENDING_FRIEND_REQUESTS,
} from '../stores/friendStore'
import { applyImpoundState, openImpound } from '../stores/impoundStore'
import { watchDuty, watchOffer, watchRack } from '../stores/watchDutyStore'
import { setAdminFollow } from '../stores/followStore'
import { applySalonResult, openSalonFromChair } from '../stores/salonStore'
import {
  applyBlessResult,
  applyBookmarks,
  openBlessing,
  refuseBookmark,
  resetBookmarks,
} from '../stores/bookmarkStore'
import {
  applyFamilyState,
  familyStorageLog,
  mergerPledgeOpen,
  showFamilyEmblem,
  pendingFamilyMerges,
  type FamilyMergeTerms,
  type FamilyStorageEntry,
  pendingFamilyInvites,
  MAX_PENDING_FAMILY_INVITES,
  type FamilyInfo,
} from '../stores/familyStore'
import { enqueueConsent } from '../stores/consentQueue'
import {
  editorHeightManager,
  editorTreeDataManager,
  editorGrassDataManager,
  editorSplatManager,
} from '../stores/editorStore'
import { discoveredDungeonIds, floorStatues } from '../stores/dungeonStore'
import { formatCalendarDate } from '../data/gameCalendar'
import { requestCameraReset } from '../stores/cameraStore'
import { setServerGameTime } from '../stores/timeStore'
import { setWeather } from '../stores/weatherStore'
import { combatController } from '../managers/combatController'
import { playerVisualFloorLevel } from '../stores/housingStore'
import { currentDungeonDepth } from '../stores/dungeonStore'
import {
  startMusicPerformance,
  stopMusicPerformance,
  fadeOutMusicPerformance,
  applyInteractionChange,
} from '../managers/musicPerformance'
import { refreshBardZone } from '../managers/bardZone'
import { holdLiveInstrumentQuiet } from '../managers/bgmManager'
import {
  emoteRequest,
  emotePanelVisible,
  emoteStopRequest,
  isEmoteAnim,
  MUSIC_EMOTE_ANIM,
  SLASH_EMOTE_ANIMS,
} from '../stores/emoteStore'
import { clearDanceBeat, setDanceBeat } from '../stores/danceBeatStore'
import { respawnPoseRequest } from '../stores/respawnPoseStore'
import { syncOwnFloor } from './ownFloor'
import {
  closeInstrumentPanel,
  openInstrumentPanel,
} from '../stores/instrumentStore'
import {
  instrumentDistanceGain,
  playInstrumentNote,
  stopInstrumentPerformer,
} from '../managers/instrumentAudio'
import { shortestWrappedDeltaX } from '../terrain/world-wrap'
import {
  whisperChatEntry,
  partyChatEntry,
  shoutChatEntry,
  familyChatEntry,
} from '../chat-format'
import {
  battle_hymn_stats,
  fishing_cast_ms,
  fishing_trophy_min_tension,
} from '../wasm/onlinerpg_shared'
import type { NetworkEvent } from './networkEvents'
import type {
  AccountCharacter,
  AuthSuccessPayload,
  CharacterAttributes,
  CharacterRollResult,
  ServerGroundItem,
  MovePath,
  MoveProgress,
  PlayerCharge,
  PlayerInteraction,
  Position,
  ServerMonster,
  ServerPlayer,
  ServerStatue,
  CharacterClass,
} from './networkTypes'

/** A recited verse stays up until the next one lands (the bard sends one every ~9s). */
const RECITAL_BUBBLE_MS = 12000

// A fatal blow arrives twice: as MonsterAttackedPlayer, which lines the cry up
// with the impact frame, and again as PlayerDead. First claim wins so the
// scream never doubles; deaths with no blow behind them (debuff ticks) still
// cry on PlayerDead alone.
const DEATH_CRY_WINDOW_MS = 2000
const deathCriedAt = new Map<number, number>()

/** `null` means the door left view or no longer exists. */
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

function claimPlayerDeath(playerId: number) {
  const now = performance.now()
  for (const [id, at] of deathCriedAt) {
    if (now - at >= DEATH_CRY_WINDOW_MS) deathCriedAt.delete(id)
  }
  if (deathCriedAt.has(playerId)) return false
  deathCriedAt.set(playerId, now)
  return true
}

function mapBuyback(
  entries:
    | {
        entry_id: number
        item_def_id: string
        enchant: number
        price: number
        quantity: number
      }[]
    | undefined
): BuybackEntry[] {
  return (entries ?? []).map((e) => ({
    entryId: e.entry_id,
    itemDefId: e.item_def_id,
    enchant: e.enchant,
    price: Number(e.price),
    quantity: e.quantity,
  }))
}

function toLocalPlayer(sp: ServerPlayer): LocalPlayer {
  return {
    ...sp,
    position: new Vector3(sp.position.x, sp.position.y, sp.position.z),
    rotation: sp.rotation ?? 0,
    maxHealth: sp.max_health,
    characterClass: sp.class,
    gender: sp.gender,
    appearance: sp.appearance,
    radianceOn: sp.radiance_on ?? false,
    raging: sp.raging ?? false,
  }
}

function toRemotePlayer(sp: ServerPlayer): RemotePlayer {
  return {
    id: sp.id,
    name: sp.name,
    level: sp.level,
    health: sp.health,
    maxHealth: sp.max_health,
    characterClass: sp.class,
    gender: sp.gender,
    appearance: sp.appearance,
    mount: sp.mount ?? null,
    radianceOn: sp.radiance_on ?? false,
    raging: sp.raging ?? false,
    wet: sp.wet ?? false,
    petrified: sp.petrified ?? false,
    title: sp.title ?? null,
    family: sp.family ?? null,
    rank: sp.rank ?? null,
    gear: sp.gear,
    floorLevel: sp.floor_level ?? 0,
    isOfficialNpc: sp.is_official_npc ?? false,
  }
}

function emitCurrentPlayerDamageInfo(
  playerId: number,
  damage: number,
  hit: boolean,
  currentHealth: number,
  delayMs: number
) {
  const applyImpact = playerHealthDisplay.prepareImpact(
    playerId,
    hit,
    currentHealth
  )
  const emit = () => {
    const state = get(gameStore)
    if (state.currentPlayer?.id !== playerId || !applyImpact()) return

    updatePlayer(playerId, {
      lastDamageInfo: {
        damage,
        hit,
        trigger: (state.currentPlayer.lastDamageInfo?.trigger ?? 0) + 1,
      },
    })
  }

  if (delayMs > 0) {
    globalThis.setTimeout(emit, delayMs)
  } else {
    emit()
  }
}

/** Bump the flinch counter at the monster's impact frame, like the hurt cry.
 *  Only the change is read. Remotes bump the manager's per-player map, which
 *  saves the delayed store republish this would otherwise cost per blow. */
function emitPlayerHit(
  playerId: number,
  isCurrentPlayer: boolean,
  delayMs: number
) {
  const bump = () => {
    if (!isCurrentPlayer) {
      remotePlayerManager.handleHit(playerId)
      return
    }
    const player = get(gameStore).currentPlayer
    if (player?.id === playerId) {
      updatePlayer(playerId, { hitCounter: (player.hitCounter ?? 0) + 1 })
    }
  }

  if (delayMs > 0) {
    globalThis.setTimeout(bump, delayMs)
  } else {
    bump()
  }
}

const remoteObjectInteractions = new Map<
  number,
  { objectType: string; objectId: number | null | undefined }
>()

/** Resolve the remote player's furniture pose. */
async function applyObjectInteraction(
  playerId: number,
  objectType: string,
  wx: number,
  wz: number,
  objectId?: number | null
) {
  if (objectType === 'pickup' || isEmoteAnim(objectType)) {
    remoteObjectInteractions.delete(playerId)
    remotePlayerManager.handleInteraction(playerId, objectType, 0)
    return
  }

  const interaction = { objectType, objectId }
  remoteObjectInteractions.set(playerId, interaction)
  const { anim, interactOffset } = await objectManager.resolvePose(
    objectType,
    wx,
    wz,
    objectId
  )
  if (remoteObjectInteractions.get(playerId) !== interaction) return
  remotePlayerManager.handleInteraction(playerId, anim, interactOffset?.y ?? 0)
}

/** A player's spoken line into the chat log, under their name. */
function logSpokenLine(playerId: number, text: string) {
  const state = get(gameStore)
  const isLocal = state.currentPlayer?.id === playerId
  const speaker = isLocal
    ? state.currentPlayer
    : state.otherPlayers.get(playerId)
  addChatMessage({
    text,
    sender: isLocal ? 'local' : 'remote',
    name: speaker?.name ?? translate('chat.unknown'),
    family: speaker?.family ?? null,
  })
}

/** Drop everything the world view delivered, before a new view replaces it. */
function clearWorldEntities() {
  housingManager.resetView()
  resetTerrainDownloads()
  resetFences()
  resetEstateStorage()
  dungeonManager.resetDynamicView()
  clearDynamicEntities()
}

/** Drop what the world view keeps changing; ground and buildings stay. */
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
  remoteObjectInteractions.clear()
  remotePlayerManager.reset()
  monsterManager.reset()
  groundItemManager.reset()
  campfireManager.reset()
  stallManager.reset()
  tipHatManager.reset()
  mealManager.reset()
}

/** Spawn a remote player's visual, apply any object interaction, and store it in game state. */
function addRemotePlayerToState(state: GameState, sp: ServerPlayer) {
  // A fresh appearance starts beatless; a dancer's PlayerDanceSync follows.
  clearDanceBeat(sp.id)
  remotePlayerManager.initPlayer(sp.id, sp.position, sp.rotation)
  if (sp.object_type) {
    applyObjectInteraction(
      sp.id,
      sp.object_type,
      sp.position.x,
      sp.position.z,
      sp.object_id
    )
  }
  state.otherPlayers.set(sp.id, toRemotePlayer(sp))
  refreshBardZone(state.otherPlayers)
}

/** Remove a remote player's visual and store entry. */
function removeRemotePlayerFromState(state: GameState, playerId: number) {
  remoteObjectInteractions.delete(playerId)
  remotePlayerManager.removePlayer(playerId)
  state.otherPlayers.delete(playerId)
  refreshBardZone(state.otherPlayers)
  // A leaving player's FishingEnded may never arrive; drop their bobber.
  removeBobber(playerId)
  clearDanceBeat(playerId)
}

export type MessageEvents = {
  authSuccess: NetworkEvent<(payload: AuthSuccessPayload) => void>
  authError: NetworkEvent<(message: string) => void>
  joinSuccess: NetworkEvent<() => void>
  watchWaiting: NetworkEvent<() => void>
  watchTarget: NetworkEvent<(character: AccountCharacter) => void>
  characterCreated: NetworkEvent<(character: AccountCharacter) => void>
  characterStatsRolled: NetworkEvent<(result: CharacterRollResult) => void>
  characterDeleted: NetworkEvent<(characterId: number) => void>
  characterDeletionChanged: NetworkEvent<
    (payload: { characterId: number; deletionDueAt: number | null }) => void
  >
  characterRenameRequired: NetworkEvent<(characterId: number) => void>
  characterRenamed: NetworkEvent<
    (payload: { characterId: number; name: string }) => void
  >
  characterError: NetworkEvent<(message: string) => void>
  kicked: NetworkEvent<(reason: string) => void>
  playerRespawned: NetworkEvent<(playerId: number) => void>
  interactionRejected: NetworkEvent<(reason: string) => void>
  miningEnded: NetworkEvent<(swingLeftMs: number) => void>
  interactionChanged: NetworkEvent<(interaction: PlayerInteraction) => void>
  movePath: NetworkEvent<(path: MovePath) => void>
  moveProgress: NetworkEvent<(progress: MoveProgress) => void>
  playerRelocated: NetworkEvent<(position: Position, rotation: number) => void>
  playerCharged: NetworkEvent<(charge: PlayerCharge) => void>
}

function isSelfPlayer(playerId: number): boolean {
  return get(gameStore).currentPlayer?.id === playerId
}

const instrumentNoteTimers = new Map<
  number,
  Set<ReturnType<typeof globalThis.setTimeout>>
>()

function clearInstrumentNoteTimers(playerId: number) {
  const timers = instrumentNoteTimers.get(playerId)
  if (!timers) return
  for (const timer of timers) globalThis.clearTimeout(timer)
  instrumentNoteTimers.delete(playerId)
}

function stopPlayerInstrument(playerId: number) {
  clearInstrumentNoteTimers(playerId)
  stopInstrumentPerformer(playerId)
  stopBattleHymnTune(playerId)
  if (isSelfPlayer(playerId)) closeInstrumentPanel()
}

function stopBattleHymnTune(playerId: number) {
  if (stopBattleHymn(playerId)) holdLiveInstrumentQuiet(0)
}

/** How loud a performer at `position` is here: 0 off our floor. */
function listenerGain(
  position: { x: number; y: number; z: number },
  floorLevel: number
): number {
  const listener = get(gameStore).currentPlayer
  if (!listener || floorLevel !== localFloorLevel()) return 0
  const dx = shortestWrappedDeltaX(listener.position.x, position.x)
  const dz = position.z - listener.position.z
  return instrumentDistanceGain(Math.hypot(dx, dz))
}

function localFloorLevel(): number {
  const depth = get(currentDungeonDepth)
  return depth >= 1 ? -depth : get(playerVisualFloorLevel)
}

function playRemoteInstrumentNotes(
  playerId: number,
  position: { x: number; y: number; z: number },
  floorLevel: number,
  events: { note: number; offset_ms: number }[]
) {
  if (isSelfPlayer(playerId) || !position || !Array.isArray(events)) return

  const play = (note: number) => {
    const gain = listenerGain(position, floorLevel)
    if (gain <= 0) return
    holdLiveInstrumentQuiet()
    playInstrumentNote(note, playerId, gain)
  }

  let timers = instrumentNoteTimers.get(playerId)
  if (!timers) {
    timers = new Set()
    instrumentNoteTimers.set(playerId, timers)
  }

  for (const event of events) {
    if (!Number.isInteger(event.note) || !Number.isFinite(event.offset_ms)) {
      continue
    }
    const delay = Math.max(0, Math.min(1000, event.offset_ms))
    if (delay === 0) {
      play(event.note)
      continue
    }
    const timer = globalThis.setTimeout(() => {
      timers?.delete(timer)
      if (timers?.size === 0) instrumentNoteTimers.delete(playerId)
      play(event.note)
    }, delay)
    timers.add(timer)
  }
}

/** A bard took up Battle Hymn: their old tune and notes stop and the march
 *  the server picked plays from where they stand. */
function playBattleHymnTune(
  playerId: number,
  position: { x: number; y: number; z: number },
  floorLevel: number,
  tune: number
) {
  stopPlayerInstrument(playerId)
  stopMusicPerformance(playerId)
  if (isSelfPlayer(playerId)) emoteRequest.set(MUSIC_EMOTE_ANIM)
  const gain = listenerGain(position, floorLevel)
  if (gain > 0 && playBattleHymn(playerId, tune, gain))
    holdLiveInstrumentQuiet(
      (battle_hymn_stats() as { cast_ms: number }).cast_ms
    )
}

/// Who did it, for a chat line: "You" for us, their name for anyone else.
function actorName(playerId: number): string {
  const state = get(gameStore)
  if (state.currentPlayer?.id === playerId) return translate('chat.you')
  return state.otherPlayers.get(playerId)?.name ?? translate('chat.someone')
}

/// One chat line for a ground item changing hands. Silent unless a player
/// did it (actorId set) and the item is known.
function announceGroundItem(
  actorId: number | null | undefined,
  itemDefId: string | undefined,
  action: 'droppedItem' | 'pickedUpItem',
  quantity = 1
) {
  if (actorId == null || !itemDefId) return
  const name = itemDisplayName(itemDefId)
  const amount = quantity > 1 ? ` x${quantity}` : ''
  addChatMessage({
    text: translate(`system.${action}`, {
      name: actorName(actorId),
      item: name,
      amount,
    }),
    sender: 'system',
  })
}

import { worldView, type WorldUpdate } from './worldView'
import {
  selectedEstateFurniture,
  startEstateFurniturePlacement,
  applyEstateFurnitureEditResult,
} from '../stores/estateFurniturePlacementStore'
import type { EstateChest, EstateTrophyRecord, XpSource } from './networkTypes'
import { receiveTrophyRecord } from '../stores/estateTrophyStore'
import { TerrainSnapshots, type TerrainSnapshot } from './terrainSnapshots'
import {
  furniturePurchasePending,
  furnitureShopError,
  clearFurnitureBasket,
} from '../stores/furnitureShopStore'
import { getTerrainApiUrl } from '../utils/networkUtils'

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

export function handleServerMessage(
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  raw: any,
  events: MessageEvents,
  disconnect: () => void,
  resync: () => void
) {
  // Payloadless variants (GrillStarted, DungeonReset) arrive as a bare name.
  const isBare = typeof raw === 'string'
  const type = isBare ? raw : Object.keys(raw)[0]
  const data = isBare ? undefined : raw[type]

  requestResync = resync
  switch (type) {
    case 'TerrainTileVersion': {
      const key = `${data.tile_x},${data.tile_z}`
      terrainSnapshots.delete(key)
      worldView.pendingTerrain.add(key)
      terrainDownloads.set(data)
      break
    }
    case 'WorldUpdate': {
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
            const finish = () => {
              if (
                worldView.epoch !== epoch ||
                worldView.generation !== generation ||
                worldView.subjects.has(event.subject)
              )
                return
              const id = event.subject.slice(event.subject.indexOf(':') + 1)
              const monster = monsterManager.monsters.get(id)
              const target = monster?.targetPosition
              const interpolating = event.subject.startsWith('player:')
                ? remotePlayerManager.isInterpolating(Number(id))
                : !!monster &&
                  !!target &&
                  (monster.state === 'walk' || monster.state === 'run') &&
                  Math.hypot(
                    shortestWrappedDeltaX(monster.position.x, target.x),
                    monster.position.z - target.z
                  ) > 0.2
              if (interpolating && performance.now() < deadline)
                setTimeout(finish, 50)
              else handleServerMessage(message, events, disconnect, resync)
            }
            setTimeout(finish, 0)
          } else handleServerMessage(message, events, disconnect, resync)
        }
      }
      if (update.reset && worldView.synchronized)
        housingManager.completeSnapshot()
      if (!worldView.synchronized) resyncWorld()
      return
    }
    case 'AuthSuccess': {
      const characters = (data.characters as AccountCharacter[]) ?? []
      setCapeUploadToken(data.cape_upload_token || null)
      events.authSuccess.emit({
        accountName: data.account_name,
        characters,
        playing: data.playing ?? null,
      })
      break
    }

    case 'AuthError': {
      console.warn('Authentication error:', data.message)
      events.authError.emit(data.message)
      break
    }

    case 'WatchWaiting': {
      watchWaiting.set(true)
      clearWatchMarker()
      closeInteractionWindows()
      resetBookmarks()
      resetTeleportEffects()
      worldView.synchronized = false
      // The last place stays on screen until the next character joins.
      clearDynamicEntities()
      events.watchWaiting.emit()
      break
    }

    case 'WatchTarget': {
      events.watchTarget.emit(data.character as AccountCharacter)
      break
    }

    case 'WatchMarker': {
      setWatchMarker(data.x, data.y, data.z, data.floor_level)
      break
    }

    case 'JoinSuccess': {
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
      events.joinSuccess.emit()
      break
    }

    case 'CharacterCreated': {
      const character: AccountCharacter = data.character
      events.characterCreated.emit(character)
      break
    }

    case 'CharacterStatsRolled': {
      const attributes: CharacterAttributes = data.attributes
      events.characterStatsRolled.emit({
        attributes,
        maxHp: data.max_hp,
      })
      break
    }

    case 'CharacterDeletionScheduled': {
      events.characterDeletionChanged.emit({
        characterId: data.character_id,
        deletionDueAt: data.deletion_due_at,
      })
      break
    }

    case 'CharacterDeletionCancelled': {
      events.characterDeletionChanged.emit({
        characterId: data.character_id,
        deletionDueAt: null,
      })
      break
    }

    case 'CharacterDeleted': {
      events.characterDeleted.emit(data.character_id)
      break
    }

    case 'CharacterRenameRequired': {
      events.characterRenameRequired.emit(data.character_id)
      break
    }

    case 'CharacterRenamed': {
      events.characterRenamed.emit({
        characterId: data.character_id,
        name: data.name,
      })
      break
    }

    case 'CharacterError': {
      events.characterError.emit(data.message)
      break
    }

    case 'PlayerJoined': {
      const serverPlayer: ServerPlayer = data.player
      const player = toLocalPlayer(serverPlayer)
      let joinedName: string | null = null
      gameStore.update((state) => {
        if (!state.currentPlayer) {
          console.log('Setting current player from PlayerJoined:', player)
          return { ...state, currentPlayer: player }
        } else if (serverPlayer.id !== state.currentPlayer.id) {
          addRemotePlayerToState(state, serverPlayer)
          joinedName = serverPlayer.name
        }
        return state
      })
      if (joinedName) {
        addChatMessage({
          text: translate('system.playerJoined', { name: joinedName }),
          sender: 'system',
        })
      }
      break
    }

    case 'PlayerAppeared': {
      finishTeleportArrival(data.player.id)
      const serverPlayer: ServerPlayer = data.player
      gameStore.update((state) => {
        if (serverPlayer.id === state.currentPlayer?.id) {
          state.currentPlayer = {
            ...state.currentPlayer,
            ...toLocalPlayer(serverPlayer),
          }
          syncOwnFloor(
            serverPlayer.floor_level,
            serverPlayer.position.x,
            serverPlayer.position.z
          )
        } else {
          addRemotePlayerToState(state, serverPlayer)
        }
        return state
      })
      break
    }

    case 'PlayerLeft': {
      stopMusicPerformance(data.player_id)
      stopPlayerInstrument(data.player_id)
      let leftName: string | null = null
      gameStore.update((state) => {
        const player = state.otherPlayers.get(data.player_id)
        removeRemotePlayerFromState(state, data.player_id)
        if (player) {
          leftName = player.name
        }
        return state
      })
      if (leftName) {
        addChatMessage({
          text: translate('system.playerLeft', { name: leftName }),
          sender: 'system',
        })
      }
      break
    }

    case 'PlayerDisappeared': {
      // Out of earshot by distance: their tune fades rather than cuts.
      fadeOutMusicPerformance(data.player_id)
      stopPlayerInstrument(data.player_id)
      gameStore.update((state) => {
        removeRemotePlayerFromState(state, data.player_id)
        return state
      })
      break
    }

    case 'PlayerMoved': {
      const state = get(gameStore)
      if (state.currentPlayer?.id === data.player_id) {
        break
      }
      const deckY = bridgeManager.findDeckYAt(
        data.position.x,
        data.position.z,
        null
      )
      remotePlayerManager.setTargetPosition(
        data.player_id,
        {
          x: data.position.x,
          y: deckY ?? data.position.y,
          z: data.position.z,
        },
        data.rotation,
        data.sprinting === true
      )
      const existing = state.otherPlayers.get(data.player_id)
      if (existing && existing.floorLevel !== data.floor_level) {
        updatePlayer(data.player_id, { floorLevel: data.floor_level })
      }
      break
    }

    case 'PlayerMovePath': {
      events.movePath.emit(data)
      break
    }
    case 'PlayerMoveProgress': {
      events.moveProgress.emit(data)
      break
    }
    case 'PlayerTeleportEffect': {
      const local = get(gameStore).currentPlayer?.id === data.player_id
      playTeleportEffect(
        {
          playerId: data.player_id,
          position: data.position,
          floorLevel: data.floor_level,
          phase: data.phase,
        },
        local
      )
      if (data.phase === 'Departing') {
        const remote = remotePlayerManager.players.get(data.player_id)
        if (remote)
          remotePlayerManager.teleportPlayer(
            data.player_id,
            data.position,
            remote.rotation
          )
      }
      break
    }

    case 'PlayerTeleported': {
      finishTeleportArrival(data.player_id)
      const state = get(gameStore)
      if (state.currentPlayer && state.currentPlayer.id === data.player_id) {
        // Through the store, not a bare mutation: subscribers that live
        // across a teleport (HUD widgets) otherwise keep the old position.
        gameStore.update((s) => {
          s.currentPlayer?.position.set(
            data.position.x,
            data.position.y,
            data.position.z
          )
          return s
        })
        syncOwnFloor(data.floor_level, data.position.x, data.position.z)
        events.playerRelocated.emit(data.position, data.rotation)
        requestCameraReset()
        // Any teleport settles the summon toast — an accepted one succeeded,
        // and one surviving the player's own departure would mislead.
        pendingPartySummons.set([])
        maidRoster.set(null)
        uniformWardrobe.set(null)
        break
      }
      const tpDeckY = bridgeManager.findDeckYAt(
        data.position.x,
        data.position.z,
        null
      )
      const tpPosition =
        tpDeckY !== null ? { ...data.position, y: tpDeckY } : data.position
      remotePlayerManager.teleportPlayer(
        data.player_id,
        tpPosition,
        data.rotation
      )
      const remote = state.otherPlayers.get(data.player_id)
      const floorChanged =
        remote !== undefined && remote.floorLevel !== data.floor_level
      const isWatched =
        watchMode &&
        data.player_id === get(watchedPlayerId) &&
        Boolean(state.currentPlayer)
      if (floorChanged || isWatched) {
        gameStore.update((s) => {
          const player = s.otherPlayers.get(data.player_id)
          if (player) player.floorLevel = data.floor_level
          if (isWatched && s.currentPlayer) {
            s.currentPlayer.position.set(
              tpPosition.x,
              tpPosition.y,
              tpPosition.z
            )
            s.currentPlayer.rotation = data.rotation
          }
          return s
        })
      }
      break
    }

    case 'PlayerCharged': {
      const charge = { ...data, duration_ms: Number(data.duration_ms) }
      beginChargeStrike(data.player_id, charge.duration_ms)
      if (isSelfPlayer(data.player_id)) {
        syncOwnFloor(data.floor_level, data.position.x, data.position.z)
        events.playerCharged.emit(charge)
        break
      }
      remotePlayerManager.dashPlayer(charge)
      if (
        get(gameStore).otherPlayers.get(data.player_id)?.floorLevel !==
        data.floor_level
      )
        updatePlayer(data.player_id, { floorLevel: data.floor_level })
      break
    }

    case 'ChatMessage': {
      logSpokenLine(data.player_id, data.message)
      addChatBubble(data.player_id, data.message)
      break
    }

    case 'Recital': {
      if (data.logged) logSpokenLine(data.player_id, data.line)
      // Held until the next verse replaces it.
      addChatBubble(data.player_id, data.line, { holdMs: RECITAL_BUBBLE_MS })
      break
    }

    case 'WhisperMessage': {
      // No chat bubble — a whisper is private.
      const own = get(gameStore).currentPlayer?.name
      addChatMessage(
        whisperChatEntry(
          data.from,
          data.to,
          data.message,
          own,
          data.from_family ?? null,
          data.to_family ?? null
        )
      )
      break
    }

    case 'ShoutMessage':
      addChatMessage(
        shoutChatEntry(data.from, data.message, data.from_family ?? null)
      )
      addChatBubble(data.player_id, data.message, { shout: true })
      break

    case 'PartyChatMessage':
      // No chat bubble — the party channel is private to the party.
      addChatMessage(
        partyChatEntry(data.from, data.message, data.from_family ?? null)
      )
      break

    case 'FamilyMergeProposal': {
      const proposal = data.proposal
      enqueueConsent(
        pendingFamilyMerges,
        3,
        (offer) => offer.proposerId === proposal.proposer_id,
        {
          proposerId: proposal.proposer_id,
          proposerName: proposal.proposer_name,
          proposerFamily: proposal.proposer_family,
          targetName: proposal.target_name,
          targetFamily: proposal.target_family,
          terms: proposal.terms as FamilyMergeTerms,
          emblem: proposal.emblem,
          members: proposal.members,
          offeredAt: Date.now(),
        }
      )
      break
    }

    case 'EstateTrophyRecord':
      receiveTrophyRecord(
        data.item_id,
        (data.record as EstateTrophyRecord | null) ?? null
      )
      break

    case 'FamilyStorageLog':
      familyStorageLog.set(
        (data.entries as FamilyStorageEntry[]).map((entry) => ({
          ...entry,
          quantity: Number(entry.quantity),
          at: Number(entry.at),
        }))
      )
      break

    case 'FamilyChatMessage':
      addChatMessage(familyChatEntry(data.from, data.message))
      break

    case 'SystemMessage':
      if (isCoinPileJackpot(data.localization)) playPropSound('coinJackpot')
      addChatMessage({
        text: data.message,
        localization: data.localization,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'OperatorNotice':
    case 'ServerAnnouncement':
      if (type === 'OperatorNotice') showOperatorNotice(data.message)
      else showAnnouncement(data.message)
      addChatMessage({
        text: `[${translate('announcements.title')}] ${data.message}`,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'PartyInviteReceived':
      enqueueConsent(
        pendingPartyInvites,
        MAX_PENDING_PARTY_INVITES,
        (invite) => invite.inviterId === data.inviter_id,
        {
          inviterId: data.inviter_id,
          inviterName: data.inviter_name,
          offeredAt: Date.now(),
        }
      )
      break

    case 'PartyInviteResult':
      addChatMessage({
        text: data.message,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'PlayerTradeRequested':
      enqueueTradeRequest(data.requester_id, data.requester_name)
      break

    case 'PlayerTradeRequestResult':
      addChatMessage({
        text: data.message,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'PlayerTradeUpdate':
      dismissTradeRequest(data.state.them.player_id)
      playerTrade.set(data.state)
      break

    case 'PlayerTradeEnded':
      playerTrade.set(null)
      playerTradeError.set(null)
      addChatMessage({
        text: data.message,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'PlayerTradeError':
      playerTradeError.set(data.message)
      break

    case 'PartySummonReceived': {
      // Replace any same-caster entry (always stale: the ack-only cast never
      // re-sends for a live one) and age out the dead. No cap — distinct
      // casters bound the queue at the party size.
      const now = Date.now()
      pendingPartySummons.update((queue) => [
        ...queue.filter(
          (s) =>
            now - s.offeredAt < SUMMON_TTL_MS && s.casterId !== data.caster_id
        ),
        {
          casterId: data.caster_id,
          casterName: data.caster_name,
          offeredAt: now,
        },
      ])
      break
    }

    case 'PartyState': {
      const members = data.members as PartyMemberEntry[]
      const joined = members.length > 0
      if (joined !== (get(partyRoster) !== null)) partyPanelVisible.set(joined)
      partyRoster.set(
        joined
          ? { leaderId: data.leader_id, members, lootShared: data.loot_shared }
          : null
      )
      if (joined) {
        pendingPartyInvites.set([])
      } else {
        resetPartyPositions()
      }
      // A summons only lives while its caster shares the roster — one from
      // someone who left can only ever be answered with "faded".
      const rosterIds = new Set(members.map((m) => m.id))
      pendingPartySummons.update((queue) =>
        queue.filter((summon) => rosterIds.has(summon.casterId))
      )
      break
    }

    case 'PartyVitals':
      applyPartyVitals(data.members as PartyMemberVitalsEntry[])
      break

    case 'FriendList':
      applyFriendList(
        (
          data.friends as {
            character_id: number
            name: string
            level: number
            class: CharacterClass
            family?: string | null
          }[]
        ).map((f) => ({
          characterId: f.character_id,
          name: f.name,
          level: f.level,
          class: f.class,
          family: f.family ?? null,
        }))
      )
      break

    case 'FriendsOnline': {
      const announced = applyFriendsOnline(
        data.friends as OnlineFriendWire[],
        get(friendList)
      )
      if (get(friendOnlineNoticeEnabled)) {
        for (const name of announced) {
          addChatMessage({
            text: translate('system.friendOnline', { name }),
            sender: 'system',
          })
        }
      }
      break
    }

    case 'FriendRequestReceived':
      enqueueConsent(
        pendingFriendRequests,
        MAX_PENDING_FRIEND_REQUESTS,
        (request) => request.requesterId === data.requester_id,
        {
          requesterId: data.requester_id,
          requesterName: data.requester_name,
          offeredAt: Date.now(),
        }
      )
      break

    case 'FamilyState':
      applyFamilyState((data.family as FamilyInfo | null) ?? null)
      break

    case 'FamilyInviteReceived':
      enqueueConsent(
        pendingFamilyInvites,
        MAX_PENDING_FAMILY_INVITES,
        (invite) => invite.inviterId === data.inviter_id,
        {
          inviterId: data.inviter_id,
          inviterName: data.inviter_name,
          familyName: data.family_name,
          offeredAt: Date.now(),
        }
      )
      break

    case 'PartyPositions':
      applyPartyPositions(
        data.members as PartyMemberPositionEntry[],
        get(gameStore).currentPlayer?.id,
        get(partyRoster) !== null
      )
      break

    case 'GameState':
      // A join snapshot starts a fresh session: any party membership died
      // with the old one (in-memory, disconnect = leave), and the server
      // cannot re-send what no longer exists.
      resetPartyStores()
      // Friendships persist, but this session's roster arrives as its own
      // FriendList; anything held from the old one is stale.
      resetFriendStores()
      setAdminFollow(null)
      gameStore.update((state) => {
        state.otherPlayers.clear()
        remoteObjectInteractions.clear()
        remotePlayerManager.reset()
        // A list, not a map: player ids are numeric and the wasm serializer
        // rejects non-string map keys (see ServerMessage::GameState).
        const serverPlayers = data.players as ServerPlayer[]
        serverPlayers.forEach((serverPlayer) => {
          if (serverPlayer.id !== state.currentPlayer?.id) {
            const player = toRemotePlayer(serverPlayer)
            remotePlayerManager.initPlayer(
              serverPlayer.id,
              serverPlayer.position,
              serverPlayer.rotation
            )
            if (serverPlayer.object_type) {
              applyObjectInteraction(
                serverPlayer.id,
                serverPlayer.object_type,
                serverPlayer.position.x,
                serverPlayer.position.z,
                serverPlayer.object_id
              )
            }
            state.otherPlayers.set(serverPlayer.id, player)
          }
        })
        refreshBardZone(state.otherPlayers)
        return state
      })

      monsterManager.reset()
      if (data.monsters) {
        Object.values(data.monsters as Record<string, ServerMonster>).forEach(
          (monster) => monsterManager.spawnWithId(monster)
        )
      }

      groundItemManager.reset()
      if (data.ground_items) {
        ;(data.ground_items as ServerGroundItem[]).forEach((item) => {
          groundItemManager.spawn(item)
        })
      }

      campfireManager.reset()
      if (data.campfires) {
        for (const campfire of data.campfires) campfireManager.spawn(campfire)
      }
      stallManager.reset()
      if (data.stalls) {
        for (const stall of data.stalls) stallManager.spawn(stall)
      }
      tipHatManager.reset()
      if (data.tip_hats) {
        for (const hat of data.tip_hats) tipHatManager.spawn(hat)
      }
      mealManager.reset()
      if (data.meals) {
        for (const meal of data.meals) mealManager.spawn(meal)
      }
      break

    case 'GameTimeSync': {
      setServerGameTime({
        year: data.datetime.year,
        month: data.datetime.month,
        day: data.datetime.day,
        hour: data.datetime.hour,
        minute: data.datetime.minute,
        isNight: data.is_night,
      })
      break
    }
    case 'PlayerShovelled':
      recordSnowDig(data.player_id)
      break
    case 'RoadSnowCleared':
      applyRoadSnowCleared(data.reset, data.stretches)
      break
    case 'WeatherSync': {
      setWeather({
        seed: data.seed,
        bias: data.bias,
        sectorsTag: data.sectors_tag,
        rainOverride: data.rain_override ?? null,
        snowOverride: data.snow_override ?? false,
        snowLaid: data.snow_laid ?? false,
      })
      break
    }

    case 'MonsterSpawned': {
      monsterManager.spawnWithId(data.monster as ServerMonster)
      break
    }

    case 'MonsterMoved':
      monsterManager.updateMonsterFromNetwork(
        data.monster_id,
        data.position,
        data.rotation,
        data.state,
        data.target_position,
        data.chasing
      )
      break

    case 'MonsterRemoved':
      monsterManager.remove(data.monster_id)
      break

    case 'MonsterDead':
      monsterManager.handleMonsterDead(
        data.monster_id,
        data.dropped_weapon_item_def_id
      )
      break

    case 'MonsterHealthUpdate':
      monsterManager.handleMonsterHealth(
        data.monster_id,
        data.health,
        data.max_health
      )
      break

    case 'PlayerAttacked': {
      const gameState = get(gameStore)
      const isLocalAttacker = gameState.currentPlayer?.id === data.player_id
      if (data.dagger_strike == null && !data.charge) {
        clearDaggerCast(data.player_id)
        remotePlayerManager.handleAttack(data.player_id)
        if (isLocalAttacker) combatController.attackConfirmed(data.monster_id)
      }

      const attackerName = isLocalAttacker
        ? translate('chat.you')
        : gameState.otherPlayers.get(data.player_id)?.name ||
          translate('chat.unknown')

      addCombatMessage({
        text: attackLog(
          data.roll,
          data.hit,
          data.damage,
          data.dagger_strike,
          data.critical
        ),
        sender: isLocalAttacker ? 'local' : 'remote',
        name: attackerName,
        hit: data.hit,
      })

      monsterManager.handleMonsterAttacked(
        data.monster_id,
        data.player_id,
        data.hit,
        data.damage,
        data.ammo_item_def_id,
        data.dagger_strike != null,
        data.critical,
        data.charge ? chargeImpactMs(data.player_id) : undefined
      )
      break
    }

    case 'PlayerSwung':
      remotePlayerManager.handleAttack(data.player_id)
      break

    case 'DaggerDoubleSlashStarted': {
      const local = get(gameStore).currentPlayer?.id === data.player_id
      playDaggerSkill(data.player_id)
      if (local) {
        acknowledgeDaggerSkill(data.cooldown_ms)
        combatController.attackConfirmed(data.monster_id)
      } else {
        remotePlayerManager.handleAttack(data.player_id)
      }
      break
    }

    case 'DaggerDoubleSlashSkipped': {
      const state = get(gameStore)
      const local = state.currentPlayer?.id === data.player_id
      addCombatMessage({
        text: daggerSkippedLog(data.strike, data.reason),
        sender: local ? 'local' : 'remote',
        name: local
          ? translate('chat.you')
          : state.otherPlayers.get(data.player_id)?.name ||
            translate('chat.unknown'),
        hit: false,
      })
      break
    }

    case 'DaggerDoubleSlashRejected': {
      const playerId = get(gameStore).currentPlayer?.id
      if (playerId !== undefined) clearDaggerCast(playerId)
      if (data.cooldown_ms > 0) acknowledgeDaggerSkill(data.cooldown_ms)
      else daggerSkillState.update((state) => ({ ...state, queued: false }))
      const reasonKey = DAGGER_REJECTION_MESSAGES[data.reason]
      reportSkillFailure(
        data.reason === 'dagger_required' || data.reason === 'rogue_required'
          ? abilityRequirementsNotMet(abilityDisplayName(DOUBLE_SLASH.id))
          : translate('combat.doubleSlashRejected', {
              reason: reasonKey ? translate(reasonKey) : data.reason,
            })
      )
      break
    }

    case 'PlayerAttackRejected': {
      combatController.attackRejected(data.monster_id, data.reason)
      if (data.reason === 'invalid_target') {
        const monster = monsterManager.monsters.get(data.monster_id)
        // Corpse rejections must not cut short impact or death animations.
        if (monster && monster.state !== 'dead' && !monster.isDeadPending) {
          monsterManager.remove(data.monster_id)
        }
      }
      reportAttackRejected(data.reason)
      break
    }

    case 'PlayerAttackStopped':
      combatController.attackStopped(data.monster_id, data.request_id)
      break

    case 'MonsterStunned':
      monsterManager.handleMonsterStunned(
        data.monster_ids,
        Number(data.duration_ms)
      )
      break
    case 'BattleHymnStarted':
      playBattleHymnTune(
        data.player_id,
        data.position,
        data.floor_level,
        data.tune
      )
      break
    case 'HealingPrayed':
      handleHealingPrayed(
        data.player_id,
        data.target_player_id,
        data.monster_id,
        data.amount
      )
      break

    case 'MonsterSlowed':
      monsterManager.handleMonsterSlowed(
        data.monster_id,
        data.move_mult,
        Number(data.duration_ms)
      )
      break
    case 'MonsterSkillStarted':
      monsterManager.handleMonsterSkillStarted(
        data.monster_id,
        data.skill,
        data.rotation,
        data.range,
        data.half_angle
      )
      markMonsterSkillSpots(
        data.monster_id,
        data.skill,
        data.spots,
        data.spot_radius
      )
      break

    case 'MonsterSwung':
      monsterManager.handleMonsterAttackStarted(data.monster_id, 0, data.at)
      break

    case 'MonsterGroundStrike': {
      monsterManager.handleMonsterAttackStarted(
        data.monster_id,
        250,
        data.position
      )
      const striker = monsterManager.monsters.get(data.monster_id)
      playGroundEruption({
        position: data.position,
        floorLevel: data.floor_level,
        radius: data.radius,
        startedAt: Date.now(),
        impactMs: data.impact_ms,
        sound: striker && getMonsterDef(striker.type)?.rangedAttackSound,
      })
      break
    }

    case 'MonsterSkillStruck':
      handleMonsterSkillStruck(data.victims, data.burn)
      break

    case 'MonsterSkillReflected': {
      const state = get(gameStore)
      const own = state.currentPlayer?.id === data.player_id
      addCombatMessage({
        text: translate('combat.skillReflected', { damage: data.damage }),
        sender: own ? 'local' : 'remote',
        name: own
          ? translate('chat.you')
          : state.otherPlayers.get(data.player_id)?.name ||
            translate('chat.unknown'),
        hit: true,
      })
      monsterManager.handleMonsterAttacked(
        data.monster_id,
        data.player_id,
        true,
        data.damage,
        null,
        false,
        false,
        0
      )
      break
    }

    case 'MonsterDormant':
      monsterManager.handleMonsterDormant(data.monster_id, data.dormant)
      break

    case 'MonsterStared': {
      const state = get(gameStore)
      monsterManager.handleMonsterAttackStarted(
        data.monster_id,
        0,
        state.currentPlayer?.id === data.player_id
          ? state.currentPlayer?.position
          : remotePlayerManager.players.get(data.player_id)?.position
      )
      break
    }

    case 'MonsterAttackedPlayer': {
      const gameState = get(gameStore)
      const isCurrentPlayer = gameState.currentPlayer?.id === data.player_id
      const target = isCurrentPlayer
        ? gameState.currentPlayer
        : gameState.otherPlayers.get(data.player_id)
      const targetPos = isCurrentPlayer
        ? gameState.currentPlayer?.position
        : remotePlayerManager.players.get(data.player_id)?.position
      const monster = monsterManager.monsters.get(data.monster_id)
      // A ground strike's swing and eruption already played; this is its impact.
      if (!data.ranged) {
        monsterManager.handleMonsterAttackStarted(
          data.monster_id,
          250,
          targetPos
        )
      }

      const impactDelayMs = data.ranged
        ? 0
        : monsterManager.getMonsterAttackDamageTextDelayMs(data.monster_id)

      reactToMonsterBlow(
        data.player_id,
        data.hit,
        data.damage,
        data.current_health,
        impactDelayMs
      )
      const monsterDef = monster && getMonsterDef(monster.type)
      if (!data.hit && !data.ranged && !monsterDef?.attackSound) {
        // Whoosh with the monster's weapon material; unarmed types fall
        // through to the default miss sound.
        const monsterWeapon = monsterDef?.weapon
        playSwordMissSound(
          getMaterialMissSoundUrl(
            monsterWeapon ? getItemDef(monsterWeapon)?.material : undefined
          ),
          impactDelayMs
        )
      }
      updatePlayer(data.player_id, {
        health: data.current_health,
      })

      const monsterTargetName = isCurrentPlayer
        ? translate('chat.you')
        : (target?.name ?? translate('chat.unknown'))
      addCombatMessage({
        text: data.hit
          ? translate('combat.monsterHit', {
              roll: data.roll,
              name: monsterTargetName,
              damage: data.damage,
            })
          : translate('combat.miss', { roll: data.roll }),
        sender: 'system',
        name: translate('combat.monster'),
        hit: data.hit,
      })
      break
    }

    case 'PlayerDead': {
      remoteObjectInteractions.delete(data.player_id)
      console.log('Player dead:', data.player_id)
      stopPlayerInstrument(data.player_id)
      const gameState = get(gameStore)
      const isDeadCurrentPlayer = gameState.currentPlayer?.id === data.player_id
      const deadPlayer = isDeadCurrentPlayer
        ? gameState.currentPlayer
        : gameState.otherPlayers.get(data.player_id)
      const deadPlayerName = isDeadCurrentPlayer
        ? translate('chat.you')
        : (deadPlayer?.name ?? translate('chat.unknown'))
      if (deadPlayer && claimPlayerDeath(data.player_id)) {
        playPlayerDeathSound(deadPlayer.gender)
      }
      addCombatMessage({
        text: isDeadCurrentPlayer
          ? translate('combat.youSlain')
          : translate('combat.playerSlain', { name: deadPlayerName }),
        sender: 'system',
      })

      if (!isDeadCurrentPlayer) {
        remotePlayerManager.handleDead(data.player_id)
      }
      break
    }

    case 'Kicked': {
      console.warn('Kicked from server:', data.reason)
      events.kicked.emit(data.reason)
      resetGameStore()
      monsterManager.reset()
      remoteObjectInteractions.clear()
      remotePlayerManager.reset()
      disconnect()
      break
    }

    case 'ServerNotice': {
      serverNotice.set(data.message ?? null)
      break
    }

    case 'PlayerRespawned': {
      const serverPlayer: ServerPlayer = data.player
      remoteObjectInteractions.delete(serverPlayer.id)
      stopPlayerInstrument(serverPlayer.id)
      console.log('Player respawned:', serverPlayer.id)
      const gameState = get(gameStore)
      const isCurrentPlayerRespawned =
        gameState.currentPlayer?.id === serverPlayer.id

      if (isCurrentPlayerRespawned) {
        const respawnPosition = new Vector3(
          serverPlayer.position.x,
          serverPlayer.position.y,
          serverPlayer.position.z
        )
        updatePlayer(serverPlayer.id, {
          position: respawnPosition,
          health: serverPlayer.health,
          maxHealth: serverPlayer.max_health,
        })
        // A death lands on the inn's floor; a talisman revive stays put.
        syncOwnFloor(
          serverPlayer.floor_level,
          serverPlayer.position.x,
          serverPlayer.position.z
        )
        requestCameraReset()
        addChatMessage({ text: translate('system.revived'), sender: 'system' })
        events.playerRelocated.emit(
          serverPlayer.position,
          serverPlayer.rotation
        )
      } else {
        // Respawns now travel across floors (for NPCs tending the sick
        // room); a player this client doesn't render is not ours to move.
        if (!gameState.otherPlayers.has(serverPlayer.id)) break
        updatePlayer(serverPlayer.id, toRemotePlayer(serverPlayer))
        addChatMessage({
          text: translate('system.playerRevived', { name: serverPlayer.name }),
          sender: 'system',
        })
        remotePlayerManager.handleRespawn(
          serverPlayer.id,
          serverPlayer.position,
          serverPlayer.rotation
        )
        if (serverPlayer.object_type) {
          applyObjectInteraction(
            serverPlayer.id,
            serverPlayer.object_type,
            serverPlayer.position.x,
            serverPlayer.position.z,
            serverPlayer.object_id
          )
        }
      }
      events.playerRespawned.emit(serverPlayer.id)
      // After the idle transition the emit triggers, so it keeps the pose.
      if (isCurrentPlayerRespawned && serverPlayer.object_type) {
        respawnPoseRequest.set({
          objectType: serverPlayer.object_type,
          objectId: serverPlayer.object_id ?? null,
        })
      }
      break
    }

    case 'PlayerHealthUpdate': {
      const gameState = get(gameStore)
      const isCurrentPlayer = gameState.currentPlayer?.id === data.player_id

      let regenInfo = undefined
      if (isCurrentPlayer && gameState.currentPlayer) {
        const diff = data.health - gameState.currentPlayer.health
        if (diff > 0) {
          const prevTrigger =
            gameState.currentPlayer.lastRegenInfo?.trigger ?? 0
          regenInfo = {
            damage: diff,
            hit: true,
            trigger: prevTrigger + 1,
          }
        }
      }

      updatePlayer(data.player_id, {
        health: data.health,
        maxHealth: data.max_health,
        ...(isCurrentPlayer ? { lastRegenInfo: regenInfo } : {}),
      })
      break
    }

    case 'PlayerRadianceToggled':
      updatePlayer(data.player_id, { radianceOn: data.enabled })
      break
    case 'PlayerRageToggled':
      updatePlayer(data.player_id, { raging: data.enabled })
      break

    case 'PlayerMountChanged': {
      updatePlayer(data.player_id, { mount: data.mount })
      break
    }

    case 'PlayerWetToggled': {
      const state = get(gameStore)
      if (state.currentPlayer?.id === data.player_id) {
        break
      }
      updatePlayer(data.player_id, { wet: data.wet })
      break
    }

    case 'PlayerPetrifiedToggled': {
      updatePlayer(data.player_id, { petrified: data.petrified })
      if (data.petrified) playPetrifySound()
      break
    }

    case 'PlayerTitleChanged': {
      updatePlayer(data.player_id, { title: data.title ?? null })
      break
    }

    case 'PlayerAppearanceChanged': {
      updatePlayer(data.player_id, { appearance: data.appearance })
      break
    }

    case 'AppearanceChangeResult':
      applySalonResult(data)
      break

    case 'Bookmarks':
      applyBookmarks(data.bookmarks)
      break

    case 'SeasonalEvents':
      applySeasonalEvents(data)
      break

    case 'ObjectRegionsChanged':
      for (const [rx, rz] of data.regions as [number, number][])
        objectManager.invalidate(rx, rz)
      break

    case 'BookmarkRefused':
      refuseBookmark(data.error)
      break

    case 'BlessResult':
      applyBlessResult(data)
      break

    case 'PlayerFamilyChanged': {
      updatePlayer(data.player_id, { family: data.family ?? null })
      break
    }

    case 'PlayerTitles': {
      earnedTitles.set(data.titles ?? [])
      const state = get(gameStore)
      if (state.currentPlayer) {
        updatePlayer(state.currentPlayer.id, { title: data.active ?? null })
      }
      break
    }

    case 'TitleEarned': {
      addChatMessage({
        text: translate('system.titleEarned', {
          title: titleNameNow(data.title),
        }),
        sender: 'system',
      })
      break
    }

    case 'PlayerGearChanged':
      if (!isSelfPlayer(data.player_id))
        updatePlayer(data.player_id, { gear: data.gear })
      break

    case 'CapeDyePrompt': {
      capeDyeDialog.set({ instanceId: data.instance_id })
      break
    }

    case 'LandClaimPrompt': {
      resetHousePlacement()
      applyLandClaimPreview(data)
      break
    }
    case 'LandscapingMode':
      stopEstateChestMode()
      resetHousePlacement()
      openLandscapingMode(data)
      inventoryVisible.set(false)
      fenceError.set(null)
      break
    case 'LandscapingPaletteUnlocked':
      landscapingMode.update((mode) =>
        mode ? { ...mode, palette: data.palette } : null
      )
      break
    case 'LandscapeChanged':
      for (const tile of data.tiles as LandscapingTile[]) {
        get(editorSplatManager)?.setSplatmap(
          tile.tile_x,
          tile.tile_z,
          new Uint8Array(tile.splat)
        )
        const mask = new Uint8Array(tile.cleared)
        get(editorGrassDataManager)?.applyLandscapingMask(
          tile.tile_x,
          tile.tile_z,
          mask
        )
        get(editorTreeDataManager)?.applyLandscapingMask(
          tile.tile_x,
          tile.tile_z,
          mask
        )
      }
      break
    case 'LandscapeInvalidated':
      for (const [tx, tz] of data.tiles as [number, number][]) {
        get(editorSplatManager)?.invalidateLandscaping(tx, tz)
        get(editorGrassDataManager)?.invalidateLandscaping(tx, tz)
        get(editorTreeDataManager)?.invalidateLandscaping(tx, tz)
      }
      break
    case 'LandscapeEditResult':
      landscapingPending.set(false)
      landscapingError.set(data.error ?? null)
      break
    case 'FenceVisibility':
      applyFenceVisibility(data.added, data.removed)
      break
    case 'ImpoundOffered':
      openImpound(data.npc_player_id)
      break
    case 'WatchOffered':
      watchOffer.set({
        npcPlayerId: data.npc_player_id,
        sergeant: data.sergeant,
        departsMinute: data.departs_minute,
        wage: Number(data.wage),
      })
      break
    case 'WatchRackState':
      if (!get(watchRack)) openWatchAutoPanel(inventoryVisible)
      watchRack.set({
        objectId: data.object_id,
        onRack: data.on_rack ?? [],
        owed: data.owed ?? [],
        returnable: data.returnable,
      })
      break
    case 'WatchDuty':
      watchDuty.set(data.duty ?? null)
      if (data.duty) {
        watchOffer.set(null)
      } else {
        watchRack.set(null)
        closeWatchAutoPanel(inventoryVisible)
      }
      break
    case 'MaidRoster': {
      const opening = !get(maidRoster)
      maidRoster.set({
        npcPlayerId: data.npc_player_id,
        entries: data.entries,
        intro: data.intro ?? null,
        offers: data.offers,
        contracts: data.contracts,
        ownsEstate: data.owns_estate,
      })
      if (opening && !get(gameStore).chatBubbles.has(data.npc_player_id)) {
        const line = translate('maid.greeting')
        logSpokenLine(data.npc_player_id, line)
        addChatBubble(data.npc_player_id, line)
      }
      break
    }
    case 'MaidContracts':
      maidRoster.update((roster) =>
        roster ? { ...roster, contracts: data.contracts } : roster
      )
      break
    case 'MaidDuty':
      maidDuty.set(data.duty ? { ...data.duty, receivedAt: Date.now() } : null)
      if (!data.duty) {
        uniformWardrobe.set(null)
        closeWatchAutoPanel(characterPanelVisible)
      }
      break
    case 'UniformWardrobeState':
      if (data.error) {
        addChatMessage({ text: data.error, sender: 'system' })
      }
      if (data.state && !get(uniformWardrobe)) {
        openWatchAutoPanel(characterPanelVisible)
      }
      uniformWardrobe.set(data.state ?? null)
      if (!data.state) closeWatchAutoPanel(characterPanelVisible)
      break
    case 'DebugPreviewUi':
      void import('../utils/debugUiPreview').then(({ runDebugUiCommand }) => {
        addChatMessage({
          text: runDebugUiCommand(data.name),
          sender: 'system',
        })
      })
      break
    case 'AdminFollowChanged':
      setAdminFollow(
        data.target == null ? null : { id: data.target, name: data.name }
      )
      break
    case 'ImpoundState':
      applyImpoundState(data)
      break
    case 'FenceEditResult':
      fencePending.set(false)
      fenceError.set(data.error ?? null)
      break
    case 'EstateChestMode':
      stopFenceMode()
      selectedEstateFurniture.set(null)
      startEstateFurniturePlacement({ ...data, kind: 'place' })
      inventoryVisible.set(false)
      break
    case 'EstateFurnitureMoveMode':
      if (get(selectedEstateFurniture)?.id !== data.furniture.id) break
      stopFenceMode()
      startEstateFurniturePlacement({
        kind: 'move',
        furniture: data.furniture,
        item_def_id: data.furniture.item_def_id,
        owner_id: data.furniture.owner_id,
        plots: data.plots,
      })
      inventoryVisible.set(false)
      break
    case 'EstateChestVisibility':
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
      break
    case 'EstateChestEditResult':
      applyEstateFurnitureEditResult(data.error ?? null)
      break
    case 'FurniturePurchaseResult':
      furniturePurchasePending.set(false)
      furnitureShopError.set(data.error ?? null)
      if (!data.error) clearFurnitureBasket()
      break
    case 'EstateChestState':
      estateChestPending.set(false)
      if (data.error) estateChestError.set(data.error)
      if (data.state) {
        const opening = get(openEstateChest) === null
        openEstateChest.set(data.state)
        if (opening) openWatchAutoPanel(inventoryVisible)
      }
      break

    case 'LandClaimed': {
      landClaimDialog.update((claim) =>
        claim ? { ...claim, status: 'claimed' } : null
      )
      addChatMessage({
        text: translate('system.landClaimed'),
        sender: 'system',
      })
      break
    }

    case 'LandRejected': {
      landClaimDialog.update((claim) =>
        claim ? { ...claim, status: 'rejected', reason: data.reason } : null
      )
      addChatMessage({
        text: data.reason,
        autoTranslate: true,
        sender: 'system',
      })
      break
    }

    case 'CapeTexturePrompt': {
      capeTextureDialog.set({ instanceId: data.instance_id })
      break
    }

    case 'PlayerMusicStarted': {
      const isMe = isSelfPlayer(data.player_id)
      stopPlayerInstrument(data.player_id)
      startMusicPerformance(data.player_id, data.track, isMe, data.elapsed_secs)
      // Our own /play_music went to the server unresolved; its reply names
      // the track and is what strikes up our emote.
      if (isMe) emoteRequest.set(MUSIC_EMOTE_ANIM)
      const who = isMe
        ? null
        : (get(gameStore).otherPlayers.get(data.player_id)?.name ??
          translate('chat.someone'))
      addChatMessage({
        text: who
          ? translate('system.playerPlayMusic', {
              name: who,
              track: data.track,
            })
          : translate('system.playMusic', { track: data.track }),
        sender: 'system',
      })
      break
    }

    case 'PlayerInstrumentStarted': {
      clearInstrumentNoteTimers(data.player_id)
      stopInstrumentPerformer(data.player_id)
      stopBattleHymnTune(data.player_id)
      if (isSelfPlayer(data.player_id)) {
        emotePanelVisible.set(false)
        openInstrumentPanel()
        emoteRequest.set(MUSIC_EMOTE_ANIM)
      } else {
        holdLiveInstrumentQuiet()
      }
      // Quiet the playlist first, or stopMusicPerformance restarts it under
      // the live session.
      stopMusicPerformance(data.player_id)
      break
    }

    case 'PlayerDanceSync':
      // PlayerModel seeks the loop to this beat, for us and for remotes.
      setDanceBeat(data.player_id, data.elapsed_secs * 1000)
      break

    case 'PlayerInstrumentNotes': {
      playRemoteInstrumentNotes(
        data.player_id,
        data.position,
        data.floor_level,
        data.events
      )
      break
    }

    case 'PlayerInteractionChanged': {
      // The old loop's beat ends here; a new loop's PlayerDanceSync follows.
      clearDanceBeat(data.player_id)
      // Leaving the strum ends the tune, for the performer too.
      applyInteractionChange(data.player_id, data.object_type ?? null)
      if (data.object_type !== MUSIC_EMOTE_ANIM) {
        stopPlayerInstrument(data.player_id)
      }
      const state = get(gameStore)
      if (state.currentPlayer?.id === data.player_id) {
        events.interactionChanged.emit(data)
        if (!data.object_type) emoteStopRequest.set(true)
        if (data.object_type === 'chair') openSalonFromChair()
        // Our own /emote went to the server unresolved; this broadcast is
        // its reply, the way PlayerMusicStarted starts /play_music.
        if (data.object_type && SLASH_EMOTE_ANIMS.has(data.object_type)) {
          emoteRequest.set(data.object_type)
        }
        break
      }
      const ft: string | null = data.object_type ?? null
      remotePlayerManager.setAuthoritativePose(
        data.player_id,
        data.position,
        data.rotation
      )
      updatePlayer(data.player_id, { floorLevel: data.floor_level })
      if (ft) {
        applyObjectInteraction(
          data.player_id,
          ft,
          data.position.x,
          data.position.z,
          data.object_id
        )
      } else {
        remoteObjectInteractions.delete(data.player_id)
        remotePlayerManager.handleStopInteraction(data.player_id)
      }
      break
    }

    case 'AltarStatus':
      handleAltarStatus(data)
      break

    case 'NoticeBoard':
      handleNoticeBoard(data)
      break

    case 'NoticePostView':
      handleNoticePostView(data)
      break

    case 'NoticeBoardRefused':
      handleNoticeBoardRefused(data.reason)
      break

    case 'NoticeBoardPapers':
      handleNoticeBoardPapers(data)
      break

    case 'Mailbox':
      handleMailbox(data)
      break

    case 'MailLetter':
      handleMailLetter(data)
      break

    case 'MailSent':
      handleMailSent(data.recipient)
      break

    case 'MailRefused':
      handleMailRefused(data.reason)
      break

    case 'MailNotice':
      handleMailNotice(data.unread)
      break

    case 'FieldRaidNotice':
      handleFieldRaidNotice(data)
      break

    case 'FieldBossWaking':
      handleFieldBossWaking(data)
      break

    case 'FieldBossSleeping':
      handleFieldBossSleeping(data)
      break

    case 'WarHornBlown':
      if (localFloorLevel() === 0)
        warHornBlown.emit(data.player_id, listenerGain(data.position, 0))
      break

    case 'EstateDefenseStatus':
      if (handleEstateDefenseStatus(data.state)) playSwordHitSound()
      break

    case 'EstateDefenseWave':
      handleEstateDefenseWave(data.spawns, data.rise_in_ms, data.leader)
      break

    case 'EstateDefenseEnded':
      handleEstateDefenseEnded(
        data.estate_id,
        data.banner,
        data.outcome,
        data.open_in_ms,
        data.vanished,
        data.vanish_in_ms
      )
      if (data.outcome !== 'held') playPropSound('defenseLost')
      break

    case 'InteractionRejected': {
      // The event only cancels an in-flight interaction animation, so the
      // refusal would otherwise be silent. Reasons are sentences except the
      // machine codes mapped here (same pattern as PlayerAttackRejected).
      const reasonText: Record<string, string> = {
        occupied: translate('system.occupied'),
        no_pickaxe: translate('system.noPickaxe'),
      }
      addChatMessage({
        text: reasonText[data.reason] ?? data.reason,
        autoTranslate: !reasonText[data.reason],
        sender: 'system',
      })
      events.interactionRejected.emit(data.reason)
      break
    }

    case 'DungeonChestOpened': {
      // No items + no gold = re-open of a chest already claimed tonight;
      // the lid still swings, showing an empty box.
      if (dungeonManager.markTreasureChestOpened(data.entrance_id))
        playPropSound('chestOpen')
      const empty = (data.item_def_ids as string[]).length === 0 && !data.gold
      addChatMessage({
        text: empty
          ? translate('system.chestEmpty')
          : translate('system.chestOpened', {
              name: actorName(data.player_id),
              gold: data.gold,
            }),
        sender: 'system',
      })
      break
    }

    case 'DungeonStatues':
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
      break

    case 'DungeonPropsState':
      dungeonManager.setPropsState(
        data.entrance_id,
        data.depth,
        data.broken,
        data.opened
      )
      break

    // Snapshots reconcile silently; only live broadcasts play prop sounds.
    case 'DungeonPropBroken': {
      const isLocal = get(gameStore).currentPlayer?.id === data.player_id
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
          break
        }
        if (remotePlayerManager.handleAttack(data.player_id, scheduleBreak)) {
          break
        }
      }
      applyBreak()
      break
    }

    case 'DungeonPropOpened': {
      const isNew = dungeonManager.markPropOpened(
        data.entrance_id,
        data.depth,
        data.prop_id
      )
      if (isNew) playPropSound('chestOpen')
      break
    }

    case 'DoorState':
      applyDoorState(data.door, data.is_open ?? null)
      break

    case 'DungeonPropState':
      dungeonManager.applySubjectProp(
        data.entrance_id,
        data.depth,
        data.prop_id,
        data.active,
        data.broken,
        data.opened,
        data.offset
      )
      break

    case 'CartStruckPlayer':
      reactToMonsterBlow(data.player_id, true, data.damage, data.health, 0)
      break

    case 'DungeonCartPushed': {
      recordCartPush(data.pusher_id)
      const rolled = Math.abs(
        data.offset - dungeonManager.cartOffset(data.depth, data.prop_id)
      )
      dungeonManager.setCartOffset(
        data.entrance_id,
        data.depth,
        data.prop_id,
        data.offset
      )
      const impactMs = (rolled / cartRollSpeed()) * 1000
      if (data.struck_monster)
        monsterManager.handleStruck(
          data.struck_monster,
          data.pusher_id,
          data.damage,
          impactMs
        )
      break
    }

    case 'DungeonDiscoveries':
      discoveredDungeonIds.set(new Set(data.entrance_ids as string[]))
      break

    case 'HouseSpawned':
      housingManager.handleRemoteHouseSpawned(data.house)
      break

    case 'HousePlacementStarted':
      landClaimDialog.set(null)
      selectLandscapingTool('House')
      openHousePlacement(
        data.instance_id,
        data.item_name,
        data.house,
        data.plots
      )
      break

    case 'HousePlacementResult':
      applyHousePlacementResult(data.error ?? null)
      break

    case 'HouseDemolitionResult':
      applyHouseDemolitionResult(data.house_id, data.error ?? null)
      break

    case 'HouseUpdated':
      housingManager.handleRemoteHouseSpawned(data.house)
      break

    case 'HeightTilesInvalidated': {
      const heightManager = get(editorHeightManager)
      if (heightManager) {
        pendingHeightTileRefresh = pendingHeightTileRefresh
          .catch(() => {})
          .then(() => heightManager.refreshTiles(data.tiles ?? []))
        void pendingHeightTileRefresh.catch((error) =>
          console.warn('Failed to refresh terrain height tiles:', error)
        )
      }
      break
    }

    case 'TreeTilesInvalidated': {
      const treeDataManager = get(editorTreeDataManager)
      if (treeDataManager) {
        void pendingHeightTileRefresh
          .catch(() => {})
          .then(() => treeDataManager.refreshTiles(data.tiles ?? []))
      }
      break
    }

    case 'GrassTilesInvalidated': {
      const grassDataManager = get(editorGrassDataManager)
      if (grassDataManager) {
        void pendingHeightTileRefresh
          .catch(() => {})
          .then(() => grassDataManager.refreshTiles(data.tiles ?? []))
      }
      break
    }

    case 'HouseRemoved':
      housingManager.handleRemoteHouseRemoved(data.house_id)
      break

    case 'HousesInArea':
      housingManager.handleRemoteHousesBatch(data.houses)
      break

    case 'EquipmentEnchantSucceeded':
      queueEnchantSuccess(data.player_id, data.weapon)
      break

    case 'PlayerLeveledUp':
      queueLevelUp(data.player_id)
      break

    case 'MergerCelebrated':
      queueMergerCelebration(data.position)
      break

    case 'MergerPledgeOffered':
      mergerPledgeOpen.set(true)
      break

    case 'BlessingOffered':
      openBlessing(data.npc_player_id)
      break

    case 'FamilyEmblemShown':
      showFamilyEmblem(data.player_name, data.emblem)
      break

    case 'InventoryState':
      setInventory(data.inventory)
      break
    case 'InventoryUpdated':
      setInventory(data.inventory)
      break

    case 'GroundItemSpawned': {
      const item = data.item as ServerGroundItem
      groundItemManager.spawn(item, { animateSpawn: true })
      if (
        item.dropped_by == null &&
        getItemDef(item.item_def_id)?.category === 'dungeon_key'
      ) {
        playPropSound('keyDrop')
      }
      // Only what a hand put down: loot announces itself by landing.
      announceGroundItem(
        item.dropped_by,
        item.item_def_id,
        'droppedItem',
        item.quantity
      )
      break
    }

    case 'GroundItemAppeared':
      groundItemManager.spawn(data.item as ServerGroundItem)
      break

    case 'GroundItemRemoved': {
      // Read the pile before the removal drops it — who looted what matters
      // in a party, where one bag takes the drop everybody fought for.
      const taken =
        data.picked_up_by != null
          ? groundItemManager.items.get(data.instance_id)
          : undefined
      groundItemManager.remove(data.instance_id)
      // Self currency pickups: the server's system line reports the payout.
      const selfCurrency =
        taken != null &&
        getItemDef(taken.itemDefId)?.category === 'currency' &&
        isSelfPlayer(data.picked_up_by)
      if (!selfCurrency) {
        announceGroundItem(
          data.picked_up_by,
          taken?.itemDefId,
          'pickedUpItem',
          taken?.quantity
        )
      }
      break
    }

    case 'GroundItemQuantityChanged': {
      const pile = groundItemManager.items.get(data.instance_id)
      groundItemManager.setQuantity(data.instance_id, data.quantity)
      // The picker already got the server's took-X-left-Y system line.
      if (pile && !isSelfPlayer(data.picked_up_by)) {
        announceGroundItem(
          data.picked_up_by,
          pile.itemDefId,
          'pickedUpItem',
          pile.quantity - data.quantity
        )
      }
      break
    }

    case 'GroundItemClaimEnded':
      groundItemManager.endClaim(data.instance_id)
      break

    case 'ShopState': {
      const session = {
        merchantPlayerId: data.merchant_player_id,
        merchantName: data.merchant_name,
        catalog: data.catalog ?? [],
        sellRatePercent: data.sell_rate_percent,
        priceIndexPercent: data.price_index_percent ?? 100,
        wishlist: data.wishlist ?? [],
        stock: (data.stock ?? []).map(
          (entry: { item_def_id: string; quantity: number }) => ({
            itemDefId: entry.item_def_id,
            quantity: entry.quantity,
          })
        ),
        buyback: mapBuyback(data.buyback),
      }
      setMerchantDeals(data.merchant_player_id, data.active_deals ?? [])
      // Open directly only when the player asked for this shop (or it's a
      // refresh of the one already on screen). An NPC-pushed open_trade is
      // an *offer*: the window covers much of the screen, so it just shows
      // a small accept/decline toast instead of hijacking the view.
      const current = get(shopSession)
      if (
        watchMode ||
        wasShopRequested(data.merchant_player_id) ||
        current?.merchantPlayerId === data.merchant_player_id
      ) {
        shopSession.set(session)
      } else {
        pendingTradeOffer.set({ session, offeredAt: Date.now() })
      }
      break
    }

    case 'RespawnOptions':
      respawnOptions.set(data)
      break

    case 'LandAccountState': {
      if (get(shopSession)?.merchantPlayerId !== data.merchant_player_id) break
      landTransferPending.set(false)
      landAccountError.set(data.error ?? null)
      if (!data.error) landAccount.set(data)
      break
    }

    case 'GoldUpdate':
      playerGold.set(Number(data.gold))
      break

    case 'EffectiveStatsUpdated':
      playerEffectiveStats.set({
        guard: Number(data.guard),
        cha: Number(data.cha),
        int: Number(data.int),
        maxHpBonus: Number(data.max_hp_bonus ?? 0),
        criticalChancePercent: Number(data.critical_chance_percent),
      })
      break

    case 'GoldGained': {
      const state = get(gameStore)
      const playerId = state.currentPlayer?.id
      if (playerId) {
        updatePlayer(playerId, {
          lastGoldInfo: {
            amount: Number(data.amount),
            trigger: (state.currentPlayer?.lastGoldInfo?.trigger ?? 0) + 1,
          },
        })
      }
      break
    }

    case 'TradeError':
      addChatMessage({
        text: data.message,
        localization: data.localization,
        autoTranslate: true,
        sender: 'system',
      })
      break

    case 'DealUpdated':
      applyDealUpdate(
        data.merchant_player_id,
        data.item_def_id,
        data.kind,
        data.modifier_pct,
        data.expires_in_secs
      )
      break

    case 'BuybackUpdated':
      shopSession.update((session) =>
        session && session.merchantPlayerId === data.merchant_player_id
          ? { ...session, buyback: mapBuyback(data.buyback) }
          : session
      )
      break

    case 'XpGained': {
      const gameState = get(gameStore)
      const previousPlayer = gameState.currentPlayer
      const previousLevel =
        previousPlayer && previousPlayer.id === data.player_id
          ? previousPlayer.level
          : null
      const isCurrentPlayer = previousPlayer?.id === data.player_id
      const newTotalXp = Number(data.total_xp)
      const xpLost = Number(data.xp_lost ?? 0)
      // Concurrent kill shares can leave the server out of XP order, so a late
      // notice may carry an older total. Keep the gain message, but never roll
      // the displayed XP or level backwards on it.
      const isStaleGain =
        xpLost === 0 &&
        isCurrentPlayer &&
        newTotalXp < (previousPlayer?.totalXp ?? 0)

      let regenInfo = undefined
      if (isCurrentPlayer && previousPlayer) {
        const diff = data.current_hp - previousPlayer.health
        if (diff > 0) {
          const prevTrigger = previousPlayer.lastRegenInfo?.trigger ?? 0
          regenInfo = {
            damage: diff,
            hit: true,
            trigger: prevTrigger + 1,
          }
        }
      }

      // A kill's XP lands on the badge as that monster starts going down, so
      // the gauge spark rides the death animation instead of the packet.
      const source = data.source as XpSource
      const killedId: string | null =
        typeof source === 'object' ? source.Kill.monster_id : null
      const heldForKill =
        isCurrentPlayer &&
        !isStaleGain &&
        data.xp_amount > 0 &&
        killedId !== null &&
        monsterManager.isDeathPending(killedId)
          ? killedId
          : null
      // An immediate change (the death penalty) must land on top of a held
      // kill, never under it.
      if (isCurrentPlayer && !heldForKill) releaseXpArrival()
      updatePlayer(data.player_id, {
        ...(isStaleGain || heldForKill
          ? {}
          : { level: data.new_level, totalXp: newTotalXp }),
        health: data.current_hp,
        maxHealth: data.max_hp,
        ...(isCurrentPlayer ? { lastRegenInfo: regenInfo } : {}),
      })
      // Held XP takes its combat-log lines with it, so the badge, the
      // character panel and the chat all turn over on the same beat.
      const lines: string[] = []
      if (source === 'InnRecovery') {
        lines.push(
          translate('combat.xpRecovered', { amount: Number(data.xp_amount) })
        )
      } else if (data.xp_amount > 0) {
        lines.push(translate('combat.xpGained', { amount: data.xp_amount }))
      } else if (previousLevel !== null) {
        lines.push(
          xpLost > 0
            ? translate('combat.xpLost', { amount: xpLost })
            : translate('combat.deathPenalty')
        )
      }
      if (!isStaleGain) {
        if (data.leveled_up) {
          lines.push(translate('combat.levelUp', { level: data.new_level }))
        } else if (previousLevel !== null && data.new_level < previousLevel) {
          lines.push(translate('combat.levelDown', { level: data.new_level }))
        }
      }
      if (heldForKill) {
        const playerId = data.player_id
        queueXpArrival(
          { level: data.new_level, totalXp: newTotalXp, lines },
          heldForKill,
          (xp) => {
            // Coalesced arrivals keep only the last callback, so compare levels.
            const before = get(gameStore).currentPlayer?.level ?? xp.level
            updatePlayer(playerId, { level: xp.level, totalXp: xp.totalXp })
            if (xp.level > before) queueLevelUp(playerId)
            for (const text of xp.lines) {
              addCombatMessage({ text, sender: 'local' })
            }
          }
        )
      } else {
        for (const text of lines) addCombatMessage({ text, sender: 'local' })
        if (isCurrentPlayer && !isStaleGain && data.leveled_up)
          queueLevelUp(data.player_id)
      }
      break
    }

    case 'SkillsUpdate':
      skillsStore.set(data.skills)
      break

    case 'FishingCasted': {
      // The float spends the swing + flight in the air; it splashes down
      // (and first renders) on the same schedule as the splash sound.
      upsertBobber(
        data.player_id,
        data.position,
        FISHING_CAST_SWING_DELAY_MS + fishing_cast_ms()
      )
      if (isSelfPlayer(data.player_id)) {
        myFishing.set({ phase: 'casting' })
        // Whoosh on the visible swing; splash one flight time (CAST_MS) later.
        playFishingSound('cast', FISHING_CAST_SWING_DELAY_MS)
        playFishingSound(
          'splash',
          FISHING_CAST_SWING_DELAY_MS + fishing_cast_ms()
        )
        addCombatMessage({ text: translate('fishing.cast'), sender: 'local' })
      } else {
        // Interact state ignores late moves; apply the server-computed facing.
        remotePlayerManager.handleInteraction(
          data.player_id,
          FishingAnimationName.CAST,
          0,
          data.rotation
        )
      }
      break
    }

    case 'FishingBite': {
      markBobberBite(data.player_id)
      if (isSelfPlayer(data.player_id)) {
        myFishing.set({ phase: 'bite' })
        playFishingSound('plop')
        addCombatMessage({
          text: translate('fishing.bite'),
          sender: 'local',
        })
      }
      break
    }

    case 'FishingFight': {
      updateBobberFight(
        data.player_id,
        data.bobber,
        data.fish_state,
        data.stamina_pct,
        data.stance
      )
      if (isSelfPlayer(data.player_id)) {
        if (get(myFishing).phase === 'bite' && data.trophy) {
          addCombatMessage({
            text: translate('fishing.trophyFight', {
              tension: fishing_trophy_min_tension(),
            }),
            sender: 'local',
          })
        }
        applyFightUpdate(
          data.fish_state,
          data.tension_pct,
          data.stamina_pct,
          data.trophy
        )
      }
      break
    }

    case 'FishingEnded': {
      const caught = data.outcome?.Caught
      if (caught && getItemDef(caught.item_def_id)?.category === 'fish') {
        landFishingCatch(data.player_id, caught)
      } else {
        removeBobber(data.player_id)
      }
      const isSelf = isSelfPlayer(data.player_id)
      if (!isSelf) remotePlayerManager.handleStopInteraction(data.player_id)
      // Bystander celebration: everyone in radius hears about a trophy.
      if (!isSelf && data.outcome?.Caught?.trophy) {
        const { item_def_id, size_cm } = data.outcome.Caught
        const who = actorName(data.player_id)
        const fishName = itemDisplayName(item_def_id)
        addCombatMessage({
          text: translate('fishing.playerTrophy', {
            name: who,
            fish: fishName,
            size: size_cm,
          }),
          sender: 'local',
        })
      }
      if (isSelf) {
        myFishing.set({ phase: 'idle' })
        cancelPendingFishingSounds()
        const outcome = data.outcome
        if (outcome === 'Escaped') {
          playFishingSound('snap')
          addCombatMessage({
            text: translate('fishing.escaped'),
            sender: 'local',
          })
          addChatMessage({
            text: translate('fishing.escaped'),
            sender: 'system',
          })
        } else if (outcome === 'Aborted') {
          addCombatMessage({ text: translate('fishing.reel'), sender: 'local' })
        } else if (outcome?.Caught) {
          playFishingSound('catch')
          const { item_def_id, size_cm, trophy } = outcome.Caught
          const text = catchMessage(
            getItemDef(item_def_id),
            item_def_id,
            size_cm,
            trophy
          )
          addCombatMessage({ text, sender: 'local' })
          addChatMessage({ text, sender: 'system' })
        }
      }
      break
    }

    case 'FishingError':
      reportSkillFailure(data.message, 'combat')
      break

    case 'ManaUpdate':
      manaState.set({ mana: data.mana, max_mana: data.max_mana })
      break
    case 'TempHealthUpdate':
      tempHealth.set(data.amount)
      break
    case 'XpRecoveryUpdate': {
      setXpRecovery(
        Number(data.soup_xp),
        data.soup_secs_left,
        Number(data.buff_xp_left),
        data.buff_secs_left
      )
      const ended = data.ended as keyof typeof SOUP_END_MESSAGES | null
      if (ended) {
        addCombatMessage({
          text: translate(SOUP_END_MESSAGES[ended]),
          sender: 'local',
        })
      }
      break
    }
    case 'HungerUpdate': {
      const prev = get(hungerState)
      const band = data.state as HungerBand
      hungerState.set({
        satiation: data.satiation,
        band,
        moveMult: data.move_mult,
        attackMult: data.attack_mult,
        carryMult: data.carry_mult,
      })
      if (prev && prev.band !== band) {
        addCombatMessage({
          text: translate(HUNGER_BAND_MESSAGES[band]),
          sender: 'local',
        })
      }
      break
    }

    // Direct to the owner only: the full active list (doc/DEBUFF.md).
    case 'AbilityCooldowns':
      applyAbilityCooldowns(data.cooldowns as AbilityTimer[])
      break
    case 'BowMarkUpdate':
      updateBowMark(data.monster_id, Number(data.remaining_ms))
      break
    case 'InvisibilityChanged':
      localInvisible.set(data.invisible === true)
      break
    case 'BuffUpdate': {
      const before = get(activeBuffs)
      const next = timerSnapshot(data.buffs as AbilityTimer[])
      activeBuffs.set(next)
      if (
        next.guardian_ward &&
        (!before.guardian_ward ||
          next.guardian_ward - before.guardian_ward > 1000)
      ) {
        addCombatMessage({
          text: translate('buff.guardianWardApplied'),
          sender: 'local',
        })
      } else if (!next.guardian_ward && before.guardian_ward) {
        addCombatMessage({
          text: translate('buff.guardianWardExpired'),
          sender: 'local',
        })
      }
      for (const [id, key] of [
        ['rage', 'rage'],
        ['primal_roar', 'primalRoar'],
        ['battle_hymn', 'battleHymn'],
        ['radiance', 'radiance'],
        ['bow_mark', 'trueAim'],
      ] as const)
        if (!next[id] !== !before[id])
          addCombatMessage({
            text: translate(`buff.${key}${next[id] ? 'Applied' : 'Expired'}`),
            sender: 'local',
          })
      break
    }
    case 'InspectionResult':
      inspectionResult.set(data.inspection as InspectionResult)
      break
    case 'AbilityRejected': {
      abilityPending.set({})
      const name = abilityDisplayName(data.ability)
      let text: string
      if (data.reason === 'not_enough_mana')
        text = translate('skillFailure.mana')
      else if (data.reason === 'out_of_range')
        text = translate('skillFailure.range')
      else if (data.reason === 'too_close')
        text = translate('skillFailure.tooClose')
      else if (data.reason === 'blocked')
        text = translate('skillFailure.blocked')
      else if (data.reason === 'full_health')
        text = translate('skillFailure.fullHealth')
      else if (data.reason === 'not_undead')
        text = translate('skillFailure.notUndead')
      else if (data.reason === 'interrupted')
        text = translate('skillFailure.interrupted', { name })
      else if (data.reason === 'cooldown')
        text = translate('skillFailure.cooldown', { name })
      else if (data.reason === 'equipment')
        text = abilityEquipmentNotMet(data.ability)
      else text = abilityRequirementsNotMet(name)
      reportSkillFailure(text)
      break
    }
    case 'AbilityUsed':
      if (
        data.ability === GUARDIAN_WARD.id ||
        data.ability === 'radiance' ||
        data.ability === 'primal_roar'
      )
        queueAbilityEffect(data as Omit<AbilityEffectEvent, 'startedAt'>)
      break
    case 'DebuffUpdate': {
      const now = Date.now()
      const prevIds = new Set(get(activeDebuffs).map((d) => d.id))
      const next: ActiveDebuff[] = (
        data.debuffs as { id: string; remaining_ms: number }[]
      ).map((d) => ({ id: d.id, until: now + Number(d.remaining_ms) }))
      activeDebuffs.set(next)
      const nextIds = new Set(next.map((d) => d.id))
      for (const id of nextIds) {
        if (!prevIds.has(id)) {
          addCombatMessage({
            text: debuffPresentation(id).applied,
            sender: 'local',
          })
        }
      }
      for (const id of prevIds) {
        if (!nextIds.has(id)) {
          addCombatMessage({
            text: debuffPresentation(id).expired,
            sender: 'local',
          })
        }
      }
      break
    }

    case 'CampfireSpawned':
    case 'CampfireAppeared':
      campfireManager.spawn(data.campfire)
      break

    case 'CampfireRemoved':
      campfireManager.remove(data.campfire_id)
      break

    case 'StallPlaced':
    case 'StallAppeared':
      stallManager.spawn(data.stall)
      break

    case 'StallRemoved':
      stallManager.remove(data.stall_id)
      if (get(openStall)?.stall_id === data.stall_id) closeStallPanel()
      break

    case 'StallSignChanged':
      stallManager.setSign(data.stall_id, data.sign)
      break

    case 'StallState':
      openStall.set(data)
      break

    case 'TipHatPlaced':
    case 'TipHatAppeared':
      tipHatManager.spawn(data.tip_hat)
      break

    case 'TipHatRemoved':
      tipHatManager.remove(data.tip_hat_id)
      break

    case 'MealPlaced':
    case 'MealAppeared':
      mealManager.spawn(data.meal)
      break

    case 'MealEaten':
      mealManager.markEaten(data.meal_id)
      break

    case 'MealRemoved':
      mealManager.remove(data.meal_id)
      break

    case 'GrillStarted':
      grilling.set(true)
      break

    // The miner swings on their own client; others see swings until it ends.
    case 'MiningStarted':
      setMining(data.player_id, true)
      if (!isSelfPlayer(data.player_id)) startRemoteMining(data.player_id)
      break

    case 'MiningEnded': {
      const swingLeftMs = endMining(data.player_id)
      if (isSelfPlayer(data.player_id)) events.miningEnded.emit(swingLeftMs)
      else stopRemoteMining(data.player_id)
      const at =
        data.found &&
        dungeonManager.propAnchor(
          get(currentDungeonDepth),
          data.prop_id,
          MINED_TEXT_HEIGHT
        )
      if (data.found && at) {
        const [itemId, quantity] = data.found
        const name = itemDisplayName(itemId)
        showPropText(
          quantity > 1 ? `+${name} ×${quantity}` : `+${name}`,
          MINED_TEXT_COLOR,
          at
        )
      }
      break
    }

    case 'GrillEnded':
      grilling.set(false)
      if (data.grilled_item_def_id == null) {
        addCombatMessage({
          text: translate('system.grillInterrupted'),
          sender: 'local',
        })
      }
      break

    case 'DungeonReset':
      playDungeonSound('reset')
      break

    case 'DungeonLayoutVariants':
      dungeonManager.applyLayoutVariants(data.variants)
      break
  }
}

const SOUP_END_MESSAGES = {
  BuffCombat: 'combat.soupBuffBroken',
  CombatBeforeSoup: 'combat.soupLostToCombat',
  SoupLapsed: 'combat.soupLapsed',
} satisfies Record<string, MessageKey>

const HUNGER_BAND_MESSAGES: Record<HungerBand, MessageKey> = {
  Normal: 'hunger.normalMessage',
  Hungry: 'hunger.hungryMessage',
  Weak: 'hunger.weakMessage',
}

const DAGGER_REJECTION_MESSAGES: Record<string, MessageKey> = {
  cooldown: 'combat.skillCoolingDown',
  attack_cooldown: 'combat.attackCooldown',
  invalid_target: 'combat.invalid_target',
  out_of_range: 'combat.out_of_range',
  attacker_dead: 'combat.attackerDead',
  busy: 'combat.busy',
}

const ATTACK_REJECTION_MESSAGES: Record<string, MessageKey> = {
  invalid_target: 'combat.invalid_target',
  out_of_range: 'combat.out_of_range',
  attacker_dead: 'combat.attackerDead',
  out_of_ammo: 'combat.outOfAmmo',
}

export function reportAttackRejected(reason: string) {
  const reasonKey = ATTACK_REJECTION_MESSAGES[reason]
  addCombatMessage({
    text: translate('combat.attackRejected', {
      reason: reasonKey ? translate(reasonKey) : reason,
    }),
    sender: 'local',
    name: translate('chat.you'),
    hit: false,
  })
}

/** A monster's blow on one player: the local damage readout, then the
 *  target's cry and flinch. `groan` false keeps a crowd hit to a few voices. */
function reactToMonsterBlow(
  playerId: number,
  hit: boolean,
  damage: number,
  currentHealth: number,
  delayMs: number,
  groan = true
) {
  const gameState = get(gameStore)
  const isCurrentPlayer = gameState.currentPlayer?.id === playerId
  const target = isCurrentPlayer
    ? gameState.currentPlayer
    : gameState.otherPlayers.get(playerId)
  if (isCurrentPlayer) {
    emitCurrentPlayerDamageInfo(playerId, damage, hit, currentHealth, delayMs)
  }
  if (!hit || damage <= 0 || !target) return
  if (currentHealth <= 0) {
    if (claimPlayerDeath(playerId)) playPlayerDeathSound(target.gender)
  } else {
    if (groan) playPlayerHurtSound(target.gender, delayMs)
    emitPlayerHit(playerId, isCurrentPlayer, delayMs)
  }
}

/** Crack the ground a boss's cast marked; it splits open at the strike. */
export function markMonsterSkillSpots(
  monsterId: string,
  skill: string,
  spots: Position[],
  radius: number
) {
  const marks = MONSTER_SKILL_DEFS[skill]?.marks
  const monster = monsterManager.monsters.get(monsterId)
  if (!marks || !monster) return
  const startedAt = Date.now()
  for (const position of spots) {
    playGroundEruption({
      position,
      floorLevel: monster.floorLevel ?? 0,
      radius,
      startedAt,
      impactMs: marks.impactMs,
      lingerMs: marks.lingerMs,
      sound: marks.sound,
      crystal: marks.crystal,
    })
  }
}

/** Mined ore floats up from this far over the heap's floor, in this color. */
const MINED_TEXT_HEIGHT = 1.2
const MINED_TEXT_COLOR = '#8fd3ff'

const remoteMiningSwings = new Map<number, ReturnType<typeof setInterval>>()

/** Swing until `MiningEnded`, or until the miner drops out of view and that
 *  message can no longer reach us. */
function startRemoteMining(playerId: number) {
  stopRemoteMining(playerId)
  const swing = () => {
    if (remotePlayerManager.players.has(playerId)) {
      remotePlayerManager.handleAttack(playerId)
      noteMiningSwing(playerId)
      playPropSound('pickaxe', MINING_SWING_IMPACT_MS)
      return
    }
    stopRemoteMining(playerId)
    setMining(playerId, false)
  }
  swing()
  remoteMiningSwings.set(playerId, setInterval(swing, MINING_SWING_MS))
}

function stopRemoteMining(playerId: number) {
  clearInterval(remoteMiningSwings.get(playerId))
  remoteMiningSwings.delete(playerId)
}

/** Healing Prayer seen nearby; the HP itself arrives in `PlayerHealthUpdate`. */
function handleHealingPrayed(
  casterId: number,
  targetId: number | null,
  monsterId: string | null,
  amount: number
) {
  queuePrayerPose(casterId)
  const state = get(gameStore)
  const selfId = state.currentPlayer?.id
  if (monsterId) {
    monsterManager.handleStruck(monsterId, casterId, amount)
    if (casterId === selfId)
      addCombatMessage({
        text: translate('combat.prayerSeared', { damage: amount }),
        sender: 'local',
        hit: true,
      })
    return
  }
  if (targetId === null) return
  // Your own +N comes from the `PlayerHealthUpdate` diff.
  const target = state.otherPlayers.get(targetId)
  if (target)
    updatePlayer(targetId, {
      lastRegenInfo: {
        damage: amount,
        hit: true,
        trigger: (target.lastRegenInfo?.trigger ?? 0) + 1,
      },
    })
  if (casterId !== selfId && targetId !== selfId) return
  let text = translate('combat.prayerHealedSelf', { amount })
  if (casterId !== targetId)
    text =
      casterId === selfId
        ? translate('combat.prayerHealed', {
            amount,
            name: actorName(targetId),
          })
        : translate('combat.prayerHealedYou', {
            amount,
            name: actorName(casterId),
          })
  addCombatMessage({ text, sender: 'local' })
}

// A crowd hit at once groans as a few voices, not dozens.
const SKILL_HURT_SOUNDS = 3

/** One strike on many players, with a single combat line instead of one per
 *  victim. Their HP comes in each victim's `PlayerHealthUpdate`. */
function handleMonsterSkillStruck(
  victims: { player_id: number; damage: number; current_health: number }[],
  burn: boolean
) {
  const selfId = get(gameStore).currentPlayer?.id
  const own = victims.find((v) => v.player_id === selfId)
  let groans = own ? 1 : 0
  for (const v of victims) {
    reactToMonsterBlow(
      v.player_id,
      true,
      v.damage,
      v.current_health,
      0,
      v === own || (!burn && groans++ < SKILL_HURT_SOUNDS)
    )
  }
  // Magma burns every second; only its own victim needs the line.
  if (burn && !own) return
  addCombatMessage({
    text: own
      ? translate('combat.skillStruckYou', {
          count: victims.length,
          damage: own.damage,
        })
      : translate('combat.skillStruck', { count: victims.length }),
    sender: 'system',
    name: translate('combat.monster'),
    hit: true,
  })
}

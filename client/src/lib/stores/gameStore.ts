import { manaState } from './manaStore'
import { tempHealth } from './playerHealthDisplay'
import type { LocalizedMessage } from '../i18n'
import {
  localTeleportActive,
  resetTeleportEffects,
} from './teleportEffectStore'
import { resetGroundEruptions } from './groundEruptionStore'
import { playerHealthDisplay } from './playerHealthDisplay'
import { derived, get, writable } from 'svelte/store'
import { WATCHER_SELF_ID, watchedPlayerId } from './watchStore'
import { SvelteMap } from 'svelte/reactivity'
import type { Vector3 } from 'three'
import type {
  VisibleEquipment,
  CharacterClass,
  CharacterAppearance,
  Gender,
  MountKind,
  Pet,
} from '../network/networkTypes'
import type { HoverTarget } from '../managers/inputHandler'
import { resetInventoryStore } from './inventoryStore'
import { resetLandClaimPreview } from './landClaimStore'
import { resetSkillsStore } from './skillsStore'
import { resetDaggerSkill } from './daggerSkillStore'
import { resetPotionCooldown } from './potionCooldownStore'
import { resetPartyStores } from './partyStore'
import { resetFriendStores } from './friendStore'
import { resetFamilyStores } from './familyStore'
import { clearArrows } from './arrowStore'
import { resetFishingStore } from './fishingStore'
import { resetDiscoveredDungeons } from './dungeonStore'
import { resetHungerStore } from './hungerStore'
import { resetXpRecoveryStore } from './xpRecoveryStore'
import { resetDebuffStore } from './debuffStore'
import { resetAbilities } from './abilityStore'
import { resetInspection } from './inspectionStore'
import { clearSkillFailure, showSkillFailure } from './skillFailureStore'
import { clearAnnouncements, clearOperatorNotices } from './announcementStore'
import { resetHousingStore } from './housingStore'
import { resetInstrumentStore } from './instrumentStore'
import { stopAllInstrumentAudio } from '../managers/instrumentAudio'
import { groundItemManager } from '../managers/groundItemManager'
import { campfireManager } from '../managers/campfireManager'
import { openStall } from './stallStore'
import { stallManager } from '../managers/stallManager'
import { refreshBardZone } from '../managers/bardZone'

export interface PlayerDamageInfo {
  critical?: boolean
  effective?: boolean
  damage: number
  hit: boolean
  trigger: number
}

export interface PlayerGoldInfo {
  amount: number
  trigger: number
}

interface PlayerBase {
  id: number
  name: string
  level: number
  totalXp?: number
  /** Other players: 1 while alive and `maxHealth` 0, unless you wear a
   *  stethoscope. */
  health: number
  maxHealth: number
  characterClass: CharacterClass
  appearance?: CharacterAppearance
  gender: Gender
  mount?: MountKind | null
  pet?: Pet | null
  /** Where the pet last fetched loot; `seq` retriggers the dash. */
  petFetch?: { x: number; z: number; seq: number; treat?: number }
  radianceOn?: boolean
  raging?: boolean
  /** Soaked, so nearby clients draw wet footprints (doc/DEBUFF.md). */
  wet?: boolean
  /** Turned to stone: can't act, takes no damage (doc/DEBUFF.md). */
  petrified?: boolean
  /** Shown title id (doc/TITLES.md). */
  title?: string | null
  /** Family name drawn after the name (doc/FAMILY_SYSTEM.md). */
  family?: string | null
  rank?: string | null
  lastDamageInfo?: PlayerDamageInfo
  lastRegenInfo?: PlayerDamageInfo
  lastGoldInfo?: PlayerGoldInfo
}

export interface LocalPlayer extends PlayerBase {
  position: Vector3
  rotation: number
  /** Bumped on each blow that lands, to fire the flinch reaction. Remotes
   *  keep theirs in remotePlayerManager.hitCounters. */
  hitCounter?: number
}

export interface RemotePlayer extends PlayerBase {
  /** What others see worn, as broadcast. */
  gear: VisibleEquipment
  floorLevel: number
  isOfficialNpc: boolean
}

export interface ChatBubble {
  playerId: number
  message: string
  timestamp: number
  duration: number
  shout: boolean
}

export type ChatSender =
  | 'local'
  | 'remote'
  | 'system'
  | 'whisper'
  | 'party'
  | 'family'
  | 'shout'

export interface ChatEntry {
  text: string
  sender: ChatSender
  name?: string
  family?: string | null
  hit?: boolean
  whisperDirection?: 'incoming' | 'outgoing'
  localization?: LocalizedMessage | null
  autoTranslate?: boolean
}

/** ChatEntry as stored: `id` is a stable key so the transcript's `{#each}`
 *  moves rows instead of rewriting every one when the buffer shifts. */
export interface StoredChatEntry extends ChatEntry {
  id: number
}

export interface GameState {
  isConnected: boolean
  currentPlayer: LocalPlayer | null
  otherPlayers: Map<number, RemotePlayer>
  chatMessages: StoredChatEntry[]
  combatMessages: StoredChatEntry[]
  chatBubbles: Map<number, ChatBubble> // playerId -> ChatBubble
}

const initialGameState: GameState = {
  isConnected: false,
  currentPlayer: null,
  otherPlayers: new SvelteMap(),
  chatMessages: [],
  combatMessages: [],
  chatBubbles: new Map(),
}

export const gameStore = writable<GameState>(initialGameState)
gameStore.subscribe((state) => playerHealthDisplay.sync(state.currentPlayer))

export function currentPlayerPosition() {
  return get(gameStore).currentPlayer?.position
}

/** What the cursor is over (texted object, ground item or monster), or null.
 *  Single source of truth: each hover overlay reads the variant it renders,
 *  so no two can be showing at once. */
export const hoverTarget = writable<HoverTarget | null>(null)

/** Placed object (e.g. signpost) under the cursor. Drives the speech bubble. */
export const hoveredSignpost = derived(hoverTarget, (target) =>
  target?.kind === 'text' ? target : null
)

/** Drop a 'name' hover: its target is a positional snapshot, so when the
 *  entity vanishes under a resting cursor (picked-up tip hat, closed stall)
 *  the label and ring would freeze in place until the next pointermove. */
export function clearNameHover() {
  if (get(hoverTarget)?.kind === 'name') hoverTarget.set(null)
}

/** Interactable prop under the cursor (tip hat, stall, chest). Drives the
 *  name label and target ring. */
export const hoveredNameLabel = derived(hoverTarget, (target) =>
  target?.kind === 'name' ? target : null
)

/** Ground item under the cursor. Every ground item subscribes, so this is
 *  derived to a plain id — a number the store dedupes, rather than an object
 *  that would wake all of them on any hover change. */
export const hoveredGroundItemId = derived(hoverTarget, (target) =>
  target?.kind === 'groundItem' ? target.instanceId : null
)

/** True while Alt is held to reveal all nearby ground item names. */
export const showAllGroundItemLabels = writable(false)

/** Monster under the cursor, as a deduped plain id for the same reason. */
export const hoveredMonsterId = derived(hoverTarget, (target) =>
  target?.kind === 'monster' ? target.monsterId : null
)

/** Remote player (NPC or not) under the cursor, deduped like the above. */
export const hoveredPlayerId = derived(hoverTarget, (target) =>
  target?.kind === 'player' ? target.playerId : null
)

/** Set from JoinSuccess; unlocks debug/cheat UI (server re-validates). */
export const isAdminUser = writable(false)

/** Hidden from others by the invisibility cloak; drawn see-through locally. */
export const localInvisible = writable(false)

/** The local player is stone (doc/DEBUFF.md `petrifies`). */
export const localPetrified = derived(
  gameStore,
  (state) => state.currentPlayer?.petrified ?? false
)

/** Mid-teleport or stone: the server holds the local player in place. */
export const localHeldInPlace = derived(
  [localTeleportActive, localPetrified],
  ([teleporting, petrified]) => teleporting || petrified
)

/** Set from ServerNotice; cleared when the socket reopens. Kept out of
 *  `gameStore` so the HUD banner doesn't resubscribe on every game update. */
export const serverNotice = writable<string | null>(null)

const hasCurrentPlayer = derived(
  gameStore,
  (game) => game.currentPlayer !== null
)

export const visibleMana = derived(
  [manaState, hasCurrentPlayer],
  ([mana, visible]) => (visible ? mana : null)
)

export const resetGameStore = () => {
  resetTeleportEffects()
  resetGroundEruptions()
  manaState.set(null)
  tempHealth.set(0)
  resetDaggerSkill()
  resetPotionCooldown()
  resetLandClaimPreview()
  gameStore.set({
    ...initialGameState,
    otherPlayers: new SvelteMap(),
    chatBubbles: new Map(),
  })
  refreshBardZone(new Map())
  isAdminUser.set(false)
  resetInventoryStore()
  resetSkillsStore()
  resetFishingStore()
  clearArrows()
  resetPartyStores()
  resetFriendStores()
  resetFamilyStores()
  resetDiscoveredDungeons()
  resetHungerStore()
  resetXpRecoveryStore()
  resetDebuffStore()
  resetAbilities()
  resetInspection()
  clearSkillFailure()
  clearAnnouncements()
  clearOperatorNotices()
  resetHousingStore()
  resetInstrumentStore()
  stopAllInstrumentAudio()
  groundItemManager.reset()
  campfireManager.reset()
  stallManager.reset()
  openStall.set(null)
}

const MAX_MESSAGES = 100

let cachedWatchedPlayerId: number | null = null
watchedPlayerId.subscribe((id) => {
  cachedWatchedPlayerId = id
})

export const updatePlayer = (
  playerId: number,
  playerData: Partial<LocalPlayer> | Partial<RemotePlayer>
) => {
  gameStore.update((state) => {
    if (state.currentPlayer && state.currentPlayer.id === playerId) {
      return {
        ...state,
        currentPlayer: { ...state.currentPlayer, ...playerData },
      }
    } else {
      const existingPlayer = state.otherPlayers.get(playerId)
      if (existingPlayer) {
        state.otherPlayers.set(playerId, { ...existingPlayer, ...playerData })
      }
      if (
        state.currentPlayer?.id === WATCHER_SELF_ID &&
        playerId === cachedWatchedPlayerId
      ) {
        const { health, maxHealth, level, appearance } = playerData
        if ((health ?? maxHealth ?? level ?? appearance) !== undefined) {
          const next = { ...state.currentPlayer }
          if (health !== undefined) next.health = health
          if (maxHealth !== undefined) next.maxHealth = maxHealth
          if (level !== undefined) next.level = level
          if (appearance !== undefined) next.appearance = appearance
          state.currentPlayer = next
        }
      }
    }
    return state
  })
}

let nextMessageId = 0

const addMessageTo = (
  field: 'chatMessages' | 'combatMessages',
  entry: ChatEntry
) => {
  gameStore.update((state) => {
    const newMessages = [...state[field], { ...entry, id: nextMessageId++ }]
    return {
      ...state,
      [field]:
        newMessages.length > MAX_MESSAGES
          ? newMessages.slice(-MAX_MESSAGES)
          : newMessages,
    }
  })
}

export const isFocalPlayer = (
  playerId: number,
  state: GameState = get(gameStore)
) => state.currentPlayer?.id === playerId || playerId === cachedWatchedPlayerId

export const addChatMessage = (entry: ChatEntry) =>
  addMessageTo('chatMessages', entry)

export const addCombatMessage = (entry: ChatEntry) =>
  addMessageTo('combatMessages', entry)

export function reportSkillFailure(
  text: string,
  channel: 'chat' | 'combat' = 'chat'
) {
  if (channel === 'combat') addCombatMessage({ text, sender: 'local' })
  else addChatMessage({ text, sender: 'system' })
  showSkillFailure(text)
}

const MIN_BUBBLE_DURATION = 5000
const MAX_BUBBLE_DURATION = 10000

export const addChatBubble = (
  playerId: number,
  message: string,
  { holdMs, shout = false }: { holdMs?: number; shout?: boolean } = {}
) => {
  gameStore.update((state) => {
    const newChatBubbles = new Map(state.chatBubbles)
    const duration =
      holdMs ??
      Math.min(
        MAX_BUBBLE_DURATION,
        Math.max(MIN_BUBBLE_DURATION, MIN_BUBBLE_DURATION + message.length * 50)
      )
    newChatBubbles.set(playerId, {
      playerId,
      message,
      timestamp: Date.now(),
      duration,
      shout,
    })
    return { ...state, chatBubbles: newChatBubbles }
  })
}

export const removeChatBubble = (playerId: number) => {
  gameStore.update((state) => {
    const newChatBubbles = new Map(state.chatBubbles)
    newChatBubbles.delete(playerId)
    return { ...state, chatBubbles: newChatBubbles }
  })
}

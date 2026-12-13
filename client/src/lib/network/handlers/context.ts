import { translate } from '../../i18n'
import { get } from 'svelte/store'
import {
  gameStore,
  addChatMessage,
  addCombatMessage,
  type GameState,
  type LocalPlayer,
  type RemotePlayer,
} from '../../stores/gameStore'
import { Vector3 } from 'three'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import { objectManager } from '../../managers/objectManager'
import { removeBobber } from '../../stores/fishingStore'
import { currentDungeonDepth } from '../../stores/dungeonStore'
import { playerVisualFloorLevel } from '../../stores/housingStore'
import { refreshBardZone } from '../../managers/bardZone'
import { isEmoteAnim } from '../../stores/emoteStore'
import { clearDanceBeat } from '../../stores/danceBeatStore'
import type { NetworkEvent } from '../networkEvents'
import type {
  AccountCharacter,
  AuthSuccessPayload,
  CharacterRollResult,
  MovePath,
  MoveProgress,
  PlayerCharge,
  PlayerInteraction,
  Position,
  ServerPlayer,
} from '../networkTypes'

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type ServerMessageHandler = (data: any, ctx: HandlerContext) => void

export type HandlerMap = Record<string, ServerMessageHandler>

export type HandlerContext = {
  events: MessageEvents
  disconnect: () => void
  dispatch: (raw: unknown) => void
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

let currentGameState: GameState | undefined
let gameStateSubscribed = false

export function getGameState(): GameState {
  if (!gameStateSubscribed) {
    gameStateSubscribed = true
    gameStore.subscribe((state) => {
      currentGameState = state
    })
  }
  return currentGameState!
}

export function aliasHandlers(
  names: string[],
  handler: ServerMessageHandler
): HandlerMap {
  return Object.fromEntries(names.map((name) => [name, handler]))
}

export function addSystemMessage(
  text: string,
  extra?: Omit<Parameters<typeof addChatMessage>[0], 'text' | 'sender'>
) {
  addChatMessage({ text, sender: 'system', ...extra })
}

export function addLocalCombatMessage(text: string) {
  addCombatMessage({ text, sender: 'local' })
}

const DEATH_CRY_WINDOW_MS = 2000
const deathCriedAt = new Map<number, number>()

export function claimPlayerDeath(playerId: number) {
  const now = performance.now()
  for (const [id, at] of deathCriedAt) {
    if (now - at >= DEATH_CRY_WINDOW_MS) deathCriedAt.delete(id)
  }
  if (deathCriedAt.has(playerId)) return false
  deathCriedAt.set(playerId, now)
  return true
}

export function toLocalPlayer(sp: ServerPlayer): LocalPlayer {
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

export function toRemotePlayer(sp: ServerPlayer): RemotePlayer {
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
    pet: sp.pet ?? null,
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

export const remoteObjectInteractions = new Map<
  number,
  { objectType: string; objectId: number | null | undefined }
>()

export function resetRemotePlayers() {
  remoteObjectInteractions.clear()
  remotePlayerManager.reset()
}

export async function applyObjectInteraction(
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

export function logSpokenLine(playerId: number, text: string) {
  const state = getGameState()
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

export function attachRemotePlayer(state: GameState, sp: ServerPlayer) {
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
}

export function addRemotePlayerToState(state: GameState, sp: ServerPlayer) {
  clearDanceBeat(sp.id)
  attachRemotePlayer(state, sp)
  refreshBardZone(state.otherPlayers)
}

export function removeRemotePlayerFromState(
  state: GameState,
  playerId: number
) {
  remoteObjectInteractions.delete(playerId)
  remotePlayerManager.removePlayer(playerId)
  state.otherPlayers.delete(playerId)
  refreshBardZone(state.otherPlayers)
  removeBobber(playerId)
  clearDanceBeat(playerId)
}

export function isSelfPlayer(playerId: number): boolean {
  return getGameState().currentPlayer?.id === playerId
}

export function localFloorLevel(): number {
  const depth = get(currentDungeonDepth)
  return depth >= 1 ? -depth : get(playerVisualFloorLevel)
}

export function actorName(playerId: number): string {
  const state = getGameState()
  if (state.currentPlayer?.id === playerId) {
    return translate('chat.you')
  }
  return state.otherPlayers.get(playerId)?.name ?? translate('chat.someone')
}

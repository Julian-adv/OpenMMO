import type { PawnSort } from '../stores/pawnshopStore'
import type { RespawnPlace, ShelterAccess } from '../stores/respawnStore'
import type { AbilityId } from '../data/abilities'
import { setLocalFishingAction } from '../stores/fishingStore'
import type {
  BagLineItem,
  FishingAction,
  Position,
  MoveGoal,
  MoveDirection,
  MovePath,
  MoveProgress,
  PlayerCharge,
  PlayerInteraction,
  StallBuyLine,
  TradeLineItem,
} from './networkTypes'
import { hmrSingleton } from '../utils/hmr'
import {
  gameStore,
  localHeldInPlace,
  resetGameStore,
  serverNotice,
} from '../stores/gameStore'
import { get } from 'svelte/store'
import { expectBundle, clearBundle } from '../stores/bundleStore'
import { inventoryStore } from '../stores/inventoryStore'
import { controlsTeleport, getItemDef, isHealingPotion } from '../data/itemDefs'
import {
  bookmarks,
  openBookmarks,
  resetBookmarks,
} from '../stores/bookmarkStore'
import { closeSeasonalEvents } from '../stores/seasonalEventStore'
import type { SeasonSchedule } from '../utils/seasonDates'
import { claimPotionCooldown } from '../stores/potionCooldownStore'
import { sceneFloorLevel } from '../stores/dungeonStore'
import {
  beginLocalTeleport,
  localTeleportActive,
  resetTeleportEffects,
} from '../stores/teleportEffectStore'
import {
  partyRoster,
  resetPartyStores,
  summonPicker,
} from '../stores/partyStore'
import { resetFriendStores } from '../stores/friendStore'
import { resetFamilyStores } from '../stores/familyStore'
import { resetEstateDefense } from '../stores/estateDefenseStore'
import { resetTrophyRequests } from '../stores/estateTrophyStore'
import { resetPlayerTrade } from '../stores/playerTradeStore'
import { resetLandClaimPreview, type LandClaim } from '../stores/landClaimStore'
import { resetFences } from '../stores/fenceStore'
import { resetHousePlacement } from '../stores/housePlacementStore'
import { resetEstateStorage } from '../stores/estateStorageStore'
import type { MailboxRef } from '../stores/mailStore'
import type { NoticeBoardRef } from '../stores/noticeBoardStore'
import type { FamilyMergeTerms } from '../stores/familyStore'
import type { FenceEdge } from '../terrain/fenceEdges'
import type { LandscapingTool } from '../terrain/landscaping'
import { remotePlayerManager } from '../managers/remotePlayerManager'
import { monsterManager } from '../managers/monsterManager'
import {
  getApiAuthToken,
  getDefaultServerUrl,
  setApiAuthToken,
} from '../utils/networkUtils'
import { clearServerGameTime } from '../stores/timeStore'
import { clearWeather } from '../stores/weatherStore'
import { markShopRequested, shopSession } from '../stores/tradeStore'
import initWasm, {
  serialize_client_message,
  deserialize_server_message,
  protocol_version,
  stamp_layout_version,
  close_code_protocol_mismatch,
  close_code_client_desync,
} from '../wasm/onlinerpg_shared'
import { createEvent } from './networkEvents'
import { handleServerMessage, resetTerrainDownloads } from './messageHandlers'
import { worldView } from './worldView'
import { clearWatchMarker, setWatchMode, watchMode } from '../stores/watchStore'
import type {
  AccountCharacter,
  AuthSuccessPayload,
  CharacterClass,
  CharacterAppearance,
  CharacterRollResult,
  ClientMessage,
  EquipSlot,
  Gender,
  RollCharacterStatsResult,
} from './networkTypes'
import type { ClientEnvReport } from '../utils/clientEnvReport'
import type { InstrumentNoteEvent } from '../managers/instrumentInput'

export type {
  AccountCharacter,
  CharacterAttributes,
  CharacterClass,
  CharacterAppearance,
  CharacterRollResult,
  Gender,
  RollCharacterStatsResult,
} from './networkTypes'

// wasm-bindgen copies the serialized bytes into a fresh, exactly-sized
// Uint8Array backed by a plain (non-shared) ArrayBuffer; its generated .d.ts
// just types it as Uint8Array<ArrayBufferLike>, which newer lib.dom versions
// reject for WebSocket.send. Narrow the type once at the wasm boundary.
function serializeClientMessage(msg: ClientMessage): Uint8Array<ArrayBuffer> {
  return serialize_client_message(msg) as Uint8Array<ArrayBuffer>
}

/// Reconnect pacing: exponential with full jitter under a hard ceiling, so a
/// server restart doesn't bring every client back as one synchronized wave.
const RECONNECT_BASE_DELAY_MS = 1000
const RECONNECT_MAX_DELAY_MS = 30_000
const MAX_RECONNECT_ATTEMPTS = 10

/// Cached from wasm once it loads. `onclose` also fires before that (a failed
/// TCP connect closes with 1006), so it stays null until then — and a refusal
/// can only reach a client that already sent a wasm-serialized message.
let protocolMismatchCloseCode: number | null = null
let clientDesyncCloseCode: number | null = null

/** Survives the reload it triggers, so a cache still serving the stale bundle
 *  shows the notice instead of reloading forever. */
const STALE_RELOAD_FLAG = 'openmmo:stale-build-reloaded'

/** Long enough to read why the page is reloading. */
const RELOAD_NOTICE_MS = 2500

/** Only a new bundle fixes a refused build, so fetch it for them — once per
 *  tab, since a stale cache would otherwise loop. */
function reloadOnceForStaleBuild() {
  if (typeof window === 'undefined') return
  try {
    if (window.sessionStorage.getItem(STALE_RELOAD_FLAG)) return
    window.sessionStorage.setItem(STALE_RELOAD_FLAG, '1')
  } catch {
    // Storage disabled: skip the reload rather than loop.
    return
  }
  window.setTimeout(() => window.location.reload(), RELOAD_NOTICE_MS)
}

class NetworkManager {
  private socket: WebSocket | null = null
  private reconnectAttempts = 0
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null
  private lastServerUrl: string = ''
  private lastCharacterId: number | null = null
  private wasmReady = false
  /// Reset per socket: the handshake is per connection, not per session.
  private handshakeSent = false
  private authenticated = false
  private reconnectAuthCleanup: (() => void) | null = null
  /// Server refused this build at the handshake. Reconnecting cannot fix a
  /// stale bundle, so every path stops trying until the page is reloaded.
  private refusedPermanently = false
  /// Reset per socket, like `handshakeSent`: the reason belongs to the
  /// connection that was refused, not to the session.
  private lastAuthErrorMessage: string | null = null
  private lastKickReason: string | null = null

  // Events
  readonly respawnRequested = createEvent<() => void>()
  readonly playerRespawned = createEvent<(playerId: number) => void>()
  readonly authSuccess = createEvent<(payload: AuthSuccessPayload) => void>()
  readonly authError = createEvent<(message: string) => void>()
  readonly authStateChanged = createEvent<(authenticated: boolean) => void>()
  readonly joinSuccess = createEvent<() => void>()
  readonly watchWaiting = createEvent<() => void>()
  readonly watchTarget = createEvent<(character: AccountCharacter) => void>()
  readonly characterCreated =
    createEvent<(character: AccountCharacter) => void>()
  readonly characterStatsRolled =
    createEvent<(result: CharacterRollResult) => void>()
  readonly characterDeleted = createEvent<(characterId: number) => void>()
  readonly characterDeletionChanged =
    createEvent<
      (payload: { characterId: number; deletionDueAt: number | null }) => void
    >()
  readonly characterRenameRequired =
    createEvent<(characterId: number) => void>()
  readonly characterRenamed =
    createEvent<(payload: { characterId: number; name: string }) => void>()
  readonly characterError = createEvent<(message: string) => void>()
  readonly kicked = createEvent<(reason: string) => void>()
  readonly interactionRejected = createEvent<(reason: string) => void>()
  readonly miningEnded = createEvent<(swingLeftMs: number) => void>()
  readonly interactionChanged =
    createEvent<(interaction: PlayerInteraction) => void>()
  private moveRequestId = 0
  readonly movePath = createEvent<(path: MovePath) => void>()
  readonly moveProgress = createEvent<(progress: MoveProgress) => void>()
  readonly playerRelocated =
    createEvent<(position: Position, rotation: number) => void>()
  readonly playerCharged = createEvent<(charge: PlayerCharge) => void>()

  constructor() {
    // Reset backoff only after authentication succeeds.
    this.authSuccess.on(() => {
      this.lastAuthErrorMessage = null
      this.setAuthenticated(true)
      this.reconnectAttempts = 0
      this.lastKickReason = null
      // This build is current, so a later refusal deserves its own reload.
      try {
        window.sessionStorage.removeItem(STALE_RELOAD_FLAG)
      } catch {
        // Nothing to clear when storage is unavailable.
      }
    })
    this.authError.on((message) => {
      this.lastAuthErrorMessage = message
      this.setAuthenticated(false)
    })
    // The reason arrives as a message just before the close frame that says
    // what to do about it, so hold it for the handler that has the code.
    this.kicked.on((reason) => {
      this.lastKickReason = reason
    })
  }

  private get messageEvents() {
    return {
      authSuccess: this.authSuccess,
      authError: this.authError,
      joinSuccess: this.joinSuccess,
      watchWaiting: this.watchWaiting,
      watchTarget: this.watchTarget,
      characterCreated: this.characterCreated,
      characterStatsRolled: this.characterStatsRolled,
      characterDeleted: this.characterDeleted,
      characterDeletionChanged: this.characterDeletionChanged,
      characterRenameRequired: this.characterRenameRequired,
      characterRenamed: this.characterRenamed,
      characterError: this.characterError,
      kicked: this.kicked,
      playerRespawned: this.playerRespawned,
      interactionRejected: this.interactionRejected,
      miningEnded: this.miningEnded,
      interactionChanged: this.interactionChanged,
      movePath: this.movePath,
      moveProgress: this.moveProgress,
      playerRelocated: this.playerRelocated,
      playerCharged: this.playerCharged,
    }
  }

  async ensureWasm() {
    if (!this.wasmReady) {
      await initWasm()
      protocolMismatchCloseCode = close_code_protocol_mismatch()
      clientDesyncCloseCode = close_code_client_desync()
      this.wasmReady = true
    }
  }

  isAuthenticated(): boolean {
    return this.authenticated
  }

  private setAuthenticated(value: boolean) {
    if (this.authenticated === value) return
    this.authenticated = value
    this.authStateChanged.emit(value)
  }

  private clearReconnectAuth() {
    this.reconnectAuthCleanup?.()
    this.reconnectAuthCleanup = null
  }

  private beginReconnectAuth(socket: WebSocket, googleIdToken: string) {
    if (this.socket !== socket || socket.readyState !== WebSocket.OPEN) return
    if (this.authenticated || this.reconnectAuthCleanup) return

    const unsubSuccess = this.authSuccess.on(() => {
      this.clearReconnectAuth()
      if (this.lastCharacterId) {
        // The scene stayed mounted, so a rejoin has nothing to load.
        void this.requestEnterGame(this.lastCharacterId).then((result) => {
          if (result.ok) this.sendWorldReady()
        })
      }
    })
    // Prompt for sign-in when the cached token is no longer valid.
    const unsubError = this.authError.on((message) => {
      this.clearReconnectAuth()
      console.warn('Reconnect auth failed:', message)
      this.disconnect()
      this.kicked.emit('Your session expired. Please sign in again.')
    })
    this.reconnectAuthCleanup = () => {
      unsubSuccess()
      unsubError()
    }
    this.authenticateWithGoogle(googleIdToken)
  }

  connect(serverUrl?: string, reconnectToken?: string) {
    if (this.refusedPermanently) {
      console.warn('Not connecting: the server refused this client build')
      return
    }

    if (serverUrl) {
      this.lastServerUrl = serverUrl
    } else if (!this.lastServerUrl) {
      this.lastServerUrl = getDefaultServerUrl()
    }

    const targetUrl = this.lastServerUrl

    if (this.socket?.readyState === WebSocket.OPEN) {
      console.log('Already connected, skipping connection attempt')
      return
    }

    if (this.socket?.readyState === WebSocket.CONNECTING) {
      console.log('Connection in progress, skipping connection attempt')
      return
    }

    console.log('Attempting to connect to:', targetUrl)
    this.clearReconnectAuth()
    this.handshakeSent = false
    this.lastAuthErrorMessage = null
    this.setAuthenticated(false)
    const socket = new WebSocket(targetUrl)
    this.socket = socket
    socket.binaryType = 'arraybuffer'

    socket.onopen = () => {
      if (this.socket !== socket) return
      console.log('Connected to server')
      // Mandatory first message. Sending it here covers the idle case; the
      // send path calls ensureHandshake() too, so a first message that races
      // this callback still goes out second.
      void this.ensureWasm().then(() => {
        if (this.socket !== socket || socket.readyState !== WebSocket.OPEN)
          return
        this.ensureHandshake()
        if (reconnectToken) this.beginReconnectAuth(socket, reconnectToken)
      })
      gameStore.update((state) => ({ ...state, isConnected: true }))
      serverNotice.set(null)
      clearServerGameTime()
      if (this.reconnectTimer) {
        clearTimeout(this.reconnectTimer)
        this.reconnectTimer = null
      }
    }

    socket.onclose = (event) => {
      if (this.socket !== socket) return
      const closeError = this.lastAuthErrorMessage
      this.clearReconnectAuth()
      this.lastAuthErrorMessage = null
      this.setAuthenticated(false)
      clearWatchMarker()
      resetTeleportEffects()
      worldView.synchronized = false
      resetTerrainDownloads()
      resetFences()
      resetHousePlacement()
      resetEstateStorage()
      resetLandClaimPreview()
      console.log('Disconnected from server', event.code, event.reason)
      gameStore.update((state) => ({ ...state, isConnected: false }))

      // The refusal's own AuthError carries the full "how to fix it" hint;
      // the close frame only has room for a short reason.
      // Two ways the server says "a new build, not another attempt": refused
      // at the handshake, or ended mid-session once the sims disagreed.
      const desynced = event.code === clientDesyncCloseCode
      if (event.code === protocolMismatchCloseCode || desynced) {
        this.refusedPermanently = true
        if (this.reconnectTimer) {
          clearTimeout(this.reconnectTimer)
          this.reconnectTimer = null
        }
        serverNotice.set(
          (desynced ? this.lastKickReason : closeError) ??
            'This client is out of date. Please reload the page.'
        )
        reloadOnceForStaleBuild()
        return
      }

      if (event.code !== 1000) {
        this.handleReconnect()
      }
    }

    socket.onerror = (error) => {
      if (this.socket !== socket) return
      console.error('WebSocket error:', error)
      this.handleReconnect()
    }

    socket.onmessage = (event) => {
      if (this.socket !== socket) return
      try {
        const bytes = new Uint8Array(event.data as ArrayBuffer)
        const message = deserialize_server_message(bytes)
        handleServerMessage(
          message,
          this.messageEvents,
          () => this.disconnect(),
          () => this.sendMessage('ResyncWorld')
        )
        // Respond to time sync with heartbeat so the server knows we're alive
        if (
          message &&
          typeof message === 'object' &&
          'GameTimeSync' in message
        ) {
          this.sendMessage('Heartbeat')
        }
      } catch (error) {
        console.error('Error deserializing server message:', error)
      }
    }
  }

  /// Full jitter: half the capped delay plus a random half, so clients that
  /// dropped together don't come back together.
  private reconnectDelay(): number {
    const capped = Math.min(
      RECONNECT_MAX_DELAY_MS,
      RECONNECT_BASE_DELAY_MS * 2 ** (this.reconnectAttempts - 1)
    )
    return Math.round(capped / 2 + Math.random() * (capped / 2))
  }

  private handleReconnect() {
    if (this.refusedPermanently || this.reconnectTimer || !getApiAuthToken())
      return

    if (this.reconnectAttempts >= MAX_RECONNECT_ATTEMPTS) {
      serverNotice.set('Lost connection to the server. Please reload the page.')
      return
    }

    this.reconnectAttempts++
    const delay = this.reconnectDelay()
    console.log(
      `Reconnection attempt ${this.reconnectAttempts}/${MAX_RECONNECT_ATTEMPTS} in ${delay}ms`
    )
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null
      monsterManager.reset()
      remotePlayerManager.reset()
      // Disconnect leaves the party; an empty area may send no new snapshot.
      resetPartyStores()
      // Refresh the friend roster and presence after rejoining.
      resetFriendStores()
      resetFamilyStores()
      resetEstateDefense()
      resetTrophyRequests()
      resetBookmarks()
      closeSeasonalEvents()
      // Disconnect cancels any open trade.
      resetPlayerTrade()
      clearBundle()
      if (watchMode) {
        this.rewatch()
        return
      }
      const googleIdToken = getApiAuthToken()
      if (!googleIdToken) return

      this.connect(undefined, googleIdToken)
      if (this.socket?.readyState === WebSocket.OPEN) {
        const openSocket = this.socket
        void this.ensureWasm().then(() => {
          this.beginReconnectAuth(openSocket, googleIdToken)
        })
      }
    }, delay)
  }

  private sendMessage(msg: ClientMessage) {
    if (watchMode && !allowedWhileWatching(msg)) return
    if (this.socket?.readyState === WebSocket.OPEN && this.wasmReady) {
      this.ensureHandshake()
      const bytes = serializeClientMessage(msg)
      this.socket.send(bytes)
    }
  }

  private isConnected(): boolean {
    return this.socket?.readyState === WebSocket.OPEN && this.wasmReady
  }

  private sendAndSerialize(msg: ClientMessage): boolean {
    if (watchMode && !allowedWhileWatching(msg)) return false
    if (!this.isConnected()) return false
    this.ensureHandshake()
    const bytes = serializeClientMessage(msg)
    this.socket!.send(bytes)
    return true
  }

  private requestWithTimeout<T>(
    timeoutMs: number,
    timeoutMessage: string,
    setup: (
      settle: (result: T) => void,
      onCleanup: (unsub: () => void) => void
    ) => {
      send: () => boolean
      notSentResult: T
    }
  ): Promise<T> {
    return new Promise((resolve) => {
      let settled = false
      const cleanups: (() => void)[] = []

      const settle = (result: T) => {
        if (settled) return
        settled = true
        clearTimeout(timeout)
        cleanups.forEach((fn) => fn())
        resolve(result)
      }

      const onCleanup = (unsub: () => void) => cleanups.push(unsub)

      const timeout = setTimeout(
        () => settle({ ok: false, message: timeoutMessage } as T),
        timeoutMs
      )

      const { send, notSentResult } = setup(settle, onCleanup)

      const sent = send()
      if (!sent && !settled) {
        settle(notSentResult)
      }
    })
  }

  private waitForSocketOpen(timeoutMs: number): Promise<boolean> {
    if (this.socket?.readyState === WebSocket.OPEN) {
      return Promise.resolve(true)
    }

    return new Promise((resolve) => {
      const start = Date.now()
      const interval = setInterval(() => {
        const socket = this.socket
        if (socket?.readyState === WebSocket.OPEN) {
          clearInterval(interval)
          resolve(true)
          return
        }

        const isClosed =
          !socket ||
          socket.readyState === WebSocket.CLOSING ||
          socket.readyState === WebSocket.CLOSED
        if (isClosed || Date.now() - start >= timeoutMs) {
          clearInterval(interval)
          resolve(false)
        }
      }, 50)
    })
  }

  // --- Public send methods ---

  sendWorldReady() {
    this.sendMessage('WorldReady')
  }

  sendUseAbility(
    ability: AbilityId,
    monsterId: string | null = null,
    targetPlayerId: number | null = null
  ) {
    this.sendMessage({
      UseAbility: {
        ability,
        monster_id: monsterId,
        target_player_id: targetPlayerId,
      },
    })
  }

  startPlayerAttack(monsterId: string, requestId: number, daggerSkill = false) {
    this.sendMessage({
      StartPlayerAttack: {
        monster_id: monsterId,
        dagger_skill: daggerSkill,
        request_id: requestId,
      },
    })
  }

  stopPlayerAttack(requestId: number) {
    this.sendMessage({ StopPlayerAttack: { request_id: requestId } })
  }

  setPlayerAttackSkill(requestId: number, daggerSkill: boolean) {
    this.sendMessage({
      SetPlayerAttackSkill: {
        request_id: requestId,
        dagger_skill: daggerSkill,
      },
    })
  }

  requestRespawn(place: RespawnPlace = 'Town') {
    if (this.sendAndSerialize({ RequestRespawn: { place } })) {
      this.respawnRequested.emit()
    }
  }

  requestRespawnOptions() {
    this.sendMessage('RequestRespawnOptions')
  }

  sendSetShelterAccess(furnitureId: number, access: ShelterAccess) {
    this.sendMessage({
      SetShelterAccess: { furniture_id: furnitureId, access },
    })
  }

  nextMoveRequestId() {
    this.moveRequestId = (this.moveRequestId + 1) >>> 0
    return this.moveRequestId
  }

  sendMoveGoal(goal: MoveGoal, clientPosition: [number, number] | null) {
    if (get(localHeldInPlace)) return
    this.sendMessage({
      PlayerMoveGoal: { ...goal, client_position: clientPosition },
    })
  }

  sendMoveStop(requestId: number) {
    this.sendMessage({ PlayerMoveStop: { request_id: requestId } })
  }

  sendMoveDirection(input: MoveDirection) {
    if (get(localHeldInPlace)) return
    this.sendMessage({ PlayerMoveDirection: input })
  }

  sendPlayerFace(rotation: number) {
    if (get(localHeldInPlace)) return
    this.sendMessage({ PlayerFace: { rotation } })
  }

  sendDebugTeleport(position: Position) {
    this.sendMessage({ DebugTeleport: { position } })
  }

  sendOpenDungeonChest(entranceId: string) {
    this.sendMessage({ OpenDungeonChest: { entrance_id: entranceId } })
  }

  sendFishingCast(position: Position) {
    this.sendMessage({ FishingCast: { position } })
  }

  sendFishingRespond(action: FishingAction) {
    setLocalFishingAction(action)
    this.sendMessage({ FishingRespond: { action } })
  }

  sendFishingStop() {
    this.sendMessage('FishingStop')
  }

  sendStartInstrument() {
    this.sendMessage('StartInstrument')
  }

  /** Dance beside `targetId`, in step with them (`JoinDance`). */
  sendJoinDance(targetId: number) {
    this.sendMessage({ JoinDance: { target_id: targetId } })
  }

  sendInstrumentNotes(events: readonly InstrumentNoteEvent[]) {
    if (events.length === 0) return
    this.sendMessage({
      InstrumentNotes: {
        events: events.map((event) => ({
          note: event.note,
          offset_ms: event.offsetMs,
        })),
      },
    })
  }

  sendBreakDungeonProp(entranceId: string, depth: number, propId: number) {
    this.sendMessage({
      BreakDungeonProp: {
        entrance_id: entranceId,
        depth,
        prop_id: propId,
      },
    })
  }

  sendMineDungeonProp(entranceId: string, depth: number, propId: number) {
    this.sendMessage({
      MineDungeonProp: {
        entrance_id: entranceId,
        depth,
        prop_id: propId,
      },
    })
  }

  sendPushDungeonCart(entranceId: string, depth: number, propId: number) {
    this.sendMessage({
      PushDungeonCart: {
        entrance_id: entranceId,
        depth,
        prop_id: propId,
      },
    })
  }

  sendPullDungeonLift(entranceId: string, depth: number) {
    this.sendMessage({ PullDungeonLift: { entrance_id: entranceId, depth } })
  }

  sendUseDungeonCrystal(entranceId: string, depth: number) {
    this.sendMessage({ UseDungeonCrystal: { entrance_id: entranceId, depth } })
  }

  sendOpenDungeonProp(entranceId: string, depth: number, propId: number) {
    this.sendMessage({
      OpenDungeonProp: {
        entrance_id: entranceId,
        depth,
        prop_id: propId,
      },
    })
  }

  sendSetActiveTitle(title: string | null) {
    this.sendMessage({ SetActiveTitle: { title } })
  }

  /** Returns whether the report actually went out, so the caller only
   *  records a send that happened. */
  sendEnvReport(report: ClientEnvReport): boolean {
    return this.sendAndSerialize({ EnvReport: report })
  }

  sendInspectAltar(objectId: number) {
    this.sendMessage({ InspectAltar: { object_id: objectId } })
  }

  sendOfferAtAltar(objectId: number) {
    this.sendMessage({ OfferAtAltar: { object_id: objectId } })
  }

  sendOpenMailbox(mailbox: MailboxRef) {
    this.sendMessage({ OpenMailbox: { mailbox } })
  }

  sendReadMail(mailbox: MailboxRef, letterId: number) {
    this.sendMessage({ ReadMail: { mailbox, letter_id: letterId } })
  }

  sendMail(mailbox: MailboxRef, recipient: string, body: string) {
    this.sendMessage({ SendMail: { mailbox, recipient, body } })
  }

  sendDeleteMail(mailbox: MailboxRef, letterId: number) {
    this.sendMessage({ DeleteMail: { mailbox, letter_id: letterId } })
  }

  sendOpenNoticeBoard(board: NoticeBoardRef) {
    this.sendMessage({ OpenNoticeBoard: { board } })
  }

  sendReadNoticePost(board: NoticeBoardRef, postId: number) {
    this.sendMessage({ ReadNoticePost: { board, post_id: postId } })
  }

  sendWriteNoticePost(
    board: NoticeBoardRef,
    title: string,
    body: string,
    image: string | null,
    position: [number, number]
  ) {
    this.sendMessage({
      WriteNoticePost: { board, title, body, image, position },
    })
  }

  sendPeekNoticeBoard(board: NoticeBoardRef) {
    this.sendMessage({ PeekNoticeBoard: { board } })
  }

  sendRemoveNoticePost(board: NoticeBoardRef, postId: number) {
    this.sendMessage({ RemoveNoticePost: { board, post_id: postId } })
  }

  sendWriteNoticeComment(board: NoticeBoardRef, postId: number, body: string) {
    this.sendMessage({ WriteNoticeComment: { board, post_id: postId, body } })
  }

  sendInteractObject(objectType: string, objectId: number) {
    this.sendMessage({
      InteractObject: {
        object_type: objectType,
        object_id: objectId,
      },
    })
  }

  sendStopInteraction() {
    this.sendMessage('StopInteraction')
  }

  sendChatMessage(message: string) {
    this.sendMessage({ ChatMessage: { message } })
  }

  /** Open or shut a door by its `doorId.ts` id. */
  sendToggleDoor(door: string) {
    this.sendMessage({ ToggleDoor: { door } })
  }

  /** Draw from this pile from now on; `null` goes back to the strongest. */
  sendSelectAmmo(itemDefId: string | null) {
    this.sendMessage({ SelectAmmo: { item_def_id: itemDefId } })
  }

  sendEquipItem(instanceId: number) {
    if (!this.isNetworkableInstanceId(instanceId, 'equip')) return
    this.sendMessage({ EquipItem: { instance_id: instanceId } })
  }

  sendUnequipItem(slot: EquipSlot) {
    this.sendMessage({ UnequipItem: { slot } })
  }

  sendSetItemLocked(instanceId: number, locked: boolean) {
    if (!this.isNetworkableInstanceId(instanceId, 'lock')) return
    this.sendMessage({ SetItemLocked: { instance_id: instanceId, locked } })
  }

  sendDebugDropItem(itemDefId: string) {
    this.sendMessage({ DebugDropItem: { item_def_id: itemDefId } })
  }

  sendDebugSetTime(hour: number, minute: number) {
    this.sendMessage({ DebugSetTime: { hour, minute } })
  }

  sendDebugPreviewUi(name: string) {
    this.sendMessage({ DebugPreviewUi: { name } })
  }

  sendQuerySeasonalEvents() {
    this.sendMessage('QuerySeasonalEvents')
  }

  sendSetSeasonalEvent(event: string, schedule: SeasonSchedule) {
    this.sendMessage({ SetSeasonalEvent: { event, schedule } })
  }

  sendDebugResetDungeonProps(entranceId: string) {
    this.sendMessage({ DebugResetDungeonProps: { entrance_id: entranceId } })
  }

  // Item instance ids are assigned by the server, so invalid ids must never
  // be sent back over inventory-related messages.
  private isNetworkableInstanceId(
    instanceId: number,
    operation: string
  ): boolean {
    if (!Number.isSafeInteger(instanceId) || instanceId < 0) {
      console.warn(
        `Ignoring invalid ${operation} item instance id:`,
        instanceId
      )
      return false
    }
    return true
  }

  sendOpenBundle(bundle_id: number) {
    expectBundle(bundle_id)
    this.sendMessage({ OpenBundle: { bundle_id } })
  }

  sendCloseBundle(bundle_id: number) {
    clearBundle(bundle_id)
    this.sendMessage({ CloseBundle: { bundle_id } })
  }

  sendTakeFromBundle(
    bundle_id: number,
    version: number,
    items: BagLineItem[] | null
  ) {
    this.sendMessage({ TakeFromBundle: { bundle_id, version, items } })
  }

  sendDropItems(items: BagLineItem[]) {
    const valid = items.filter((i) =>
      this.isNetworkableInstanceId(i.instance_id, 'drop')
    )
    if (valid.length === 0) return
    this.sendMessage({ DropItems: { items: valid } })
  }

  /// Sent at the pickup clip's first frame so nearby players see the crouch
  /// from the top; `sendPickupItem` follows at the grab moment.
  sendPickupStarted() {
    this.sendMessage('PickupStarted')
  }

  sendPickupItem(instanceId: number) {
    if (!this.isNetworkableInstanceId(instanceId, 'pickup')) return
    this.sendMessage({ PickupItem: { instance_id: instanceId } })
  }

  sendPickupNearbyItems() {
    this.sendMessage('PickupNearbyItems')
  }

  sendUseItem(instanceId: number) {
    if (!this.isNetworkableInstanceId(instanceId, 'use')) return
    if (get(localHeldInPlace)) return
    const item = get(inventoryStore).bag.find(
      (entry) => entry.instance_id === instanceId
    )
    const def = item && getItemDef(item.item_def_id)
    const category = def?.category
    if (def && isHealingPotion(def)) {
      // A drink the server would refuse for health must not start the timer.
      const me = get(gameStore).currentPlayer
      const wounded = !!me && me.health > 0 && me.health < me.maxHealth
      if (wounded && !claimPotionCooldown()) return
    }
    if (def && category === 'teleport_scroll' && this.aimsTeleport(def.id)) {
      openBookmarks(instanceId)
      return
    }
    // With one other member the server calls them without a pick.
    const partySize = get(partyRoster)?.members.length ?? 0
    if (category === 'party_summon_scroll' && partySize > 2) {
      summonPicker.set(instanceId)
      return
    }
    if (
      category === 'teleport_scroll' ||
      category === 'return_scroll' ||
      category === 'estate_return_scroll'
    ) {
      this.sendTeleportScroll(instanceId)
      return
    }
    this.sendMessage({ UseItem: { instance_id: instanceId } })
  }

  /** Whether reading this teleport scroll offers the bookmark list first. */
  private aimsTeleport(scrollDefId: string) {
    if (get(bookmarks).length === 0) return false
    const worn = Object.values(get(inventoryStore).equipped)
    return (
      controlsTeleport(scrollDefId) ||
      worn.some((item) => !!item && controlsTeleport(item.item_def_id))
    )
  }

  /** Reads a teleport or return scroll with no destination chosen. */
  sendTeleportScroll(instanceId: number) {
    this.sendWithTeleportDeparture({ UseItem: { instance_id: instanceId } })
  }

  sendTeleportToBookmark(instanceId: number, bookmarkId: number) {
    this.sendWithTeleportDeparture({
      TeleportToBookmark: { instance_id: instanceId, bookmark_id: bookmarkId },
    })
  }

  /** Read a summoning scroll at one party member. */
  sendSummonPartyMember(instanceId: number, memberId: number) {
    this.sendMessage({
      SummonPartyMember: { instance_id: instanceId, member_id: memberId },
    })
  }

  sendSaveBookmark(name: string) {
    this.sendMessage({ SaveBookmark: { name } })
  }

  sendRenameBookmark(id: number, name: string) {
    this.sendMessage({ RenameBookmark: { id, name } })
  }

  sendDeleteBookmark(id: number) {
    this.sendMessage({ DeleteBookmark: { id } })
  }

  sendAskBlessing(npcPlayerId: number) {
    this.sendMessage({ AskBlessing: { npc_player_id: npcPlayerId } })
  }

  sendBlessScrolls(npcPlayerId: number, quantity: number) {
    this.sendMessage({
      BlessScrolls: { npc_player_id: npcPlayerId, quantity },
    })
  }

  private sendWithTeleportDeparture(message: ClientMessage) {
    if (get(localTeleportActive)) return
    const player = get(gameStore).currentPlayer
    if (!player || player.health <= 0 || !this.isConnected()) return
    const position = {
      x: player.position.x,
      y: player.position.y,
      z: player.position.z,
    }
    const floorLevel = get(sceneFloorLevel)
    this.sendMoveStop(this.nextMoveRequestId())
    beginLocalTeleport({ playerId: player.id, position, floorLevel }, () =>
      this.sendAndSerialize(message)
    )
  }

  sendPlaceHouse(instanceId: number, origin: Position, quarterTurns: number) {
    if (!this.isNetworkableInstanceId(instanceId, 'place house')) return
    this.sendMessage({
      PlaceHouse: {
        instance_id: instanceId,
        origin,
        quarter_turns: quarterTurns,
      },
    })
  }

  sendRemoveHouse(houseId: string) {
    this.sendMessage({ RemoveHouse: { house_id: houseId } })
  }

  sendLandClaim(claim: LandClaim) {
    const { instance_id, tile_x, tile_z, quadrant } = claim
    this.sendMessage({
      UseLandDocument: { instance_id, tile_x, tile_z, quadrant },
    })
  }

  sendEditFence(edge: FenceEdge, place: boolean) {
    this.sendMessage({ EditFence: { edge, place } })
  }

  sendStartLandscapingMode(tool: LandscapingTool) {
    this.sendMessage({ StartLandscapingMode: { tool } })
  }

  sendEditLandscape(
    stroke: import('../terrain/landscaping').LandscapingStroke
  ) {
    this.sendMessage({ EditLandscape: { stroke } })
  }

  sendPlaceEstateChest(
    instanceId: number,
    position: Position,
    rotationDeg: number,
    floorLevel: number
  ) {
    this.sendMessage({
      PlaceEstateChest: {
        instance_id: instanceId,
        position,
        rotation_deg: rotationDeg,
        floor_level: floorLevel,
      },
    })
  }

  sendOpenEstateChest(chestId: number) {
    this.sendMessage({ OpenEstateChest: { chest_id: chestId } })
  }

  sendStartEstateFurnitureMove(furnitureId: number) {
    this.sendMessage({
      StartEstateFurnitureMove: { furniture_id: furnitureId },
    })
  }

  sendMoveEstateFurniture(
    furnitureId: number,
    expectedRevision: number,
    position: Position,
    rotationDeg: number,
    floorLevel: number
  ) {
    this.sendMessage({
      MoveEstateFurniture: {
        furniture_id: furnitureId,
        expected_revision: expectedRevision,
        position,
        rotation_deg: rotationDeg,
        floor_level: floorLevel,
      },
    })
  }

  sendSelectFurnitureDisplay(displayId: number) {
    this.sendMessage({ SelectFurnitureDisplay: { display_id: displayId } })
  }

  sendCheckoutFurniture(
    items: { display_id: number; quantity: number }[],
    expectedGold: number,
    expectedTotal: number
  ) {
    this.sendMessage({
      CheckoutFurniture: {
        items,
        expected_gold: expectedGold,
        expected_total: expectedTotal,
      },
    })
  }

  sendSetEstateFurnitureText(furnitureId: number, text: string) {
    this.sendMessage({
      SetEstateFurnitureText: { furniture_id: furnitureId, text },
    })
  }

  sendTransferEstateItems(
    chestId: number,
    deposits: BagLineItem[],
    withdrawals: BagLineItem[],
    revision: number
  ) {
    const validDeposits = deposits.filter((item) =>
      this.isNetworkableInstanceId(item.instance_id, 'store')
    )
    const validWithdrawals = withdrawals.filter((item) =>
      this.isNetworkableInstanceId(item.instance_id, 'take')
    )
    if (validDeposits.length === 0 && validWithdrawals.length === 0) return
    this.sendMessage({
      TransferEstateItems: {
        chest_id: chestId,
        deposits: validDeposits,
        withdrawals: validWithdrawals,
        expected_revision: revision,
      },
    })
  }

  sendRecoverEstateChest(chestId: number) {
    this.sendMessage({ RecoverEstateChest: { chest_id: chestId } })
  }

  sendViewEstateTrophy(itemId: number) {
    this.sendMessage({ ViewEstateTrophy: { item_id: itemId } })
  }

  sendImpoundQuery(npcPlayerId: number) {
    this.sendMessage({ ImpoundQuery: { npc_player_id: npcPlayerId } })
  }

  sendImpoundReclaim(npcPlayerId: number) {
    this.sendMessage({ ImpoundReclaim: { npc_player_id: npcPlayerId } })
  }

  sendOrderInnMeal(npcPlayerId: number, itemDefId: string) {
    this.sendMessage({
      OrderInnMeal: { npc_player_id: npcPlayerId, item_def_id: itemDefId },
    })
  }

  sendViewInnBill(npcPlayerId: number) {
    this.sendMessage({ ViewInnBill: { npc_player_id: npcPlayerId } })
  }

  sendPayInnBill(npcPlayerId: number) {
    this.sendMessage({ PayInnBill: { npc_player_id: npcPlayerId } })
  }

  sendMaidDeskVisit(npcPlayerId: number) {
    this.sendMessage({ MaidDeskVisit: { npc_player_id: npcPlayerId } })
  }

  sendMaidApply(npcPlayerId: number, intro: string) {
    this.sendMessage({ MaidApply: { npc_player_id: npcPlayerId, intro } })
  }

  sendMaidWithdraw() {
    this.sendMessage('MaidWithdraw')
  }

  sendMaidOffer(
    npcPlayerId: number,
    maidCharacterId: number,
    shift: 'Day' | 'Night',
    days: number
  ) {
    this.sendMessage({
      MaidOffer: {
        npc_player_id: npcPlayerId,
        maid_character_id: maidCharacterId,
        shift,
        days,
      },
    })
  }

  sendMaidOfferRespond(npcPlayerId: number, offerId: number, accept: boolean) {
    this.sendMessage({
      MaidOfferRespond: {
        npc_player_id: npcPlayerId,
        offer_id: offerId,
        accept,
      },
    })
  }

  sendMaidEndContract(contractId: number) {
    this.sendMessage({ MaidEndContract: { contract_id: contractId } })
  }

  sendMercenaryDeskVisit(npcPlayerId: number) {
    this.sendMessage({ MercenaryDeskVisit: { npc_player_id: npcPlayerId } })
  }

  sendMercenaryApply(npcPlayerId: number, hourlyRate: number, intro: string) {
    this.sendMessage({
      MercenaryApply: {
        npc_player_id: npcPlayerId,
        hourly_rate: hourlyRate,
        intro,
      },
    })
  }

  sendMercenaryWithdraw() {
    this.sendMessage('MercenaryWithdraw')
  }

  sendMercenaryOffer(npcPlayerId: number, mercenaryCharacterId: number) {
    this.sendMessage({
      MercenaryOffer: {
        npc_player_id: npcPlayerId,
        mercenary_character_id: mercenaryCharacterId,
      },
    })
  }

  sendMercenaryOfferRespond(offerId: number, accept: boolean) {
    this.sendMessage({
      MercenaryOfferRespond: { offer_id: offerId, accept },
    })
  }

  sendMercenaryEndContract(contractId: number) {
    this.sendMessage({ MercenaryEndContract: { contract_id: contractId } })
  }

  sendMercenarySetStance(
    contractId: number,
    stance: 'guard' | 'aggressive' | 'follow'
  ) {
    this.sendMessage({
      MercenarySetStance: { contract_id: contractId, stance },
    })
  }

  sendTakeMaidSoup(furnitureId: number) {
    this.sendMessage({ TakeMaidSoup: { furniture_id: furnitureId } })
  }

  sendUniformWardrobeOpen(wardrobeId: number) {
    this.sendMessage({ UniformWardrobeOpen: { wardrobe_id: wardrobeId } })
  }

  sendUniformWardrobeMove(
    wardrobeId: number,
    itemId: number,
    take: boolean,
    equip: boolean
  ) {
    this.sendMessage({
      UniformWardrobeMove: {
        wardrobe_id: wardrobeId,
        item_id: itemId,
        take,
        equip,
      },
    })
  }

  sendServeMeal(seatObjectId: number, itemDefId: string) {
    this.sendMessage({
      ServeMeal: { seat_object_id: seatObjectId, item_def_id: itemDefId },
    })
  }

  sendWatchShiftVisit(npcPlayerId: number) {
    this.sendMessage({ WatchShiftVisit: { npc_player_id: npcPlayerId } })
  }

  sendWatchShiftAccept(npcPlayerId: number, sergeant: string) {
    this.sendMessage({
      WatchShiftAccept: { npc_player_id: npcPlayerId, sergeant },
    })
  }

  sendWatchRackOpen(objectId: number) {
    this.sendMessage({ WatchRackOpen: { object_id: objectId } })
  }

  sendWatchRackMove(
    objectId: number,
    itemDefId: string,
    take: boolean,
    equip: boolean
  ) {
    this.sendMessage({
      WatchRackMove: {
        object_id: objectId,
        item_def_id: itemDefId,
        take,
        equip,
      },
    })
  }

  sendWatchShiftQuit() {
    this.sendMessage('WatchShiftQuit')
  }

  sendWatchRackSettle(objectId: number) {
    this.sendMessage({ WatchRackSettle: { object_id: objectId } })
  }

  sendWatchToolUse(tool: 'spear' | 'shovel') {
    this.sendMessage({ WatchToolUse: { tool } })
  }

  sendChangeAppearance(npcPlayerId: number, appearance: CharacterAppearance) {
    this.sendMessage({
      ChangeAppearance: { npc_player_id: npcPlayerId, appearance },
    })
  }

  sendOpenPawnshop(npcPlayerId: number) {
    this.sendMessage({ OpenPawnshop: { npc_player_id: npcPlayerId } })
  }

  sendBrowsePawnshop(
    npcPlayerId: number,
    itemDefIds: string[],
    sort: PawnSort,
    page: number
  ) {
    this.sendMessage({
      BrowsePawnshop: {
        npc_player_id: npcPlayerId,
        item_def_ids: itemDefIds,
        sort,
        page,
      },
    })
  }

  sendListPawnItem(
    npcPlayerId: number,
    instanceId: number,
    quantity: number,
    price: number
  ) {
    this.sendMessage({
      ListPawnItem: {
        npc_player_id: npcPlayerId,
        instance_id: instanceId,
        quantity,
        price,
      },
    })
  }

  sendBuyPawnItem(npcPlayerId: number, listingId: number, price: number) {
    this.sendMessage({
      BuyPawnItem: { npc_player_id: npcPlayerId, listing_id: listingId, price },
    })
  }

  sendWithdrawPawnItem(npcPlayerId: number, listingId: number) {
    this.sendMessage({
      WithdrawPawnItem: { npc_player_id: npcPlayerId, listing_id: listingId },
    })
  }

  sendCollectPawnProceeds(npcPlayerId: number) {
    this.sendMessage({ CollectPawnProceeds: { npc_player_id: npcPlayerId } })
  }

  sendLandAccount(merchantPlayerId: number) {
    this.sendMessage({ LandAccount: { merchant_player_id: merchantPlayerId } })
  }

  sendLandTransfer(merchantPlayerId: number, amount: number, deposit: boolean) {
    const transfer = { merchant_player_id: merchantPlayerId, amount }
    this.sendMessage(
      deposit ? { LandDeposit: transfer } : { LandWithdraw: transfer }
    )
  }

  /** Spend the dye at `instanceId` on the worn cape. */
  sendDyeCape(instanceId: number, color: string) {
    if (!this.isNetworkableInstanceId(instanceId, 'dye')) return
    this.sendMessage({ DyeCape: { instance_id: instanceId, color } })
  }

  /** Spend the transfer kit at `instanceId`, printing the already-uploaded
   *  `texture` (a content hash) onto the worn cape. */
  sendApplyCapeTexture(instanceId: number, texture: string) {
    if (!this.isNetworkableInstanceId(instanceId, 'print')) return
    this.sendMessage({ ApplyCapeTexture: { instance_id: instanceId, texture } })
  }

  /** Report the print another player is wearing. */
  sendReportCapeTexture(playerId: number) {
    this.sendMessage({ ReportCapeTexture: { player_id: playerId } })
  }

  /** Drop copper into a nearby performer's tip hat. */
  sendTipHat(hatId: number, amount: number, song: string | null = null) {
    this.sendMessage({ TipHat: { hat_id: hatId, amount, song } })
  }

  sendEatMeal(mealId: number) {
    this.sendMessage({ EatMeal: { meal_id: mealId } })
  }

  sendOpenShop(merchantPlayerId: number) {
    markShopRequested(merchantPlayerId)
    this.sendMessage({ OpenShop: { merchant_player_id: merchantPlayerId } })
  }

  /** Tell the server the trade window for this merchant closed, so the NPC is
   *  released from its in-place hold (see ServerMessage::TradeBusy). */
  sendCloseShop(merchantPlayerId: number) {
    this.sendMessage({ CloseShop: { merchant_player_id: merchantPlayerId } })
  }

  /** Tell the merchant NPC its pushed trade offer was waved off ("Not now",
   *  or the toast expired), so its agent stops offering for a while. */
  sendDeclineTrade(merchantPlayerId: number) {
    this.sendMessage({ DeclineTrade: { merchant_player_id: merchantPlayerId } })
  }

  /** Ask a nearby player to trade (`/trade <name>`). */
  sendPlayerTradeRequest(targetName: string) {
    this.sendMessage({ PlayerTradeRequest: { target_name: targetName } })
  }

  /** Step up to a stall: an NPC's opens their shop, a player's the panel. */
  sendOpenStall(stallId: number) {
    this.sendMessage({ OpenStall: { stall_id: stallId } })
  }

  sendCloseStall() {
    this.sendMessage('CloseStall')
  }

  sendSetStallSign(sign: string) {
    this.sendMessage({ SetStallSign: { sign } })
  }

  sendListStallItem(instanceId: number, quantity: number, unitPrice: number) {
    this.sendMessage({
      ListStallItem: {
        instance_id: instanceId,
        quantity,
        unit_price: unitPrice,
      },
    })
  }

  sendUnlistStallItem(instanceId: number) {
    this.sendMessage({ UnlistStallItem: { instance_id: instanceId } })
  }

  /** All-or-nothing over every line, like `sendBuyItems`. */
  sendBuyFromStall(stallId: number, lines: StallBuyLine[]) {
    if (lines.length === 0) return
    this.sendMessage({ BuyFromStall: { stall_id: stallId, lines } })
  }

  sendSetStallBuyOrder(
    itemDefId: string,
    quantity: number,
    enchant: number,
    unitPrice: number
  ) {
    this.sendMessage({
      SetStallBuyOrder: {
        item_def_id: itemDefId,
        quantity,
        enchant,
        unit_price: unitPrice,
      },
    })
  }

  sendRemoveStallBuyOrder(orderId: number) {
    this.sendMessage({ RemoveStallBuyOrder: { order_id: orderId } })
  }

  sendSellToStall(
    stallId: number,
    orderId: number,
    instanceId: number,
    quantity: number
  ) {
    this.sendMessage({
      SellToStall: {
        stall_id: stallId,
        order_id: orderId,
        instance_id: instanceId,
        quantity,
      },
    })
  }

  sendPlayerTradeRespond(requesterId: number, accept: boolean) {
    this.sendMessage({
      PlayerTradeRespond: { requester_id: requesterId, accept },
    })
  }

  /** Replace our whole side of the table — never a delta. */
  sendPlayerTradeSetOffer(
    items: { instance_id: number; quantity: number }[],
    copper: number
  ) {
    this.sendMessage({ PlayerTradeSetOffer: { items, copper } })
  }

  sendPlayerTradeLock(revision: number) {
    this.sendMessage({ PlayerTradeLock: { revision } })
  }

  sendPlayerTradeUnlock() {
    this.sendMessage('PlayerTradeUnlock')
  }

  sendPlayerTradeConfirm(revision: number) {
    this.sendMessage({ PlayerTradeConfirm: { revision } })
  }

  sendPlayerTradeCancel() {
    this.sendMessage('PlayerTradeCancel')
  }

  /** Invite a player to the party by name (the friend panel's button; typed
   *  invites go through `/party <name>` as ordinary chat). */
  sendPartyInvite(targetName: string) {
    this.sendMessage({ PartyInvite: { target_name: targetName } })
  }

  /** Answer a party invite (ServerMessage::PartyInviteReceived). */
  sendPartyRespond(inviterId: number, accept: boolean) {
    this.sendMessage({ PartyRespond: { inviter_id: inviterId, accept } })
  }

  /** Answer a party summon (ServerMessage::PartySummonReceived). */
  sendPartySummonRespond(casterId: number, accept: boolean) {
    const message = { PartySummonRespond: { caster_id: casterId, accept } }
    if (accept) this.sendWithTeleportDeparture(message)
    else this.sendMessage(message)
  }

  sendPartyLeave() {
    this.sendMessage('PartyLeave')
  }

  /** Leader-only: remove a member from the party. */
  sendPartyKick(targetId: number) {
    this.sendMessage({ PartyKick: { target_id: targetId } })
  }

  /** Leader-only: hand the lead to another member. */
  sendPartyPromote(targetId: number) {
    this.sendMessage({ PartyPromote: { target_id: targetId } })
  }

  /** Leader-only: share claimed loot among mates, or restore the priority. */
  sendPartySetLoot(shared: boolean) {
    this.sendMessage({ PartySetLoot: { shared } })
  }

  /** Say something to the whole party, wherever its members are. */
  sendPartyChat(message: string) {
    this.sendMessage({ PartyChat: { message } })
  }

  sendFamilyChat(message: string) {
    this.sendMessage({ FamilyChat: { message } })
  }

  sendSetFamilyEmblem(texture: string | null, color: string | null) {
    this.sendMessage({ SetFamilyEmblem: { texture, color } })
  }

  sendSetFamilySeat(estateId: number) {
    this.sendMessage({ SetFamilySeat: { estate_id: estateId } })
  }

  sendSetFamilyCapeEmblem(show: boolean) {
    this.sendMessage({ SetFamilyCapeEmblem: { show } })
  }

  sendProposeFamilyMerge(headName: string, terms: FamilyMergeTerms) {
    this.sendMessage({ ProposeFamilyMerge: { head_name: headName, terms } })
  }

  sendInspectFamilyEmblem(playerName: string) {
    this.sendMessage({ InspectFamilyEmblem: { player_name: playerName } })
  }

  sendRespondFamilyMerge(proposerId: number, accept: boolean) {
    this.sendMessage({
      RespondFamilyMerge: { proposer_id: proposerId, accept },
    })
  }

  sendConfirmFamilyMerge(accept: boolean) {
    this.sendMessage({ ConfirmFamilyMerge: { accept } })
  }

  sendRequestFamilyStorageLog() {
    this.sendMessage('RequestFamilyStorageLog')
  }

  /** One-shot party-position snapshot for a just-opened map. */
  sendRequestPartyPositions() {
    this.sendMessage('RequestPartyPositions')
  }

  /** Answer a friend request (ServerMessage::FriendRequestReceived). */
  sendFriendRespond(requesterId: number, accept: boolean) {
    this.sendMessage({ FriendRespond: { requester_id: requesterId, accept } })
  }

  /** Drop a friendship, both directions. */
  sendFriendRemove(name: string) {
    this.sendMessage({ FriendRemove: { name } })
  }

  sendCreateFamily(merchantPlayerId: number, name: string) {
    this.sendMessage({
      CreateFamily: { merchant_player_id: merchantPlayerId, name },
    })
  }

  sendInviteToFamily(name: string) {
    this.sendMessage({ InviteToFamily: { name } })
  }

  sendRespondFamilyInvite(inviterId: number, accept: boolean) {
    this.sendMessage({
      RespondFamilyInvite: { inviter_id: inviterId, accept },
    })
  }

  sendLeaveFamily() {
    this.sendMessage('LeaveFamily')
  }

  sendDissolveFamily(merchantPlayerId: number) {
    this.sendMessage({
      DissolveFamily: { merchant_player_id: merchantPlayerId },
    })
  }

  sendKickFamilyMember(characterId: number) {
    this.sendMessage({ KickFamilyMember: { character_id: characterId } })
  }

  sendSetFamilyMemberRank(characterId: number, rank: number) {
    this.sendMessage({
      SetFamilyMemberRank: { character_id: characterId, rank },
    })
  }

  sendTransferFamilyHead(characterId: number) {
    this.sendMessage({ TransferFamilyHead: { character_id: characterId } })
  }

  sendClaimFamilyHead() {
    this.sendMessage('ClaimFamilyHead')
  }

  sendSetFamilyRank(rank: number, label: string, permissions: number) {
    this.sendMessage({ SetFamilyRank: { rank, label, permissions } })
  }

  sendRenameFamily(merchantPlayerId: number, name: string) {
    this.sendMessage({
      RenameFamily: { merchant_player_id: merchantPlayerId, name },
    })
  }

  sendAttachEstateToFamily(attach: boolean) {
    this.sendMessage({ AttachEstateToFamily: { attach } })
  }

  sendDepositFamilyEstate(estateId: number, amount: number) {
    this.sendMessage({
      DepositFamilyEstate: { estate_id: estateId, amount },
    })
  }

  /** Poll which friends are online; there is no presence push. */
  sendRequestFriendsOnline() {
    this.sendMessage('RequestFriendsOnline')
  }

  sendBuyItem(merchantPlayerId: number, itemDefId: string) {
    this.sendMessage({
      BuyItem: { merchant_player_id: merchantPlayerId, item_def_id: itemDefId },
    })
  }

  sendSellItem(merchantPlayerId: number, instanceId: number) {
    if (!this.isNetworkableInstanceId(instanceId, 'sell')) return
    this.sendMessage({
      SellItem: {
        merchant_player_id: merchantPlayerId,
        instance_id: instanceId,
      },
    })
  }

  sendBuybackItem(merchantPlayerId: number, entryId: number) {
    this.sendMessage({
      BuybackItem: { merchant_player_id: merchantPlayerId, entry_id: entryId },
    })
  }

  sendBuyItems(merchantPlayerId: number, items: TradeLineItem[]) {
    if (items.length === 0) return
    this.sendMessage({
      BuyItems: { merchant_player_id: merchantPlayerId, items },
    })
  }

  sendSellItems(merchantPlayerId: number, items: BagLineItem[]) {
    const valid = items.filter((i) =>
      this.isNetworkableInstanceId(i.instance_id, 'sell')
    )
    if (valid.length === 0) return
    this.sendMessage({
      SellItems: { merchant_player_id: merchantPlayerId, items: valid },
    })
  }

  sendBuybackItems(merchantPlayerId: number, entryIds: number[]) {
    if (entryIds.length === 0) return
    this.sendMessage({
      BuybackItems: {
        merchant_player_id: merchantPlayerId,
        entry_ids: entryIds,
      },
    })
  }

  // --- Auth & character request methods ---

  /// The server refuses every message that arrives before ClientInfo, so this
  /// runs from the send path itself rather than from `onopen`: the open event
  /// and the first send resolve as separate promise continuations, and losing
  /// that race got the connection dropped.
  private ensureHandshake() {
    if (this.handshakeSent) return
    this.handshakeSent = true
    const bytes = serializeClientMessage({
      ClientInfo: {
        protocol_version: protocol_version(),
        client_kind: 'web',
        client_version: stamp_layout_version(__APP_VERSION__),
      },
    })
    this.socket!.send(bytes)
  }

  private authenticateWithGoogle(googleIdToken: string): boolean {
    setApiAuthToken(googleIdToken)

    return this.sendAndSerialize({
      Authenticate: { google_id_token: googleIdToken },
    })
  }

  private sendWatchAccount(googleIdToken: string): boolean {
    setApiAuthToken(googleIdToken)
    return this.sendAndSerialize({
      WatchAccount: { google_id_token: googleIdToken },
    })
  }

  sendWatchMarker(
    x: number,
    y: number,
    z: number,
    floorLevel: number
  ): boolean {
    return this.sendAndSerialize({
      WatchMarker: { x, y, z, floor_level: floorLevel },
    })
  }

  sendWatchCamera(yaw: number): boolean {
    return this.sendAndSerialize({
      WatchCamera: { yaw },
    })
  }

  /// Resolves once the account's character is in view; `onWaiting` fires
  /// while the account has none in the world.
  async requestWatch(
    serverUrl: string,
    googleIdToken: string,
    onWaiting: () => void
  ): Promise<{ ok: boolean; message?: string; refused?: boolean }> {
    await this.ensureWasm()
    this.connect(serverUrl)
    if (!(await this.waitForSocketOpen(5000)))
      return { ok: false, message: 'Failed to connect to server' }
    return this.awaitWatch(onWaiting, () =>
      this.sendWatchAccount(googleIdToken)
    )
  }

  /// From character select: this signed-in socket starts watching the
  /// account's character in the world instead of taking it over.
  async requestWatchPlaying(): Promise<{
    ok: boolean
    message?: string
    refused?: boolean
  }> {
    setWatchMode(true)
    const result = await this.awaitWatch(
      () => {},
      () => this.sendAndSerialize('WatchPlaying')
    )
    if (!result.ok) setWatchMode(false)
    return result
  }

  private awaitWatch(
    onWaiting: () => void,
    send: () => boolean
  ): Promise<{ ok: boolean; message?: string; refused?: boolean }> {
    return new Promise((resolve) => {
      const unsubs = [
        this.joinSuccess.on(() => settle({ ok: true })),
        this.authError.on((message) =>
          settle({ ok: false, message, refused: true })
        ),
        this.watchWaiting.on(() => onWaiting()),
      ]
      const settle = (result: {
        ok: boolean
        message?: string
        refused?: boolean
      }) => {
        for (const unsub of unsubs) unsub()
        resolve(result)
      }
      if (!send()) settle({ ok: false, message: 'Socket is not connected' })
    })
  }

  /// Watching again after the socket dropped; a refused token sends the page
  /// back to sign-in.
  private rewatch() {
    const googleIdToken = getApiAuthToken()
    if (!googleIdToken) return
    void this.requestWatch(this.lastServerUrl, googleIdToken, () => {}).then(
      (result) => {
        // A socket that failed to open retries through its own close.
        if (!result.refused) return
        this.disconnect()
        this.kicked.emit(result.message ?? 'Watching ended.')
      }
    )
  }

  /// Drop cached credentials so a later reconnect can't re-auth as this user.
  /// Call on logout/kick, not on transient disconnects (which must reconnect).
  clearSession() {
    setWatchMode(false)
    this.clearReconnectAuth()
    this.setAuthenticated(false)
    this.lastCharacterId = null
    setApiAuthToken(null)
  }

  async requestAuthentication(
    serverUrl: string,
    googleIdToken: string
  ): Promise<{
    ok: boolean
    message?: string
    accountName?: string
    characters?: AccountCharacter[]
    playing?: string | null
  }> {
    await this.ensureWasm()
    this.connect(serverUrl)
    const opened = await this.waitForSocketOpen(5000)
    if (!opened) {
      return { ok: false, message: 'Failed to connect to server' }
    }

    return this.requestWithTimeout(
      8000,
      'Authentication timed out',
      (settle, onCleanup) => {
        onCleanup(
          this.authSuccess.on((payload) => {
            settle({
              ok: true,
              accountName: payload.accountName,
              characters: payload.characters,
              playing: payload.playing,
            })
          })
        )
        onCleanup(
          this.authError.on((message) => {
            settle({ ok: false, message })
          })
        )
        return {
          send: () => this.authenticateWithGoogle(googleIdToken),
          notSentResult: { ok: false, message: 'Socket is not connected' },
        }
      }
    )
  }

  private async requestAuthenticatedCharacter<
    T extends { ok: boolean; message?: string },
  >(
    timeoutMessage: string,
    msg: ClientMessage,
    subscribe: (
      settle: (result: T) => void,
      onCleanup: (unsub: () => void) => void
    ) => void
  ): Promise<T> {
    await this.ensureWasm()
    if (!this.isConnected()) {
      return { ok: false, message: 'Socket is not connected' } as T
    }
    if (!this.authenticated) {
      return { ok: false, message: 'Authenticate first' } as T
    }

    return this.requestWithTimeout(
      8000,
      timeoutMessage,
      (settle, onCleanup) => {
        subscribe(settle, onCleanup)
        onCleanup(
          this.characterError.on((message) => {
            settle({ ok: false, message } as T)
          })
        )
        onCleanup(
          this.authStateChanged.on((authenticated) => {
            if (!authenticated) {
              settle({
                ok: false,
                message: this.lastAuthErrorMessage ?? 'Socket is not connected',
              } as T)
            }
          })
        )
        return {
          send: () => this.sendAndSerialize(msg),
          notSentResult: { ok: false, message: 'Socket is not connected' } as T,
        }
      }
    )
  }

  async requestCreateCharacter(
    characterName: string,
    characterClass: CharacterClass,
    gender: Gender,
    appearance: CharacterAppearance = { face: 'default', hair: 'crop' }
  ): Promise<{ ok: boolean; message?: string; character?: AccountCharacter }> {
    return this.requestAuthenticatedCharacter(
      'Character creation timed out',
      {
        CreateCharacter: {
          character_name: characterName,
          character_class: characterClass,
          gender,
          appearance,
        },
      },
      (settle, onCleanup) => {
        onCleanup(
          this.characterCreated.on((character) => {
            settle({ ok: true, character })
          })
        )
      }
    )
  }

  async requestDeleteCharacter(
    characterId: number,
    cancel = false,
    confirmName = ''
  ): Promise<{
    ok: boolean
    message?: string
    deletionDueAt?: number | null
    deleted?: boolean
  }> {
    return this.requestAuthenticatedCharacter(
      'Character deletion timed out',
      cancel
        ? { CancelCharacterDeletion: { character_id: characterId } }
        : {
            DeleteCharacter: {
              character_id: characterId,
              confirm_name: confirmName,
            },
          },
      (settle, onCleanup) => {
        onCleanup(
          this.characterDeletionChanged.on((payload) => {
            if (payload.characterId === characterId) {
              settle({ ok: true, deletionDueAt: payload.deletionDueAt })
            }
          })
        )
        onCleanup(
          this.characterDeleted.on((deletedId) => {
            if (deletedId === characterId) settle({ ok: true, deleted: true })
          })
        )
      }
    )
  }

  async requestRollCharacterStats(
    characterClass: CharacterClass,
    gender: Gender
  ): Promise<RollCharacterStatsResult> {
    return this.requestAuthenticatedCharacter(
      'Stat roll timed out',
      {
        RollCharacterStats: { character_class: characterClass, gender },
      },
      (settle, onCleanup) => {
        onCleanup(
          this.characterStatsRolled.on((result) => {
            settle({
              ok: true,
              attributes: result.attributes,
              maxHp: result.maxHp,
            })
          })
        )
      }
    )
  }

  async requestRenameCharacter(
    characterId: number,
    newName: string
  ): Promise<{ ok: boolean; message?: string; name?: string }> {
    return this.requestAuthenticatedCharacter(
      'Character rename timed out',
      {
        RenameCharacter: {
          character_id: characterId,
          new_name: newName,
        },
      },
      (settle, onCleanup) => {
        onCleanup(
          this.characterRenamed.on(({ name }) => {
            settle({ ok: true, name })
          })
        )
      }
    )
  }

  async requestEnterGame(
    characterId: number
  ): Promise<{ ok: boolean; message?: string; renameRequired?: boolean }> {
    await this.ensureWasm()
    if (!this.isConnected()) {
      return { ok: false, message: 'Socket is not connected' }
    }

    return this.requestWithTimeout(
      8000,
      'Game entry timed out',
      (settle, onCleanup) => {
        onCleanup(
          this.joinSuccess.on(() => {
            this.lastCharacterId = characterId
            settle({ ok: true })
          })
        )
        onCleanup(
          this.characterRenameRequired.on(() => {
            settle({ ok: false, renameRequired: true })
          })
        )
        onCleanup(
          this.characterError.on((message) => {
            settle({ ok: false, message })
          })
        )
        onCleanup(
          this.authError.on((message) => {
            settle({ ok: false, message })
          })
        )
        return {
          send: () =>
            this.sendAndSerialize({
              EnterGame: { character_id: characterId },
            }),
          notSentResult: { ok: false, message: 'Socket is not connected' },
        }
      }
    )
  }

  // --- Connection management ---

  disconnect() {
    this.clearReconnectAuth()
    this.lastAuthErrorMessage = null
    this.setAuthenticated(false)
    clearWatchMarker()
    resetTeleportEffects()
    worldView.synchronized = false
    resetTerrainDownloads()
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer)
      this.reconnectTimer = null
    }
    clearServerGameTime()
    clearWeather()
    if (this.socket) {
      this.socket.onopen = null
      this.socket.onclose = null
      this.socket.onerror = null
      this.socket.onmessage = null
      this.socket.close()
      this.socket = null
    }
  }

  private resetAllState() {
    this.disconnect()
    // Both callers are user-initiated, so the backoff earned by the previous
    // socket shouldn't be held against the new one.
    this.reconnectAttempts = 0
    resetGameStore()
    monsterManager.reset()
    remotePlayerManager.reset()
  }

  async reconnect() {
    console.log('Manual reconnection requested. Resetting state...')
    this.resetAllState()

    const serverUrl = this.lastServerUrl
    const googleIdToken = getApiAuthToken()
    const characterId = this.lastCharacterId
    if (watchMode) {
      this.rewatch()
      return
    }
    if (!serverUrl || !googleIdToken || !characterId) {
      console.warn('Reconnect skipped: missing account or character context')
      return
    }

    await this.ensureWasm()
    this.connect(serverUrl)
    const opened = await this.waitForSocketOpen(5000)
    if (!opened) {
      console.warn('Reconnect failed: socket open timeout')
      return
    }

    this.requestWithTimeout<{ ok: boolean; message?: string }>(
      8000,
      'Reconnect auth timed out',
      (settle, onCleanup) => {
        onCleanup(
          this.authSuccess.on(() => {
            settle({ ok: true })
            this.sendAndSerialize({
              EnterGame: { character_id: characterId },
            })
          })
        )
        onCleanup(
          this.authError.on((message) => {
            settle({ ok: false, message })
            console.warn('Reconnect auth failed:', message)
          })
        )
        return {
          send: () => this.authenticateWithGoogle(googleIdToken),
          notSentResult: { ok: false, message: 'Socket is not connected' },
        }
      }
    )
  }

  async requestReauthenticate(): Promise<{
    ok: boolean
    message?: string
    accountName?: string
    characters?: AccountCharacter[]
    playing?: string | null
  }> {
    this.resetAllState()
    this.lastCharacterId = null

    const serverUrl = this.lastServerUrl
    const googleIdToken = getApiAuthToken()
    if (!serverUrl || !googleIdToken) {
      return { ok: false, message: 'Missing account context' }
    }

    await this.ensureWasm()
    this.connect(serverUrl)
    const opened = await this.waitForSocketOpen(5000)
    if (!opened) {
      return { ok: false, message: 'Failed to connect to server' }
    }

    return this.requestWithTimeout(
      8000,
      'Re-authentication timed out',
      (settle, onCleanup) => {
        onCleanup(
          this.authSuccess.on((payload) => {
            settle({
              ok: true,
              accountName: payload.accountName,
              characters: payload.characters,
              playing: payload.playing,
            })
          })
        )
        onCleanup(
          this.authError.on((message) => {
            settle({ ok: false, message })
          })
        )
        return {
          send: () => this.authenticateWithGoogle(googleIdToken),
          notSentResult: { ok: false, message: 'Socket is not connected' },
        }
      }
    )
  }
}

export const networkManager = hmrSingleton(
  'networkManager',
  () => new NetworkManager()
)

// Notify the server whenever a trade window closes (or switches merchants), so
// the NPC it was trading with is released from its in-place hold. The window
// is opened via an explicit OpenShop; this mirrors it with a CloseShop.
let lastOpenMerchantId: number | null = null
shopSession.subscribe((session) => {
  const merchantId =
    session && session.innBill === undefined && session.merchantPlayerId >= 0
      ? session.merchantPlayerId
      : null
  if (merchantId === lastOpenMerchantId) return
  if (lastOpenMerchantId !== null) {
    networkManager.sendCloseShop(lastOpenMerchantId)
  }
  lastOpenMerchantId = merchantId
})

function allowedWhileWatching(msg: ClientMessage): boolean {
  return (
    msg === 'Heartbeat' ||
    msg === 'ResyncWorld' ||
    msg === 'WatchPlaying' ||
    (typeof msg === 'object' &&
      ('WatchAccount' in msg || 'WatchMarker' in msg || 'WatchCamera' in msg))
  )
}

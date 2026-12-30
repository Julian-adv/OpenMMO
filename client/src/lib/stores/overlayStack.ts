import { get, writable, type Readable } from 'svelte/store'
import {
  characterPanelVisible,
  inventoryVisible,
  weatherRadarVisible,
} from './debugStore'
import { friendPanelVisible } from './friendStore'
import { familyPanelVisible, familyStorageLogVisible } from './familyStore'
import { emotePanelVisible } from './emoteStore'
import { shopSession } from './tradeStore'
import { closeStallPanel } from './stallStore'

/** HUD overlays Escape interacts with. */
export type OverlayId =
  | 'worldMap'
  | 'character'
  | 'friends'
  | 'family'
  | 'familyLog'
  | 'seasonalEvents'
  | 'emotes'
  | 'instrument'
  | 'inventory'
  | 'trade'
  | 'petShelter'
  | 'estateStorage'
  | 'playerTrade'
  | 'stall'
  | 'pawnshop'
  | 'bundle'
  | 'settings'
  | 'loading'
  | 'respawn'
  | 'tipHat'
  | 'mealSwap'
  | 'capeDye'
  | 'landClaim'
  | 'houseDemolition'
  | 'altarOffering'
  | 'mergerPledge'
  | 'impound'
  | 'bookmarks'
  | 'party-summon'
  | 'bless'
  | 'watchOffer'
  | 'watchRack'
  | 'uniformWardrobe'
  | 'maidRoster'
  | 'mercenaryRoster'
  | 'salon'
  | 'noticeBoard'
  | 'mailbox'
  | 'capeTexture'
  | 'chatChannelMenu'
  | 'socialMenu'
  | 'itemUnlock'
  | 'inspection'
  | 'inspectionTarget'
  | 'fishingTarget'
  | 'chargeTarget'
  | 'weatherRadar'
  | 'operatorNotice'

/** `layer` is paint order, not raw z-index: `.game-hud`'s z-index:1 stacking
 *  context traps the panel band (see panelLayout) below the root-level dialogs
 *  (each 30, ranked by DOM order) and settings (10000).
 *  Store-backed panels close here; dialogs register their closer via
 *  mountOverlay, and one that registers none (loading) blocks Escape. */
const OVERLAYS: Record<OverlayId, { layer: number; close?: () => void }> = {
  character: { layer: 0, close: () => characterPanelVisible.set(false) },
  weatherRadar: { layer: 0, close: () => weatherRadarVisible.set(false) },
  inventory: { layer: 0, close: () => inventoryVisible.set(false) },
  friends: { layer: 0, close: () => friendPanelVisible.set(false) },
  family: { layer: 0, close: () => familyPanelVisible.set(false) },
  familyLog: { layer: 0, close: () => familyStorageLogVisible.set(false) },
  emotes: { layer: 0, close: () => emotePanelVisible.set(false) },
  seasonalEvents: { layer: 0 },
  instrument: { layer: 1 },
  trade: { layer: 1, close: () => shopSession.set(null) },
  estateStorage: { layer: 1 },
  // Closer registered by the window: once a side is locked Escape
  // must not throw the negotiation away.
  playerTrade: { layer: 1 },
  bundle: { layer: 1 },
  stall: { layer: 1, close: () => closeStallPanel() },
  pawnshop: { layer: 1 },
  loading: { layer: 2 },
  respawn: { layer: 3 },
  tipHat: { layer: 3 },
  mealSwap: { layer: 8 },
  capeDye: { layer: 3 },
  landClaim: { layer: 3 },
  houseDemolition: { layer: 3 },
  altarOffering: { layer: 3 },
  mergerPledge: { layer: 3 },
  impound: { layer: 3 },
  bookmarks: { layer: 3 },
  'party-summon': { layer: 3 },
  bless: { layer: 3 },
  watchOffer: { layer: 3 },
  watchRack: { layer: 1 },
  uniformWardrobe: { layer: 1 },

  maidRoster: { layer: 3 },
  mercenaryRoster: { layer: 3 },
  salon: { layer: 3 },
  noticeBoard: { layer: 3 },
  mailbox: { layer: 3 },
  capeTexture: { layer: 3 },
  worldMap: { layer: 4 },
  settings: { layer: 5 },
  // Transient popups: whenever one is open, Escape must hit it first.
  chatChannelMenu: { layer: 6 },
  socialMenu: { layer: 6 },
  itemUnlock: { layer: 7 },
  petShelter: { layer: 7 },
  inspection: { layer: 0 },
  inspectionTarget: { layer: 7 },
  fishingTarget: { layer: 7 },
  chargeTarget: { layer: 7 },
  operatorNotice: { layer: 8 },
}

const stack = writable<OverlayId[]>([])

/** Open overlays, oldest first. */
export const openOverlays: Readable<OverlayId[]> = {
  subscribe: stack.subscribe,
}

/** Reopening moves an overlay back to the top of its layer. */
function track(id: OverlayId, open: boolean) {
  stack.update((entries) => {
    const rest = entries.filter((entry) => entry !== id)
    return open ? [...rest, id] : rest
  })
}

// Every open/close path writes these stores, so no call site can forget to report.
characterPanelVisible.subscribe((open) => track('character', open))
inventoryVisible.subscribe((open) => track('inventory', open))
friendPanelVisible.subscribe((open) => track('friends', open))
familyPanelVisible.subscribe((open) => track('family', open))
familyStorageLogVisible.subscribe((open) => track('familyLog', open))
emotePanelVisible.subscribe((open) => track('emotes', open))
shopSession.subscribe((session) => track('trade', session !== null))

const overlayClosers: Partial<Record<OverlayId, () => void>> = {}

/** For dialogs whose mount is their open state: call from an $effect and
 *  return the teardown. Omit close for dialogs Escape must not dismiss. */
export function mountOverlay(id: OverlayId, close?: () => void): () => void {
  if (close) overlayClosers[id] = close
  track(id, true)
  return () => {
    delete overlayClosers[id]
    track(id, false)
  }
}

/** Topmost layer wins; the most recently opened breaks a tie. */
export function topOverlay(open: OverlayId[]): OverlayId | undefined {
  let top: OverlayId | undefined
  for (const id of open) {
    if (top === undefined || OVERLAYS[id].layer >= OVERLAYS[top].layer) top = id
  }
  return top
}

/** 'none' leaves Escape free for other uses; 'blocked' means the top overlay
 *  refuses to close (loading) and Escape must not fall through it. */
export function closeTopOverlay(): 'closed' | 'blocked' | 'none' {
  const top = topOverlay(get(stack))
  if (top === undefined) return 'none'

  const close = overlayClosers[top] ?? OVERLAYS[top].close
  if (!close) return 'blocked'
  close()
  return 'closed'
}

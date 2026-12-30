import { get, writable } from 'svelte/store'
import { translate, type MessageKey } from '../i18n'
import { itemDisplayName } from '../data/itemDefs'
import { networkManager } from '../network/socket'
import { formatGold } from '../utils/currency'
import { addChatMessage } from './gameStore'
import { showAnnouncement } from './announcementStore'
import { watchMode } from './watchStore'

/** Mirrors shared/src/pawnshop.rs. */
export const PAWN_PAGE_SIZE = 20
export const PAWN_FILTER_MAX = 64

export interface PawnTerms {
  max_listings: number
  listing_days: number
  tax_percent: number
  max_price: number
}

export interface PawnListing {
  id: number
  item_def_id: string
  quantity: number
  enchant: number
  cape_color?: string | null
  cape_texture?: string | null
  price: number
  tax: number
  seller_name: string
  secs_left: number
  own: boolean
}

export interface PawnSale {
  item_def_id: string
  quantity: number
  enchant: number
  price: number
  tax: number
}

export type PawnSort = 'newest' | 'price_asc' | 'price_desc'
export type PawnAction = 'listed' | 'bought' | 'withdrawn'
export type PawnRefusal =
  | 'too_far'
  | 'asleep'
  | 'defeated'
  | 'trading'
  | 'not_allowed'
  | 'bad_price'
  | 'bad_quantity'
  | 'item_missing'
  | 'item_locked'
  | 'item_lent'
  | 'item_untradeable'
  | 'item_in_use'
  | 'listings_full'
  | 'gone'
  | 'price_changed'
  | 'own_listing'
  | 'not_enough_gold'
  | 'too_heavy'
  | 'nothing_to_collect'
  | 'busy'
  | 'server_error'

export interface PawnQuery {
  itemDefIds: string[]
  sort: PawnSort
  page: number
}

export interface PawnshopSession {
  npcPlayerId: number
  terms: PawnTerms
  mine: PawnListing[]
  sales: PawnSale[]
  proceeds: number
  lots: PawnListing[]
  total: number
  query: PawnQuery
  /** Set while a change is in flight; any answer clears it. */
  pending: boolean
  notice: { text: string; failed: boolean } | null
}

export interface PawnNotice {
  sold: number
  proceeds: number
  expired: number
}

export const pawnshopSession = writable<PawnshopSession | null>(null)

export function pawnTax(price: number, percent: number): number {
  return (
    Math.floor(price / 100) * percent +
    Math.floor(((price % 100) * percent) / 100)
  )
}

/** Time left for sale as a short label; under an hour still shows an hour. */
export function pawnTimeLeft(secs: number): string {
  if (secs <= 0) return translate('pawnshop.expired')
  const hours = Math.max(1, Math.floor(secs / 3600))
  if (hours < 24) return translate('pawnshop.hoursLeft', { count: hours })
  return translate('pawnshop.daysLeft', { count: Math.floor(hours / 24) })
}

// Closing mid-change must not let the trailing state reopen the window.
let ignoreState = false

export function openPawnshop(npcPlayerId: number) {
  ignoreState = false
  networkManager.sendOpenPawnshop(npcPlayerId)
}

export function closePawnshop() {
  ignoreState = get(pawnshopSession)?.pending ?? false
  pawnshopSession.set(null)
}

export function browsePawnshop(change: Partial<PawnQuery> = {}) {
  const session = get(pawnshopSession)
  if (!session || watchMode) return
  const query = { ...session.query, ...change }
  pawnshopSession.set({ ...session, query })
  networkManager.sendBrowsePawnshop(
    session.npcPlayerId,
    query.itemDefIds,
    query.sort,
    query.page
  )
}

function change(send: (npcPlayerId: number) => void) {
  const session = get(pawnshopSession)
  if (!session || session.pending || watchMode) return
  pawnshopSession.set({ ...session, pending: true, notice: null })
  send(session.npcPlayerId)
}

export function listPawnItem(
  instanceId: number,
  quantity: number,
  price: number
) {
  change((npc) =>
    networkManager.sendListPawnItem(npc, instanceId, quantity, price)
  )
}

export function buyPawnItem(listing: PawnListing) {
  change((npc) =>
    networkManager.sendBuyPawnItem(npc, listing.id, listing.price)
  )
}

export function withdrawPawnItem(listingId: number) {
  change((npc) => networkManager.sendWithdrawPawnItem(npc, listingId))
}

export function collectPawnProceeds() {
  change((npc) => networkManager.sendCollectPawnProceeds(npc))
}

export function handlePawnshopState(data: {
  npc_player_id: number
  terms: PawnTerms
  listings: PawnListing[]
  sales: PawnSale[]
  proceeds: number
}) {
  if (ignoreState) return
  const open = get(pawnshopSession)
  const kept = open?.npcPlayerId === data.npc_player_id ? open : null
  pawnshopSession.set({
    npcPlayerId: data.npc_player_id,
    terms: data.terms,
    mine: data.listings,
    sales: data.sales,
    proceeds: data.proceeds,
    lots: kept?.lots ?? [],
    total: kept?.total ?? 0,
    query: kept?.query ?? { itemDefIds: [], sort: 'newest', page: 0 },
    pending: false,
    notice: kept?.notice ?? null,
  })
  browsePawnshop()
}

export function handlePawnshopPage(data: {
  listings: PawnListing[]
  page: number
  total: number
}) {
  const session = get(pawnshopSession)
  if (!session) return
  const last = Math.max(0, Math.ceil(data.total / PAWN_PAGE_SIZE) - 1)
  pawnshopSession.set({
    ...session,
    lots: data.listings,
    total: data.total,
    query: { ...session.query, page: data.page },
  })
  // The page emptied as its lots sold.
  if (data.page > last) browsePawnshop({ page: last })
}

function announce(text: string, failed: boolean) {
  const session = get(pawnshopSession)
  if (session) {
    pawnshopSession.set({
      ...session,
      pending: false,
      notice: { text, failed },
    })
  } else {
    addChatMessage({ text, sender: 'system' })
  }
}

export function handlePawnshopDone(data: {
  action: PawnAction
  listing: PawnListing
}) {
  const { listing } = data
  const name = itemDisplayName(listing.item_def_id, listing.enchant)
  announce(
    translate(`pawnshop.done.${data.action}` as MessageKey, {
      item: listing.quantity > 1 ? `${name} ×${listing.quantity}` : name,
      price: formatGold(listing.price),
    }),
    false
  )
}

export function handlePawnshopCollected(copper: number) {
  announce(
    translate('pawnshop.done.collected', { price: formatGold(copper) }),
    false
  )
}

export function handlePawnshopRefused(reason: PawnRefusal) {
  announce(translate(`pawnshop.refused.${reason}` as MessageKey), true)
  if (reason === 'too_far' || reason === 'asleep') {
    const text = get(pawnshopSession)?.notice?.text
    closePawnshop()
    if (text) addChatMessage({ text, sender: 'system' })
    return
  }
  if (reason === 'gone') refreshPawnshop()
  else if (reason === 'price_changed') browsePawnshop()
}

/** Asks for the account's goods again; the page follows the answer. */
export function refreshPawnshop() {
  const session = get(pawnshopSession)
  if (session && !watchMode) openPawnshop(session.npcPlayerId)
}

/** Waits for the world to load, like the mail notice. */
export const pendingPawnNotice = writable<PawnNotice | null>(null)

export function showPendingPawnNotice() {
  const notice = get(pendingPawnNotice)
  if (!notice) return
  pendingPawnNotice.set(null)
  const lines = []
  if (notice.sold > 0)
    lines.push(
      translate('pawnshop.noticeSold', {
        count: notice.sold,
        price: formatGold(notice.proceeds),
      })
    )
  if (notice.expired > 0)
    lines.push(translate('pawnshop.noticeExpired', { count: notice.expired }))
  showAnnouncement(lines.join(' '), translate('pawnshop.title'))
}

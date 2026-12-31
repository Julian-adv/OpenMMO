import { get, writable } from 'svelte/store'
import { translate } from '../i18n'
import { getItemDef, itemDisplayName } from '../data/itemDefs'
import type { PlayerInventory } from '../network/networkTypes'
import { networkManager } from '../network/socket'
import { formatGold } from '../utils/currency'
import { addChatMessage } from './gameStore'
import { showAnnouncement } from './announcementStore'
import { inventoryVisible } from './debugStore'
import {
  inventoryStore,
  wornAmmoStack,
  type ItemInstance,
} from './inventoryStore'
import {
  closeWatchAutoPanel,
  openWatchAutoPanel,
  watchMode,
} from './watchStore'

/** Mirrors shared/src/pawnshop.rs. */
export const PAWN_PAGE_SIZE = 20
export const PAWN_FILTER_MAX = 64

export interface PawnTerms {
  max_listings: number
  listing_days: number
  tax_percent: number
  listing_fee_bps: number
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

export type PawnSale = Pick<
  PawnListing,
  'item_def_id' | 'quantity' | 'enchant' | 'price' | 'tax'
>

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
  tab: 'browse' | 'mine'
  draftId: number | null
  terms: PawnTerms
  mine: PawnListing[]
  sales: PawnSale[]
  proceeds: number
  lots: PawnListing[]
  total: number
  query: PawnQuery
  pending: boolean
  notice: { text: string; failed: boolean } | null
}

export interface PawnNotice {
  sold: number
  proceeds: number
  expired: number
}

export const pawnshopSession = writable<PawnshopSession | null>(null)

export function pawnCharges(price: number, terms: PawnTerms) {
  const total = Math.floor((price * terms.tax_percent) / 100)
  const fee = Math.floor((price * terms.listing_fee_bps) / 10_000)
  const saleTax = total - fee
  return { total, fee, saleTax, proceeds: price - saleTax }
}

/** Time left for sale as a short label; under an hour still shows an hour. */
export function pawnTimeLeft(secs: number): string {
  if (secs <= 0) return translate('pawnshop.expired')
  const hours = Math.max(1, Math.floor(secs / 3600))
  if (hours < 24) return translate('pawnshop.hoursLeft', { count: hours })
  return translate('pawnshop.daysLeft', { count: Math.floor(hours / 24) })
}

let ignoreState = false

export function openPawnshop(npcPlayerId: number) {
  ignoreState = false
  networkManager.sendOpenPawnshop(npcPlayerId)
}

export function closePawnshop() {
  ignoreState = true
  if (get(pawnshopSession)?.tab === 'mine')
    closeWatchAutoPanel(inventoryVisible)
  pawnshopSession.set(null)
}

export function setPawnshopTab(tab: PawnshopSession['tab']) {
  const session = get(pawnshopSession)
  if (!session) return
  if (tab === 'mine') openWatchAutoPanel(inventoryVisible)
  else closeWatchAutoPanel(inventoryVisible)
  if (tab === session.tab) return
  pawnshopSession.set({ ...session, tab, draftId: null })
  if (tab === 'browse') browsePawnshop()
}

export function pawnItemProblem(
  item: ItemInstance | undefined,
  inventory: PlayerInventory
): PawnRefusal | null {
  if (!item) return 'item_missing'
  if (wornAmmoStack(inventory)?.instance_id === item.instance_id)
    return 'item_in_use'
  if (item.locked) return 'item_locked'
  if (item.lent) return 'item_lent'
  const def = getItemDef(item.item_def_id)
  return !def || def.untradeable ? 'item_untradeable' : null
}

/** Consume the inventory gesture even if this item can't be listed. */
export function selectPawnItem(instanceId: number | null): boolean {
  const session = get(pawnshopSession)
  if (session?.tab !== 'mine') return false
  if (session.pending || watchMode) return true
  if (instanceId !== null && session.mine.length >= session.terms.max_listings)
    return true
  const inventory = get(inventoryStore)
  const reason =
    instanceId === null
      ? null
      : pawnItemProblem(
          inventory.bag.find((item) => item.instance_id === instanceId),
          inventory
        )
  pawnshopSession.set({
    ...session,
    draftId: reason ? null : instanceId,
    notice: reason
      ? { text: translate(`pawnshop.refused.${reason}`), failed: true }
      : null,
  })
  return true
}

export function browsePawnshop(change?: Partial<PawnQuery>) {
  const session = get(pawnshopSession)
  if (!session || watchMode) return
  const query = change ? { ...session.query, ...change } : session.query
  if (change) pawnshopSession.set({ ...session, query })
  if (session.tab !== 'browse') return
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
    tab: kept?.tab ?? 'browse',
    draftId: kept?.draftId ?? null,
    terms: data.terms,
    mine: data.listings,
    sales: data.sales,
    proceeds: data.proceeds,
    lots: kept?.lots ?? [],
    total: kept?.total ?? 0,
    query: kept?.query ?? { itemDefIds: [], sort: 'newest', page: 0 },
    pending: kept?.pending ?? false,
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

function announce(text: string, failed: boolean, action?: PawnAction) {
  const session = get(pawnshopSession)
  if (session) {
    pawnshopSession.set({
      ...session,
      pending: false,
      draftId: action === 'listed' ? null : session.draftId,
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
    translate(`pawnshop.done.${data.action}`, {
      item: listing.quantity > 1 ? `${name} ×${listing.quantity}` : name,
      price: formatGold(listing.price),
    }),
    false,
    data.action
  )
}

export function handlePawnshopCollected(copper: number) {
  announce(
    translate('pawnshop.done.collected', { price: formatGold(copper) }),
    false
  )
}

export function handlePawnshopRefused(reason: PawnRefusal) {
  if (reason === 'too_far' || reason === 'asleep') closePawnshop()
  announce(translate(`pawnshop.refused.${reason}`), true)
  if (reason === 'gone') refreshPawnshop()
  else if (reason === 'price_changed') browsePawnshop()
}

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

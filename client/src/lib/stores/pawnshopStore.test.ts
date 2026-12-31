import { beforeEach, describe, expect, it, vi } from 'vitest'
import { get } from 'svelte/store'

const socket = vi.hoisted(() => ({
  sendOpenPawnshop: vi.fn(),
  sendBrowsePawnshop: vi.fn(),
  sendBuyPawnItem: vi.fn(),
  sendListPawnItem: vi.fn(),
  sendWithdrawPawnItem: vi.fn(),
  sendCollectPawnProceeds: vi.fn(),
}))
vi.mock('../network/socket', () => ({ networkManager: socket }))

import { inventoryVisible } from './debugStore'
import { inventoryStore } from './inventoryStore'
import {
  browsePawnshop,
  buyPawnItem,
  closePawnshop,
  handlePawnshopDone,
  handlePawnshopPage,
  handlePawnshopRefused,
  handlePawnshopState,
  listPawnItem,
  openPawnshop,
  pawnCharges,
  pawnshopSession,
  refreshPawnshop,
  selectPawnItem,
  setPawnshopTab,
  withdrawPawnItem,
  type PawnListing,
} from './pawnshopStore'

const lot: PawnListing = {
  id: 7,
  item_def_id: 'dagger',
  quantity: 1,
  enchant: 2,
  price: 500,
  tax: 23,
  seller_name: 'Mira',
  secs_left: 1000,
  own: false,
}
const state = {
  npc_player_id: 21,
  terms: {
    max_listings: 15,
    listing_days: 7,
    tax_percent: 5,
    listing_fee_bps: 50,
    max_price: 1e10,
  },
  listings: [],
  sales: [],
  proceeds: 0,
}

describe('pawnshopStore', () => {
  const item = {
    instance_id: 12,
    item_def_id: 'bread',
    quantity: 4,
    enchant: 0,
  }

  beforeEach(() => {
    closePawnshop()
    inventoryVisible.set(false)
    inventoryStore.set({ bag: [item], equipped: {} })
    openPawnshop(21)
    vi.clearAllMocks()
  })

  it('only intercepts inventory actions in My goods, and opens the bag on every visit', () => {
    handlePawnshopState(state)
    expect(selectPawnItem(12)).toBe(false)
    expect(get(inventoryVisible)).toBe(false)
    setPawnshopTab('mine')
    expect(get(inventoryVisible)).toBe(true)
    inventoryVisible.set(false)
    setPawnshopTab('mine')
    expect(get(inventoryVisible)).toBe(true)
    expect(selectPawnItem(12)).toBe(true)
    expect(get(pawnshopSession)?.draftId).toBe(12)
    expect(socket.sendListPawnItem).not.toHaveBeenCalled()
    setPawnshopTab('browse')
    expect(get(pawnshopSession)?.draftId).toBeNull()
    expect(selectPawnItem(12)).toBe(false)
    setPawnshopTab('mine')
    closePawnshop()
    expect(selectPawnItem(12)).toBe(false)
  })

  it.each([
    { locked: true },
    { lent: true },
    { item_def_id: 'worn_iron_sword' },
  ])(
    'blocks ineligible goods without falling through to equip or use (%o)',
    (flags) => {
      inventoryStore.set({ bag: [{ ...item, ...flags }], equipped: {} })
      handlePawnshopState(state)
      setPawnshopTab('mine')
      expect(selectPawnItem(12)).toBe(true)
      expect(get(pawnshopSession)).toMatchObject({
        draftId: null,
        notice: { failed: true },
      })
      expect(socket.sendListPawnItem).not.toHaveBeenCalled()
    }
  )

  it('keeps the selected item across refreshes and clears it after listing', () => {
    handlePawnshopState(state)
    setPawnshopTab('mine')
    selectPawnItem(12)
    listPawnItem(12, 2, 350)
    handlePawnshopState(state)
    selectPawnItem(null)
    expect(get(pawnshopSession)).toMatchObject({
      tab: 'mine',
      draftId: 12,
      pending: true,
    })
    expect(socket.sendListPawnItem).toHaveBeenCalledWith(21, 12, 2, 350)
    handlePawnshopDone({ action: 'listed', listing: lot })
    expect(get(pawnshopSession)).toMatchObject({
      tab: 'mine',
      draftId: null,
      pending: false,
    })
  })

  it('allows cancellation and consumes inventory gestures at the listing limit', () => {
    handlePawnshopState(state)
    setPawnshopTab('mine')
    selectPawnItem(12)
    selectPawnItem(null)
    expect(get(pawnshopSession)?.draftId).toBeNull()
    handlePawnshopState({
      ...state,
      terms: { ...state.terms, max_listings: 1 },
      listings: [lot],
    })
    expect(selectPawnItem(12)).toBe(true)
    expect(get(pawnshopSession)?.draftId).toBeNull()
    expect(socket.sendListPawnItem).not.toHaveBeenCalled()
  })

  it.each([
    [19, 0, 0],
    [199, 0, 9],
    [200, 1, 9],
    [12_345, 61, 556],
    [10_000_000_000, 50_000_000, 450_000_000],
  ])(
    'credits the prepaid fee against the total tax for %ic',
    (price, fee, saleTax) => {
      expect(pawnCharges(price, state.terms)).toEqual({
        total: Math.floor(price / 20),
        fee,
        saleTax,
        proceeds: price - saleTax,
      })
    }
  )

  it('loads the first page on opening and keeps the query on later states', () => {
    handlePawnshopState(state)
    expect(socket.sendBrowsePawnshop).toHaveBeenCalledWith(21, [], 'newest', 0)
    handlePawnshopPage({ listings: [lot], page: 1, total: 21 })
    handlePawnshopState({ ...state, proceeds: 90 })
    expect(socket.sendBrowsePawnshop).toHaveBeenLastCalledWith(
      21,
      [],
      'newest',
      1
    )
    expect(get(pawnshopSession)).toMatchObject({ proceeds: 90, lots: [lot] })
  })

  it('defers hidden page requests and keeps the latest search for Browse', () => {
    handlePawnshopState(state)
    setPawnshopTab('mine')
    socket.sendBrowsePawnshop.mockClear()
    browsePawnshop({ itemDefIds: ['bread'], sort: 'price_asc' })
    handlePawnshopState({ ...state, proceeds: 95 })
    expect(socket.sendBrowsePawnshop).not.toHaveBeenCalled()
    setPawnshopTab('browse')
    expect(socket.sendBrowsePawnshop).toHaveBeenCalledExactlyOnceWith(
      21,
      ['bread'],
      'price_asc',
      0
    )
  })

  it('sends one purchase at a time at the price shown', () => {
    handlePawnshopState(state)
    buyPawnItem(lot)
    buyPawnItem(lot)
    expect(socket.sendBuyPawnItem).toHaveBeenCalledOnce()
    expect(socket.sendBuyPawnItem).toHaveBeenCalledWith(21, 7, 500)
    handlePawnshopDone({ action: 'bought', listing: lot })
    expect(get(pawnshopSession)).toMatchObject({
      pending: false,
      notice: { failed: false },
    })
  })

  it('refreshes a stale list and closes when the pawnbroker is out of reach', () => {
    handlePawnshopState(state)
    handlePawnshopRefused('gone')
    expect(socket.sendOpenPawnshop).toHaveBeenCalledWith(21)
    expect(get(pawnshopSession)?.notice?.failed).toBe(true)
    handlePawnshopRefused('too_far')
    expect(get(pawnshopSession)).toBeNull()
  })

  it('stays closed when closed during a change', () => {
    handlePawnshopState(state)
    withdrawPawnItem(7)
    closePawnshop()
    handlePawnshopState(state)
    expect(get(pawnshopSession)).toBeNull()
    openPawnshop(21)
    handlePawnshopState(state)
    expect(get(pawnshopSession)).not.toBeNull()
  })

  it('steps back when the last page empties', () => {
    handlePawnshopState(state)
    handlePawnshopPage({ listings: [], page: 1, total: 20 })
    expect(socket.sendBrowsePawnshop).toHaveBeenLastCalledWith(
      21,
      [],
      'newest',
      0
    )
  })

  it('stays closed after an acknowledged change', () => {
    handlePawnshopState(state)
    buyPawnItem(lot)
    handlePawnshopDone({ action: 'bought', listing: lot })
    closePawnshop()
    handlePawnshopState(state)
    expect(get(pawnshopSession)).toBeNull()
  })

  it('ignores a refresh after closing until explicitly reopened', () => {
    handlePawnshopState(state)
    refreshPawnshop()
    closePawnshop()
    closePawnshop()
    handlePawnshopState(state)
    expect(get(pawnshopSession)).toBeNull()
    openPawnshop(21)
    handlePawnshopState(state)
    expect(get(pawnshopSession)).not.toBeNull()
  })

  it('keeps a listing pending when an earlier refresh arrives', () => {
    handlePawnshopState(state)
    refreshPawnshop()
    listPawnItem(123, 1, 500)
    handlePawnshopState(state)
    listPawnItem(123, 1, 500)
    expect(socket.sendListPawnItem).toHaveBeenCalledTimes(1)
    handlePawnshopRefused('listings_full')
    expect(get(pawnshopSession)?.pending).toBe(false)
  })
})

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

import {
  buyPawnItem,
  closePawnshop,
  handlePawnshopDone,
  handlePawnshopPage,
  handlePawnshopRefused,
  handlePawnshopState,
  openPawnshop,
  pawnTax,
  pawnshopSession,
  withdrawPawnItem,
  type PawnListing,
} from './pawnshopStore'

const lot: PawnListing = {
  id: 7,
  item_def_id: 'dagger',
  quantity: 1,
  enchant: 2,
  price: 500,
  tax: 50,
  seller_name: 'Mira',
  secs_left: 1000,
  own: false,
}
const state = {
  npc_player_id: 21,
  terms: {
    max_listings: 15,
    listing_days: 7,
    tax_percent: 10,
    max_price: 1e10,
  },
  listings: [],
  sales: [],
  proceeds: 0,
}

describe('pawnshopStore', () => {
  beforeEach(() => {
    closePawnshop()
    openPawnshop(21)
    vi.clearAllMocks()
  })

  it('matches the server tax rounding', () => {
    expect(pawnTax(9, 10)).toBe(0)
    expect(pawnTax(12_345, 10)).toBe(1_234)
    expect(pawnTax(10_000_000_000, 10)).toBe(1_000_000_000)
  })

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
})

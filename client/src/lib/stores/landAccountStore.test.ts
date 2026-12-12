import { describe, expect, it, beforeEach } from 'vitest'
import { get } from 'svelte/store'
import {
  landAccount,
  landAccountError,
  landTransferPending,
  resetLandAccount,
  type LandAccount,
} from './landAccountStore'
import { shopSession, type ShopSession } from './tradeStore'

const ALDWIN_SESSION: ShopSession = {
  merchantPlayerId: 19,
  merchantName: 'Aldwin',
  catalog: ['land_deed'],
  sellRatePercent: 0,
  priceIndexPercent: 100,
  wishlist: [],
  stock: [],
  buyback: [],
}

const ACCOUNT_STATE: LandAccount = {
  merchant_player_id: 19,
  treasury: 25000,
  plots: 2,
  monthly_tax: 20000,
  next_tax: 20000,
  next_due: { year: 3, month: 4, day: 1 },
  due_in_seconds: 36000,
  missed: 0,
  recovery_cost: 0,
  free_months: 0,
  error: null,
}

describe('landAccountStore', () => {
  beforeEach(() => {
    shopSession.set(null)
    resetLandAccount()
  })

  it('keeps account state across repeated ShopState for the same registrar and clears on close or switch', () => {
    shopSession.set(ALDWIN_SESSION)
    landAccount.set(ACCOUNT_STATE)
    landAccountError.set('Insufficient gold')
    landTransferPending.set(true)

    shopSession.set({ ...ALDWIN_SESSION })
    expect(get(landAccount)).toEqual(ACCOUNT_STATE)
    expect(get(landAccountError)).toBe('Insufficient gold')
    expect(get(landTransferPending)).toBe(true)

    shopSession.set({
      ...ALDWIN_SESSION,
      merchantPlayerId: 20,
      merchantName: 'Rica',
    })
    expect(get(landAccount)).toBeNull()
    expect(get(landAccountError)).toBeNull()
    expect(get(landTransferPending)).toBe(false)

    shopSession.set(ALDWIN_SESSION)
    landAccount.set(ACCOUNT_STATE)
    shopSession.set(null)
    expect(get(landAccount)).toBeNull()
    expect(get(landAccountError)).toBeNull()
  })
})

import { get } from 'svelte/store'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { languagePreference, translateServerMessage } from '../i18n'
import { groundItemManager } from '../managers/groundItemManager'
import { gameStore, type LocalPlayer } from '../stores/gameStore'
import type { HandlerContext } from './handlers/context'
import { economyHandlers } from './handlers/economy'

vi.mock('./messageHandlers', () => ({
  handleServerMessage: vi.fn(),
  resetTerrainDownloads: vi.fn(),
}))

const ctx = {} as HandlerContext
const initial = get(gameStore)
const scroll = {
  instance_id: 41,
  item_def_id: 'scroll_of_enchant_armor',
  quantity: 1,
  position: { x: 2, y: 0, z: 3 },
}

beforeEach(() => {
  languagePreference.set('ko')
  gameStore.set({
    ...initial,
    currentPlayer: {
      id: 1,
      pet: { name: '보리', satiety: 120 },
    } as LocalPlayer,
  })
  economyHandlers.GroundItemAppeared({ item: scroll }, ctx)
})

afterEach(() => {
  groundItemManager.reset()
  gameStore.set(initial)
  languagePreference.set('auto')
})

it('names the fetching pet and starts its run', () => {
  economyHandlers.GroundItemRemoved(
    { instance_id: 41, picked_up_by: 1, pet_name: '보리' },
    ctx
  )
  const state = get(gameStore)
  expect(state.chatMessages.map((m) => m.text)).toEqual([
    '보리: 방어구 강화 주문서를 주웠습니다.',
  ])
  expect(state.currentPlayer?.petFetch).toMatchObject({ x: 2, z: 3 })
})

it('keeps manual pickups attributed to the owner while a pet is out', () => {
  economyHandlers.GroundItemRemoved(
    { instance_id: 41, picked_up_by: 1, pet_name: null },
    ctx
  )
  const state = get(gameStore)
  expect(state.chatMessages.at(-1)?.text).toBe(
    '나: 방어구 강화 주문서를 주웠습니다.'
  )
  expect(state.currentPlayer?.petFetch).toBeUndefined()
})

it('names another player’s pet when it takes part of a stack', () => {
  economyHandlers.GroundItemAppeared({ item: { ...scroll, quantity: 5 } }, ctx)
  economyHandlers.GroundItemQuantityChanged(
    { instance_id: 41, picked_up_by: 2, pet_name: '콩이', quantity: 3 },
    ctx
  )
  expect(get(gameStore).chatMessages.at(-1)?.text).toBe(
    '콩이: 방어구 강화 주문서 x2를 주웠습니다.'
  )
})

it('leaves the owner’s partial pickup and payout notices to the server', () => {
  const pickup = { instance_id: 41, picked_up_by: 1, pet_name: '보리' }
  economyHandlers.GroundItemAppeared({ item: { ...scroll, quantity: 5 } }, ctx)
  economyHandlers.GroundItemQuantityChanged({ ...pickup, quantity: 3 }, ctx)
  const firstFetch = get(gameStore).currentPlayer?.petFetch
  expect(firstFetch).toBeDefined()
  economyHandlers.GroundItemAppeared(
    { item: { ...scroll, item_def_id: 'coin_pile' } },
    ctx
  )
  economyHandlers.GroundItemRemoved(pickup, ctx)
  expect(get(gameStore).currentPlayer?.petFetch?.seq).toBeGreaterThan(
    firstFetch!.seq
  )
  expect(get(gameStore).chatMessages).toHaveLength(0)
})

it('names the pet in the owner’s partial pickup and coin messages', () => {
  expect(
    translateServerMessage({
      message: '',
      localization: {
        code: 'pet.partialPickup',
        params: {
          name: '보리',
          item: scroll.item_def_id,
          taken: '2',
          remaining: '3',
        },
      },
    })
  ).toBe(
    '보리: 방어구 강화 주문서 x2를 주웠습니다. 무게 한도 때문에 3개는 바닥에 남았습니다.'
  )
  expect(
    translateServerMessage({
      message: '',
      localization: {
        code: 'pet.goldPickedUp',
        params: { name: '보리', amount: '12' },
      },
    })
  ).toBe('보리: 12c를 주웠습니다.')
})

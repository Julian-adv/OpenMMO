import { get } from 'svelte/store'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { playBattleMusicOnHit } from '../managers/bgmManager'
import {
  gameStore,
  type LocalPlayer,
  type RemotePlayer,
} from '../stores/gameStore'
import { reactToMonsterBlow } from './handlers/combat'

vi.mock('../managers/bgmManager', () => ({
  playBattleMusicOnHit: vi.fn(),
}))

const initial = get(gameStore)

beforeEach(() => {
  vi.useFakeTimers()
  gameStore.set({
    ...initial,
    currentPlayer: { id: 1, health: 10 } as LocalPlayer,
    otherPlayers: new Map([[2, { id: 2, health: 10 } as RemotePlayer]]),
  })
})

afterEach(() => {
  gameStore.set(initial)
  vi.clearAllMocks()
  vi.useRealTimers()
})

it('starts battle music at the local hit impact', () => {
  reactToMonsterBlow(1, true, 2, 8, 250, false)
  vi.advanceTimersByTime(249)
  expect(playBattleMusicOnHit).not.toHaveBeenCalled()
  vi.advanceTimersByTime(1)
  expect(playBattleMusicOnHit).toHaveBeenCalledOnce()
})

it('ignores misses, zero damage and hits on other players', () => {
  reactToMonsterBlow(1, false, 0, 10, 0, false)
  reactToMonsterBlow(1, true, 0, 10, 0, false)
  reactToMonsterBlow(2, true, 2, 8, 0, false)
  expect(playBattleMusicOnHit).not.toHaveBeenCalled()
})

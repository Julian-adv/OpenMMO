import { render } from 'svelte/server'
import { get } from 'svelte/store'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import PetBubbleIcon from '../components/PetBubbleIcon.svelte'
import { gameStore, type LocalPlayer } from '../stores/gameStore'
import { petWeightWarning, resetHungerStore } from '../stores/hungerStore'
import type { HandlerContext } from './handlers/context'
import { playerHandlers } from './handlers/player'
import { socialHandlers } from './handlers/social'

vi.mock('./messageHandlers', () => ({
  handleServerMessage: vi.fn(),
  resetTerrainDownloads: vi.fn(),
}))

const ctx = {} as HandlerContext
const receive = (code: string) =>
  socialHandlers.SystemMessage({ message: code, localization: { code } }, ctx)

beforeEach(() => {
  vi.useFakeTimers()
})

afterEach(() => {
  resetHungerStore()
  vi.useRealTimers()
})

it('uses the food icon size and outline for the weight warning', () => {
  const { body } = render(PetBubbleIcon, { props: { kind: 'weight' } })
  expect(body).toContain('width="1.2em"')
  expect(body).toContain('stroke="currentColor"')
  expect(body).toContain('stroke-width="2"')
  expect(body).toContain('stroke-linejoin="round"')
  expect(body.replace(/<[^>]*>/g, '').trim()).toBe('')
})

it('shows the same four-second warning whether wet or dry', () => {
  receive('server.tooHeavy')
  expect(get(petWeightWarning)).toBe(false)
  receive('pet.tooHeavy')
  expect(get(petWeightWarning)).toBe(true)
  vi.advanceTimersByTime(2000)
  receive('pet.tooHeavyWet')
  vi.advanceTimersByTime(3999)
  expect(get(petWeightWarning)).toBe(true)
  vi.advanceTimersByTime(1)
  expect(get(petWeightWarning)).toBe(false)
})

it('clears the warning only when the local pet changes', () => {
  const state = get(gameStore)
  const pet = { kind: 'kitten', name: 'Pip', satiety: 55, hungry_seconds: 0 }
  gameStore.set({ ...state, currentPlayer: { id: 1, pet } as LocalPlayer })
  try {
    receive('pet.tooHeavyWet')
    playerHandlers.PlayerPetChanged({ player_id: 2, pet: null }, ctx)
    expect(get(petWeightWarning)).toBe(true)
    playerHandlers.PlayerPetChanged(
      { player_id: 1, pet: { ...pet, satiety: 54 } },
      ctx
    )
    expect(get(petWeightWarning)).toBe(false)
  } finally {
    gameStore.set(state)
  }
})

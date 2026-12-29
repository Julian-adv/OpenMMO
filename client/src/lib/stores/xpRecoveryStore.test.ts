import { get } from 'svelte/store'
import { expect, it, vi } from 'vitest'
import {
  recoveryMsLeft,
  resetXpRecoveryStore,
  setXpRecovery,
  xpRecovery,
} from './xpRecoveryStore'

it('switches from the soup deadline to the current recovery estimate', () => {
  vi.useFakeTimers()
  let left = 0
  const unsubscribe = recoveryMsLeft.subscribe((ms) => (left = ms))
  try {
    setXpRecovery(648, 0, 0, 0)
    expect(left).toBe(0)
    setXpRecovery(648, 600, 0, 0)
    vi.advanceTimersByTime(3000)
    expect(left).toBe(597000)
    setXpRecovery(0, 0, 648, 300)
    expect(get(xpRecovery)?.active).toBe(true)
    vi.advanceTimersByTime(1000)
    expect(left).toBe(299000)
    setXpRecovery(0, 0, 500, 358)
    expect(get(xpRecovery)?.amount).toBe(500)
    expect(left).toBe(358000)
    vi.advanceTimersByTime(358000)
    expect(left).toBe(0)
    expect(vi.getTimerCount()).toBe(0)
    setXpRecovery(0, 0, 0, 0)
    expect(left).toBe(0)
    expect(vi.getTimerCount()).toBe(0)
  } finally {
    unsubscribe()
    resetXpRecoveryStore()
    vi.useRealTimers()
  }
})

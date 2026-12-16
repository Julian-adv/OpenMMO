import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { get } from 'svelte/store'

describe('alwaysRun preference', () => {
  const storage = new Map<string, string>()

  beforeEach(() => {
    vi.resetModules()
    storage.clear()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
    })
  })

  afterEach(() => vi.unstubAllGlobals())

  it('defaults to enabled and lets Shift invert sprinting', async () => {
    const { alwaysRun, sprintRequested } = await import('./movementSettings')
    expect(get(alwaysRun)).toBe(true)
    expect(sprintRequested(false)).toBe(true)
    expect(sprintRequested(true)).toBe(false)

    alwaysRun.set(false)
    expect(sprintRequested(false)).toBe(false)
    expect(sprintRequested(true)).toBe(true)
  })
})

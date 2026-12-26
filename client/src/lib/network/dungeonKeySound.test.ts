import { beforeEach, describe, expect, it, vi } from 'vitest'

const playPropSound = vi.hoisted(() => vi.fn())
vi.mock('../managers/sfxManager', async (original) => ({
  ...(await original<typeof import('../managers/sfxManager')>()),
  playPropSound,
}))
// Breaks the handlers -> socket -> handlers import cycle.
vi.mock('./messageHandlers', () => ({
  handleServerMessage: vi.fn(),
  resetTerrainDownloads: vi.fn(),
}))

import type { HandlerContext } from './handlers/context'
import { socialHandlers } from './handlers/social'

const receive = (code: string, params: Record<string, string>) =>
  socialHandlers.SystemMessage(
    { message: 'text', localization: { code, params } },
    {} as HandlerContext
  )

describe('dungeon key sound', () => {
  beforeEach(() => playPropSound.mockClear())

  it('plays when a key goes into the bag', () => {
    receive('server.dungeonKeyFound', { item: 'old_crypt_key_5' })
    expect(playPropSound.mock.calls).toEqual([['keyDrop']])
  })

  it('stays quiet for other system messages', () => {
    receive('server.goldPickedUp', { amount: '10' })
    expect(playPropSound).not.toHaveBeenCalled()
  })
})

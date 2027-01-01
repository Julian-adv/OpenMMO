import { readFileSync } from 'node:fs'
import {
  afterEach,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from 'vitest'
import { initSharedWasm } from '../utils/ability.fixture'
import { battle_hymn_stats } from '../wasm/onlinerpg_shared'
import {
  BATTLE_HYMN_TUNES,
  cancelPendingFishingSounds,
  playBattleHymn,
  stopBattleHymn,
  playDungeonDripSound,
  playFishingSound,
  preloadAbilitySounds,
  preloadDungeonSounds,
  preloadMonsterSound,
  playMonsterSound,
  playPetCall,
  playWolfHowl,
  sfxMuted,
  sfxVolume,
  stopDungeonDripSounds,
} from './sfxManager'

// Audio pools persist across tests; playback counts do not.
let plays = new Map<string, number>()
let playbacks: { audio: FakeAudio; volume: number; rate: number }[] = []
const loadedUrls: string[] = []

class FakeAudio {
  preload = ''
  onended?: () => void
  volume = 1
  currentTime = 0
  playbackRate = 1
  paused = true
  constructor(public url: string) {}
  load() {
    loadedUrls.push(this.url)
  }
  play() {
    this.paused = false
    playbacks.push({
      audio: this,
      volume: this.volume,
      rate: this.playbackRate,
    })
    plays.set(this.url, (plays.get(this.url) ?? 0) + 1)
    return Promise.resolve()
  }
  pause() {
    this.paused = true
  }
}

function playedCount(urlPart: string) {
  let sum = 0
  for (const [url, count] of plays) {
    if (url.includes(urlPart)) sum += count
  }
  return sum
}

describe('delayed fishing sounds', () => {
  beforeEach(() => {
    plays = new Map()
    vi.useFakeTimers()
    vi.stubGlobal('Audio', FakeAudio)
    vi.stubGlobal('window', {
      setTimeout: setTimeout.bind(globalThis),
      clearTimeout: clearTimeout.bind(globalThis),
    })
  })

  afterEach(() => {
    cancelPendingFishingSounds()
    vi.unstubAllGlobals()
    vi.useRealTimers()
  })

  it('a delayed splash plays once the flight time elapses', () => {
    playFishingSound('splash', 1400)

    expect(playedCount('splash')).toBe(0)
    vi.advanceTimersByTime(1400)
    expect(playedCount('splash')).toBe(1)
  })

  it('cancels every pending timer, whoosh included, when aborted inside the swing delay', () => {
    playFishingSound('cast', 200)
    playFishingSound('splash', 1400)

    cancelPendingFishingSounds()

    vi.advanceTimersByTime(5000)
    expect(playedCount('cast')).toBe(0)
    expect(playedCount('splash')).toBe(0)
  })

  it('cancel does not touch sounds that already played', () => {
    playFishingSound('splash', 1400)
    vi.advanceTimersByTime(1400)

    cancelPendingFishingSounds()

    expect(playedCount('splash')).toBe(1)
  })

  it('immediate sounds are unaffected by a pending-timer cancel', () => {
    cancelPendingFishingSounds()
    playFishingSound('plop')

    expect(playedCount('plop')).toBe(1)
  })
})

describe('dungeon drip audio', () => {
  beforeEach(() => {
    playbacks = []
    vi.stubGlobal('Audio', FakeAudio)
    sfxVolume.set(0.5)
    sfxMuted.set(false)
  })

  afterEach(() => {
    stopDungeonDripSounds()
    sfxVolume.set(0.5)
    sfxMuted.set(false)
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('preloads both variants without playing them or recreating their pools', () => {
    preloadDungeonSounds()
    for (const url of [
      '/sounds/dungeon-drip.ogg',
      '/sounds/dungeon-drip-2.ogg',
    ]) {
      expect(loadedUrls.filter((loaded) => loaded === url)).toHaveLength(4)
    }
    expect(playbacks).toHaveLength(0)

    const loadCount = loadedUrls.length
    preloadDungeonSounds()
    expect(loadedUrls).toHaveLength(loadCount)
  })

  it('randomly chooses either recording on each impact, including repeats', () => {
    vi.spyOn(Math, 'random')
      .mockReturnValueOnce(0)
      .mockReturnValueOnce(0.5)
      .mockReturnValueOnce(0.9999)

    for (let i = 0; i < 3; i++) playDungeonDripSound(0, 1.5)

    expect(playbacks.map(({ audio }) => audio.url)).toEqual([
      '/sounds/dungeon-drip.ogg',
      '/sounds/dungeon-drip-2.ogg',
      '/sounds/dungeon-drip-2.ogg',
    ])
    expect(playbacks.map(({ volume }) => volume)).toEqual([0.35, 0.35, 0.35])
  })

  it('fades with distance and skips drops outside hearing range', () => {
    playDungeonDripSound(0, 1.5)
    playDungeonDripSound(5, 1.5)
    playDungeonDripSound(10, 1.5)
    playDungeonDripSound(25, 1.5)
    expect(playbacks).toHaveLength(2)
    expect(playbacks[0].volume).toBeCloseTo(0.35)
    expect(playbacks[1].volume).toBeCloseTo(playbacks[0].volume / 4)
  })

  it('honors the SFX volume and mute settings', () => {
    sfxMuted.set(true)
    playDungeonDripSound(0, 1)
    sfxMuted.set(false)
    sfxVolume.set(0)
    playDungeonDripSound(0, 1)
    expect(playbacks).toHaveLength(0)
    sfxVolume.set(0.2)
    playDungeonDripSound(0, 1)
    expect(playbacks[0].volume).toBeCloseTo(0.14)
  })

  it('varies the pitch between puddles', () => {
    playDungeonDripSound(0, 1.1)
    playDungeonDripSound(0, 1.9)
    expect(playbacks[0].rate).not.toBe(playbacks[1].rate)
  })

  it('stops both drip variants on floor exit without stopping other effects', () => {
    vi.spyOn(Math, 'random').mockReturnValueOnce(0).mockReturnValueOnce(0.9)
    playDungeonDripSound(0, 1)
    playDungeonDripSound(0, 1)
    playFishingSound('plop')
    stopDungeonDripSounds()
    expect(playbacks[0].audio.paused).toBe(true)
    expect(playbacks[1].audio.paused).toBe(true)
    expect(playbacks[2].audio.paused).toBe(false)
  })
})

describe('battle hymn marches', () => {
  beforeAll(initSharedWasm)

  beforeEach(() => {
    playbacks = []
    vi.stubGlobal('Audio', FakeAudio)
    sfxVolume.set(1)
    sfxMuted.set(false)
  })

  afterEach(() => {
    stopBattleHymn(7)
    stopBattleHymn(8)
    vi.unstubAllGlobals()
  })

  it('holds a march file for every tune the server can pick', () => {
    const { tunes } = battle_hymn_stats() as { tunes: number }
    expect(BATTLE_HYMN_TUNES).toHaveLength(tunes)
    for (const url of BATTLE_HYMN_TUNES)
      expect(
        readFileSync(new URL(`../../../public${url}`, import.meta.url)).length
      ).toBeGreaterThan(0)
  })

  it('plays the picked tune per bard and stops only that bard', () => {
    expect(playBattleHymn(7, 2, 0.5)).toBe(true)
    expect(playBattleHymn(8, 0, 1)).toBe(true)
    expect(playbacks[0].audio.url).toContain('battle-hymn-3.ogg')
    expect(playbacks[0].volume).toBeCloseTo(0.225)
    expect(stopBattleHymn(7)).toBe(true)
    expect(playbacks[0].audio.paused).toBe(true)
    expect(playbacks[1].audio.paused).toBe(false)
    expect(stopBattleHymn(7)).toBe(false)
  })

  it('stays silent when effects are muted', () => {
    sfxMuted.set(true)
    expect(playBattleHymn(7, 0, 1)).toBe(false)
    expect(playbacks).toHaveLength(0)
  })
})

describe('muted SFX deferral', () => {
  beforeEach(() => {
    playbacks = []
    loadedUrls.length = 0
    vi.stubGlobal('Audio', FakeAudio)
    sfxVolume.set(0.5)
    sfxMuted.set(true)
  })

  afterEach(() => {
    sfxVolume.set(0.5)
    sfxMuted.set(false)
    vi.unstubAllGlobals()
  })

  it('limits nearby pet calls but lets each visible pet alert play', () => {
    vi.useFakeTimers()
    try {
      playPetCall('puppy', 0)
      playPetCall('kitten', 'alert')
      sfxMuted.set(false)
      playPetCall('kitten', 12)
      vi.stubGlobal('document', { hidden: true })
      playPetCall('crow', 0)
      playPetCall('puppy', 'alert')
      expect(loadedUrls).toHaveLength(0)

      vi.stubGlobal('document', { hidden: false })
      playPetCall('kitten', 6)
      expect(playbacks[0].volume).toBeCloseTo(0.35 * 0.5 * 0.25)
      vi.advanceTimersByTime(11_999)
      playPetCall('puppy', 0)
      expect(playbacks).toHaveLength(1)
      vi.advanceTimersByTime(1)
      playPetCall('puppy', 0)
      vi.advanceTimersByTime(4_000)
      playPetCall('crow', 'alert')
      vi.advanceTimersByTime(4_000)
      playPetCall('kitten', 'alert')
      vi.advanceTimersByTime(4_000)
      playPetCall('puppy', 1)
      expect(playbacks.map(({ audio }) => audio.url)).toEqual([
        '/sounds/pet-kitten.ogg',
        '/sounds/pet-puppy.ogg',
        '/sounds/pet-crow.ogg',
        '/sounds/pet-kitten.ogg',
      ])
      expect(playbacks[2].volume).toBeCloseTo(0.35 * 0.5)
    } finally {
      vi.useRealTimers()
    }
  })

  it('attenuates wolf howls and lets a call finish before playing another', () => {
    playWolfHowl(1)
    sfxMuted.set(false)
    playWolfHowl(0)
    vi.stubGlobal('document', { hidden: true })
    playWolfHowl(1)
    expect(playbacks).toHaveLength(0)

    vi.stubGlobal('document', { hidden: false })
    playWolfHowl(0.4)
    playWolfHowl(1)
    expect(playbacks).toHaveLength(1)
    expect(playbacks[0].audio.url).toContain('/sounds/wolf-howl.ogg')
    expect(playbacks[0].volume).toBeCloseTo(0.55 * 0.5 * 0.4)
    playbacks[0].audio.onended?.()
    playWolfHowl(1)
    expect(playbacks).toHaveLength(2)
    sfxMuted.set(true)
    expect(playbacks[1].audio.paused).toBe(true)
  })

  it('skips loading audio pools while muted and flushes on unmute', () => {
    preloadAbilitySounds()
    playMonsterSound('/sounds/deferred-monster-test.ogg')
    expect(loadedUrls).toHaveLength(0)
    expect(playbacks).toHaveLength(0)

    sfxMuted.set(false)
    expect(loadedUrls).toContain('/sounds/guardian-ward.ogg')
    expect(loadedUrls).toContain('/sounds/healing-prayer.ogg')
    expect(loadedUrls).not.toContain('/sounds/deferred-monster-test.ogg')

    playMonsterSound('/sounds/deferred-monster-test.ogg')
    expect(loadedUrls).toContain('/sounds/deferred-monster-test.ogg')
    expect(playbacks).toHaveLength(1)
  })

  it('skips preloading when volume is zero and loads once raised', () => {
    sfxMuted.set(false)
    sfxVolume.set(0)
    loadedUrls.length = 0

    preloadMonsterSound('/sounds/volume-zero-test.ogg')
    expect(loadedUrls).toHaveLength(0)

    sfxVolume.set(0.4)
    expect(loadedUrls).toContain('/sounds/volume-zero-test.ogg')
  })

  it('initializes cleanly when Audio is already defined at module load', async () => {
    vi.resetModules()
    const fresh = await import('./sfxManager')
    expect(fresh.getSfxMultiplier()).toBeGreaterThan(0)
  })
})

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { BGM_TRACKS } from '../data/bgmTracks'

type Bgm = typeof import('./bgmManager')

class FakeAudio {
  static created: FakeAudio[] = []
  src = ''
  loop = false
  muted = false
  volume = 1
  currentTime = 0
  paused = true
  ended = false
  dataset: Record<string, string> = {}
  play = vi.fn(() => {
    this.paused = false
    return Promise.resolve()
  })
  pause = vi.fn(() => {
    this.paused = true
  })
  addEventListener = vi.fn()
  removeEventListener = vi.fn()
  removeAttribute = vi.fn((name: string) => {
    if (name === 'src') this.src = ''
  })
  load = vi.fn()
  constructor() {
    FakeAudio.created.push(this)
  }
}

let bgm: Bgm
let fetchMock: ReturnType<typeof vi.fn>

const flush = () => new Promise((r) => setTimeout(r, 0))

async function restartAfterBattleFade(battle: FakeAudio) {
  vi.useFakeTimers()
  bgm.stopBattleMusic()
  await vi.advanceTimersByTimeAsync(9000)
  expect(battle.paused).toBe(true)
  bgm.startBattleMusic()
  await vi.advanceTimersByTimeAsync(0)
}

function deferSuccessfulFetch() {
  let resolveFetch!: (value: unknown) => void
  fetchMock.mockImplementationOnce(
    () => new Promise((resolve) => (resolveFetch = resolve))
  )
  return () => resolveFetch({ ok: true, blob: async () => new Blob(['x']) })
}

beforeEach(async () => {
  vi.resetModules()
  FakeAudio.created = []
  fetchMock = vi.fn(async () => ({
    ok: true,
    blob: async () => new Blob(['x']),
  }))
  vi.stubGlobal('fetch', fetchMock)
  vi.stubGlobal('Audio', FakeAudio)
  vi.stubGlobal('localStorage', undefined)
  let n = 0
  vi.spyOn(URL, 'createObjectURL').mockImplementation(() => `blob:test/${++n}`)
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {})
  bgm = await import('./bgmManager')
})

afterEach(() => {
  bgm.disposeBgm()
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('bgmManager fetches tracks whole and plays them from a blob', () => {
  it('playlist track is fetched, then played from an object URL', async () => {
    bgm.startBgm()
    await flush()
    const el = FakeAudio.created[0]
    expect(fetchMock).toHaveBeenCalledTimes(1)
    expect(String(fetchMock.mock.calls[0][0])).toMatch(/\/bgm\//)
    expect(el.src).toBe('blob:test/1')
    expect(el.play).toHaveBeenCalled()
  })

  it('falls back to the direct URL when the fetch fails', async () => {
    fetchMock.mockRejectedValueOnce(new Error('offline'))
    bgm.startBgm()
    await flush()
    expect(FakeAudio.created[0].src).toMatch(/\/bgm\//)
    expect(FakeAudio.created[0].play).toHaveBeenCalled()
  })

  it('battle track is fetched into the one battle element and played', async () => {
    bgm.startBattleMusic()
    await flush()
    const battle = FakeAudio.created.find((a) => a.loop)!
    expect(battle.src).toBe('blob:test/1')
    expect(battle.play).toHaveBeenCalledTimes(1)
  })

  it.each([2000, 6500])(
    'keeps the battle track playing when combat resumes after %i ms',
    async (delay) => {
      bgm.startBattleMusic()
      await flush()
      const battle = FakeAudio.created[0]
      const src = battle.src
      const volume = battle.volume
      vi.useFakeTimers()

      bgm.stopBattleMusic()
      await vi.advanceTimersByTimeAsync(delay)
      if (delay > 5000) expect(battle.volume).toBeLessThan(volume)
      bgm.startBattleMusic()
      expect(battle.volume).toBe(volume)
      await vi.advanceTimersByTimeAsync(9000)

      expect(battle.paused).toBe(false)
      expect(battle.pause).not.toHaveBeenCalled()
      expect(battle.play).toHaveBeenCalledTimes(1)
      expect(battle.src).toBe(src)
      expect(fetchMock).toHaveBeenCalledTimes(1)
    }
  )

  it('loads a fresh battle track after the previous one fades out', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0)
    bgm.startBattleMusic()
    await flush()
    const battle = FakeAudio.created[0]
    const firstSrc = battle.src

    await restartAfterBattleFade(battle)

    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(fetchMock.mock.calls[1][0]).toBe(fetchMock.mock.calls[0][0])
    expect(battle.src).not.toBe(firstSrc)
    expect(URL.revokeObjectURL).toHaveBeenCalledWith(firstSrc)
    expect(battle.play).toHaveBeenCalledTimes(2)
  })

  it('does not let an earlier battle download replace the current playback', async () => {
    vi.spyOn(Math, 'random').mockReturnValue(0)
    const completeFetch = deferSuccessfulFetch()
    bgm.startBattleMusic()
    bgm.stopBattleMusic()
    bgm.startBattleMusic()
    expect(fetchMock).toHaveBeenCalledTimes(2)
    await flush()
    const currentSrc = FakeAudio.created[0].src

    completeFetch()
    await flush()
    expect(FakeAudio.created[0].play).toHaveBeenCalledTimes(1)
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test/2')
    expect(FakeAudio.created[0].src).toBe(currentSrc)
  })

  it.each(['mute', 'zero volume'])(
    'defers playlist and battle downloads during %s, then starts the battle track',
    async (setting) => {
      if (setting === 'mute') bgm.bgmMuted.set(true)
      else bgm.bgmVolume.set(0)
      bgm.startBgm()
      bgm.startBattleMusic()
      await flush()
      expect(fetchMock).not.toHaveBeenCalled()
      const battle = FakeAudio.created[0]
      expect(battle.play).not.toHaveBeenCalled()

      if (setting === 'mute') bgm.bgmMuted.set(false)
      else bgm.bgmVolume.set(0.5)
      await flush()
      expect(fetchMock).toHaveBeenCalledTimes(1)
      expect(battle.src).toMatch(/^blob:/)
      expect(battle.play).toHaveBeenCalledTimes(1)
      expect(battle.muted).toBe(false)
    }
  )

  it('keeps downloads deferred when unmuted at zero volume', async () => {
    bgm.bgmMuted.set(true)
    bgm.bgmVolume.set(0)
    bgm.startBattleMusic()
    bgm.bgmMuted.set(false)
    await flush()
    expect(fetchMock).not.toHaveBeenCalled()
  })

  it('releases a download completed while muted and fetches again on unmute', async () => {
    const completeFetch = deferSuccessfulFetch()
    bgm.startBattleMusic()
    bgm.bgmMuted.set(true)
    completeFetch()
    await flush()
    const battle = FakeAudio.created[0]
    expect(battle.play).not.toHaveBeenCalled()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test/1')

    bgm.bgmMuted.set(false)
    await flush()
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(battle.play).toHaveBeenCalledTimes(1)
  })

  it('loads the newly selected battle track after a muted battle transition', async () => {
    const random = vi.spyOn(Math, 'random').mockReturnValue(0)
    bgm.startBattleMusic()
    await flush()
    bgm.bgmMuted.set(true)
    bgm.stopBattleMusic()
    random.mockReturnValue(0.2)
    bgm.startBattleMusic()
    await flush()
    expect(fetchMock).toHaveBeenCalledTimes(1)
    expect(FakeAudio.created[0].src).toBe('')

    bgm.bgmMuted.set(false)
    await flush()
    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(fetchMock.mock.calls[1][0]).not.toBe(fetchMock.mock.calls[0][0])
    expect(FakeAudio.created[0].dataset.trackName).toBe('Blood and Bronze (1)')
  })

  it.each(['network', 'http'])(
    'retries battle downloads after a %s failure',
    async (failure) => {
      vi.spyOn(Math, 'random').mockReturnValue(0)
      if (failure === 'network')
        fetchMock.mockRejectedValueOnce(new Error('offline'))
      else fetchMock.mockResolvedValueOnce({ ok: false })
      bgm.startBattleMusic()
      await flush()
      const battle = FakeAudio.created[0]
      expect(battle.src).toMatch(/\/bgm\//)

      await restartAfterBattleFade(battle)

      expect(fetchMock).toHaveBeenCalledTimes(2)
      expect(battle.src).toMatch(/^blob:/)
    }
  )

  it('a fetch that finishes after battle music took over does not play', async () => {
    const completeFetch = deferSuccessfulFetch()
    bgm.startBgm()
    const playlistEl = FakeAudio.created[0]
    bgm.startBattleMusic()
    completeFetch()
    await flush()
    expect(playlistEl.src).toBe('')
    expect(playlistEl.play).not.toHaveBeenCalled()
    const battleSrc = FakeAudio.created.find((el) => el.loop)!.src
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(1)
    expect(URL.revokeObjectURL).not.toHaveBeenCalledWith(battleSrc)
  })

  it('releases the finished track blob before the quiet gap', async () => {
    bgm.startBgm()
    await flush()
    const el = FakeAudio.created[0]
    const ended = el.addEventListener.mock.calls.find(
      (c) => c[0] === 'ended'
    )![1]
    ended()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test/1')
    expect(el.removeAttribute).toHaveBeenCalledWith('src')
  })

  it('joins a performance mid-track from a blob, seeking past the download', async () => {
    vi.spyOn(performance, 'now').mockReturnValue(1000)
    bgm.playPerformance(BGM_TRACKS[0], undefined, 30)
    await flush()
    const el = FakeAudio.created[0]
    expect(fetchMock).toHaveBeenCalledTimes(1)
    expect(el.src).toBe('blob:test/1')

    vi.spyOn(performance, 'now').mockReturnValue(3000)
    const metadata = el.addEventListener.mock.calls.find(
      (c) => c[0] === 'loadedmetadata'
    )![1]
    metadata()
    expect(el.currentTime).toBe(32)
  })

  it('disposes playlist, battle, and performance audio before module replacement', async () => {
    bgm.startBgm()
    await flush()
    bgm.playPerformance(BGM_TRACKS[0])
    await flush()
    bgm.startBattleMusic()
    await flush()
    const elements = [...FakeAudio.created]
    const sources = elements.map((el) => el.src)

    bgm.disposeBgm()

    for (const el of elements) {
      expect(el.paused).toBe(true)
      expect(el.removeAttribute).toHaveBeenCalledWith('src')
    }
    for (const src of sources) {
      expect(URL.revokeObjectURL).toHaveBeenCalledWith(src)
    }
    vi.resetModules()
    bgm = await import('./bgmManager')
    bgm.startBgm()
    await flush()
    expect(FakeAudio.created.filter((el) => !el.paused)).toHaveLength(1)
  })

  it.each(['startBgm', 'startBattleMusic'] as const)(
    'does not play a pending %s download after disposal',
    async (start) => {
      const completeFetch = deferSuccessfulFetch()
      bgm[start]()
      const el = FakeAudio.created[0]
      bgm.disposeBgm()
      completeFetch()
      await flush()

      expect(el.play).not.toHaveBeenCalled()
      expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:test/1')
    }
  )

  it('cancels fades, delayed playback, and settings subscriptions on disposal', async () => {
    bgm.startBgm()
    await flush()
    bgm.startBattleMusic()
    await flush()
    vi.useFakeTimers()
    bgm.stopBattleMusic()
    bgm.holdLiveInstrumentQuiet()
    bgm.bgmVolume.set(0.5)
    const playCounts = FakeAudio.created.map((el) => el.play.mock.calls.length)

    bgm.disposeBgm()
    bgm.bgmVolume.set(0.8)
    bgm.bgmMuted.set(true)
    bgm.bgmMuted.set(false)
    expect(vi.getTimerCount()).toBe(0)
    await vi.runAllTimersAsync()
    expect(FakeAudio.created.map((el) => el.play.mock.calls.length)).toEqual(
      playCounts
    )
  })
})

describe('battle music on hit', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })

  it('fades after the last hit without restarting the track', async () => {
    bgm.playBattleMusicOnHit()
    await vi.advanceTimersByTimeAsync(4000)
    const battle = FakeAudio.created[0]
    expect(battle.play).toHaveBeenCalledOnce()
    const volume = battle.volume

    bgm.playBattleMusicOnHit()
    await vi.advanceTimersByTimeAsync(4500)
    expect(battle.paused).toBe(false)
    expect(battle.volume).toBe(volume)
    expect(fetchMock).toHaveBeenCalledOnce()
    await vi.advanceTimersByTimeAsync(4000)
    expect(battle.paused).toBe(true)
  })

  it('keeps playing while fighting back', async () => {
    bgm.playBattleMusicOnHit()
    await vi.advanceTimersByTimeAsync(1000)
    bgm.startBattleMusic()
    bgm.playBattleMusicOnHit()
    await vi.advanceTimersByTimeAsync(9000)
    const battle = FakeAudio.created[0]
    expect(battle.paused).toBe(false)
    expect(battle.play).toHaveBeenCalledOnce()

    bgm.stopBattleMusic()
    await vi.advanceTimersByTimeAsync(9000)
    expect(battle.paused).toBe(true)
  })

  it('respects the setting during the hit window', async () => {
    bgm.battleMusicEnabled.set(false)
    bgm.playBattleMusicOnHit()
    expect(fetchMock).not.toHaveBeenCalled()
    bgm.battleMusicEnabled.set(true)
    await vi.advanceTimersByTimeAsync(0)
    expect(FakeAudio.created[0].play).toHaveBeenCalledOnce()
  })
})

describe('battle music setting', () => {
  it('keeps the playlist and a nearby performance playing through combat when off', async () => {
    bgm.battleMusicEnabled.set(false)
    bgm.startBgm()
    await flush()
    const playlist = FakeAudio.created[0]
    bgm.playPerformance(BGM_TRACKS[0])
    await flush()
    const performance = FakeAudio.created[1]

    bgm.startBattleMusic()
    await flush()

    expect(FakeAudio.created.some((el) => el.loop)).toBe(false)
    expect(performance.paused).toBe(false)
    expect(playlist.pause).toHaveBeenCalledTimes(1)
  })

  it('still ends our own performance when combat starts with it off', async () => {
    bgm.battleMusicEnabled.set(false)
    const onEnded = vi.fn()
    bgm.playPerformance(BGM_TRACKS[0], onEnded)
    await flush()

    bgm.startBattleMusic()
    expect(onEnded).toHaveBeenCalledTimes(1)
  })

  it('switching it off mid-fight fades battle music and resumes the playlist', async () => {
    bgm.startBgm()
    await flush()
    const playlist = FakeAudio.created[0]
    bgm.startBattleMusic()
    await flush()
    const battle = FakeAudio.created.find((el) => el.loop)!
    vi.useFakeTimers()

    bgm.battleMusicEnabled.set(false)
    await vi.advanceTimersByTimeAsync(3500)

    expect(battle.paused).toBe(true)
    expect(playlist.paused).toBe(false)
  })

  it('switching it on mid-fight starts battle music', async () => {
    bgm.battleMusicEnabled.set(false)
    bgm.startBattleMusic()
    bgm.battleMusicEnabled.set(true)
    await flush()

    const battle = FakeAudio.created.find((el) => el.loop)!
    expect(battle.play).toHaveBeenCalledTimes(1)
  })

  it('switching it on outside combat plays nothing new', async () => {
    bgm.battleMusicEnabled.set(false)
    bgm.startBattleMusic()
    bgm.stopBattleMusic()
    bgm.battleMusicEnabled.set(true)
    await flush()

    expect(FakeAudio.created.some((el) => el.loop)).toBe(false)
  })
})

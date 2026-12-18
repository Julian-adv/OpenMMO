import { afterEach, expect, it, vi } from 'vitest'
import { SoundPool } from './soundPool'

const buffer = {} as AudioBuffer
const decode = vi.fn(async () => buffer)
const makeSource = () => ({
  buffer: null,
  playbackRate: { value: 0 },
  loop: false,
  connect: vi.fn(),
  disconnect: vi.fn(),
  start: vi.fn(),
  stop: vi.fn(),
  onended: null as (() => void) | null,
})
const createSource = vi.fn(makeSource)
const createGain = vi.fn(() => ({
  gain: { value: 0 },
  connect: vi.fn(),
  disconnect: vi.fn(),
}))

let state = 'running'
const resumes: (() => void)[] = []

function setup() {
  vi.stubGlobal('window', new EventTarget())
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(new ArrayBuffer(4)))
  )
  vi.stubGlobal(
    'AudioContext',
    class {
      get state() {
        return state
      }
      resume = () =>
        new Promise<void>((resolve) => {
          resumes.push(resolve)
        })
      decodeAudioData = decode
      createBufferSource = createSource
      createGain = createGain
    }
  )
  return new SoundPool('/sounds/goblin-death.ogg', 2)
}

afterEach(() => {
  state = 'running'
  vi.useRealTimers()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})

it('shares a decoded clip between hits and limits concurrent voices', async () => {
  const pool = setup()
  const first = pool.play(0.3, 0.9, false)
  const second = pool.play(0.5, 1, true)
  await vi.waitFor(() => expect(createSource).toHaveBeenCalledTimes(2))
  expect(fetch).toHaveBeenCalledOnce()
  expect(decode).toHaveBeenCalledOnce()
  const [a, b] = createSource.mock.results.map((r) => r.value)
  expect(a.buffer).toBe(buffer)
  expect(b.buffer).toBe(buffer)
  expect(a.playbackRate.value).toBe(0.9)
  expect(createGain.mock.results[0].value.gain.value).toBe(0.3)
  expect(b.loop).toBe(true)
  const third = pool.play(0.5, 1, false)
  expect(a.stop).toHaveBeenCalledOnce()
  expect(first.playing).toBe(false)
  a.onended()
  expect(third.playing).toBe(true)
  b.onended()
  expect(second.playing).toBe(false)
  pool.stopAll()
  expect(third.playing).toBe(false)
})

it('does not replay stopped voices when a pending decode finishes', async () => {
  const pool = setup()
  pool.play(0.5, 1, true)
  pool.stopAll()
  pool.play(0.25, 1, false)
  await vi.waitFor(() => expect(createSource).toHaveBeenCalledOnce())
  expect(createSource.mock.results[0].value.loop).toBe(false)
})

it('falls back to media elements for unsupported codecs', async () => {
  decode.mockRejectedValueOnce(new Error('unsupported'))
  const play = vi.fn(async () => {})
  vi.stubGlobal(
    'Audio',
    class {
      load = vi.fn()
      play = play
    }
  )
  const pool = setup()
  pool.play(0.4, 1, false)
  await vi.waitFor(() => expect(play).toHaveBeenCalledOnce())
})

it('drops one-shots that waited too long on a suspended context and keeps loops', async () => {
  const ready = setup()
  ready.play(0.5, 1, false)
  await vi.waitFor(() => expect(createSource).toHaveBeenCalledOnce())
  createSource.mockClear()
  state = 'suspended'
  let now = 1000
  vi.spyOn(performance, 'now').mockImplementation(() => now)
  const stale = ready.play(0.5, 1, false)
  const loop = ready.play(0.5, 1, true)
  expect(createSource).not.toHaveBeenCalled()
  now += 5000
  state = 'running'
  for (const resolve of resumes.splice(0)) resolve()
  await vi.waitFor(() => expect(createSource).toHaveBeenCalledOnce())
  expect(stale.playing).toBe(false)
  expect(loop.playing).toBe(true)
  expect(createSource.mock.results[0].value.loop).toBe(true)
})

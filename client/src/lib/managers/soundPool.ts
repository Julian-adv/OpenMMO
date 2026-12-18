import { assetUrl } from '../utils/assetUrl'

let context: AudioContext | null | undefined
const unlockEvents = ['pointerdown', 'keydown', 'touchend']
const MAX_RESUME_LATE_MS = 150

function resume() {
  if (context && context.state !== 'running')
    void context.resume().catch(() => {})
}

function getContext() {
  if (context !== undefined) return context
  if (typeof AudioContext === 'undefined') return null
  try {
    context = new AudioContext()
  } catch {
    context = null
    return null
  }
  for (const event of unlockEvents) window.addEventListener(event, resume)
  import.meta.hot?.dispose(() => {
    for (const event of unlockEvents) window.removeEventListener(event, resume)
    void context?.close().catch(() => {})
  })
  return context
}

async function decode(ctx: AudioContext, url: string) {
  const response = await fetch(url)
  if (!response.ok) throw new Error(String(response.status))
  return ctx.decodeAudioData(await response.arrayBuffer())
}

export interface SoundVoice {
  playing: boolean
  stop(): void
}

// Seeking media elements during combat can stall Safari's WebGPU presentation.
export class SoundPool {
  private readonly voices: (SoundVoice | undefined)[]
  private readonly ctx = getContext()
  private readonly loading?: Promise<void>
  private index = 0
  private elements?: HTMLAudioElement[]
  private buffer?: AudioBuffer

  constructor(url: string, size: number) {
    this.voices = new Array(size)
    const path = assetUrl(url)
    const fallback = () => {
      this.elements = Array.from({ length: size }, () => {
        const audio = new Audio(path)
        audio.preload = 'auto'
        audio.load()
        return audio
      })
    }
    if (this.ctx) {
      this.loading = decode(this.ctx, path).then((buffer) => {
        this.buffer = buffer
      }, fallback)
    } else fallback()
  }

  play(volume: number, rate: number, loop: boolean): SoundVoice {
    const index = this.index
    this.index = (index + 1) % this.voices.length
    this.voices[index]?.stop()
    let stopPlayback: (() => void) | undefined
    const ended = () => {
      voice.playing = false
      stopPlayback = undefined
    }
    const voice: SoundVoice = {
      playing: true,
      stop() {
        stopPlayback?.()
        ended()
      },
    }
    this.voices[index] = voice

    const ctx = this.ctx
    let suspendedAt: number | undefined
    const start = () => {
      if (!voice.playing) return
      if (this.buffer && ctx && ctx.state !== 'running') {
        if (suspendedAt !== undefined) return ended()
        suspendedAt = performance.now()
        void ctx.resume().then(start, ended)
        return
      }
      if (
        !loop &&
        suspendedAt !== undefined &&
        performance.now() - suspendedAt > MAX_RESUME_LATE_MS
      )
        return ended()
      if (this.buffer && this.ctx) {
        const gain = this.ctx.createGain()
        gain.gain.value = volume
        gain.connect(this.ctx.destination)
        const source = this.ctx.createBufferSource()
        source.buffer = this.buffer
        source.loop = loop
        source.playbackRate.value = rate
        source.connect(gain)
        source.onended = () => {
          source.disconnect()
          gain.disconnect()
          ended()
        }
        stopPlayback = () => source.stop()
        source.start()
      } else if (this.elements) {
        const element = this.elements[index]
        element.currentTime = 0
        element.volume = volume
        element.playbackRate = rate
        element.preservesPitch = rate === 1
        element.loop = loop
        element.onended = ended
        stopPlayback = () => element.pause()
        element.play().catch(ended)
      }
    }

    if (this.ctx && !this.elements) resume()
    if (this.buffer || this.elements) start()
    else void this.loading?.then(start)
    return voice
  }

  stopAll() {
    for (const voice of this.voices) voice?.stop()
  }
}

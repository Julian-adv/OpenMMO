import {
  SIT_CROSS_CHANCE,
  SIT_CROSS_MAX_LOOPS,
  SIT_CROSS_MIN_LOOPS,
  SIT_CROSS_TALK_CHANCE,
  SIT_TALK_CHANCE,
  SitAnimationName,
} from '../types/animations'

interface SitSequenceState {
  lastTime: number
  crossLoopsRemaining: number
}

interface SitSequenceTransition {
  clip: string
  loop: boolean
  fadeSeconds?: number
}

export function createSitSequenceState(): SitSequenceState {
  return { lastTime: 0, crossLoopsRemaining: 0 }
}

export function stepSitSequence(
  state: SitSequenceState,
  clipName: string,
  time: number,
  duration: number,
  hasCrossClips: () => boolean,
  random: () => number = Math.random
): SitSequenceTransition | null {
  if (
    clipName === SitAnimationName.IDLE ||
    clipName === SitAnimationName.CROSS_IDLE
  ) {
    const wrapped = time < state.lastTime
    state.lastTime = time
    if (!wrapped) return null

    if (clipName === SitAnimationName.CROSS_IDLE) {
      state.crossLoopsRemaining -= 1
      return state.crossLoopsRemaining <= 0
        ? { clip: SitAnimationName.CROSS_EXIT, loop: false, fadeSeconds: 0.08 }
        : null
    }

    const cross = hasCrossClips()
    const crossChance = cross ? SIT_CROSS_CHANCE : 0
    const talkChance = cross ? SIT_CROSS_TALK_CHANCE : SIT_TALK_CHANCE
    const roll = random()
    if (roll < crossChance) {
      const span = SIT_CROSS_MAX_LOOPS - SIT_CROSS_MIN_LOOPS + 1
      state.crossLoopsRemaining =
        SIT_CROSS_MIN_LOOPS + Math.floor(random() * span)
      return {
        clip: SitAnimationName.CROSS_ENTER,
        loop: false,
        fadeSeconds: 0.15,
      }
    }
    return roll < crossChance + talkChance
      ? { clip: SitAnimationName.TALK, loop: false }
      : null
  }

  if (time < duration - 0.001) return null

  if (clipName === SitAnimationName.CROSS_ENTER) {
    return { clip: SitAnimationName.CROSS_IDLE, loop: true, fadeSeconds: 0.08 }
  }
  if (clipName === SitAnimationName.CROSS_EXIT) {
    return { clip: SitAnimationName.IDLE, loop: true, fadeSeconds: 0.15 }
  }
  return { clip: SitAnimationName.IDLE, loop: true }
}

import {
  SIT_CROSS_CHANCE,
  SIT_CROSS_MAX_LOOPS,
  SIT_CROSS_MIN_LOOPS,
  SIT_CROSS_TALK_CHANCE,
  SIT_TALK_CHANCE,
  SitAnimationName,
} from '../types/animations'

export interface SitSequenceState {
  lastTime: number
  crossLoopsRemaining: number
}

export interface SitSequenceTransition {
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
  hasCrossClips: boolean,
  random: () => number = Math.random
): SitSequenceTransition | null {
  const finished = time >= duration - 0.001

  if (clipName === SitAnimationName.IDLE) {
    const wrapped = time < state.lastTime
    state.lastTime = time
    if (!wrapped) return null
    const roll = random()
    if (hasCrossClips) {
      if (roll < SIT_CROSS_CHANCE) {
        const span = SIT_CROSS_MAX_LOOPS - SIT_CROSS_MIN_LOOPS + 1
        state.crossLoopsRemaining =
          SIT_CROSS_MIN_LOOPS + Math.min(span - 1, Math.floor(random() * span))
        return {
          clip: SitAnimationName.CROSS_ENTER,
          loop: false,
          fadeSeconds: 0.15,
        }
      }
      if (roll < SIT_CROSS_CHANCE + SIT_CROSS_TALK_CHANCE) {
        return { clip: SitAnimationName.TALK, loop: false }
      }
      return null
    }
    if (roll < SIT_TALK_CHANCE) {
      return { clip: SitAnimationName.TALK, loop: false }
    }
    return null
  }

  if (clipName === SitAnimationName.CROSS_IDLE) {
    const wrapped = time < state.lastTime
    state.lastTime = time
    if (!wrapped) return null
    state.crossLoopsRemaining -= 1
    if (state.crossLoopsRemaining <= 0) {
      return {
        clip: SitAnimationName.CROSS_EXIT,
        loop: false,
        fadeSeconds: 0.08,
      }
    }
    return null
  }

  if (!finished) return null

  if (clipName === SitAnimationName.CROSS_ENTER) {
    if (state.crossLoopsRemaining <= 0) {
      state.crossLoopsRemaining = SIT_CROSS_MIN_LOOPS
    }
    return {
      clip: SitAnimationName.CROSS_IDLE,
      loop: true,
      fadeSeconds: 0.08,
    }
  }

  if (clipName === SitAnimationName.CROSS_EXIT) {
    return {
      clip: SitAnimationName.IDLE,
      loop: true,
      fadeSeconds: 0.15,
    }
  }

  return { clip: SitAnimationName.IDLE, loop: true }
}

import { describe, expect, it } from 'vitest'
import {
  SIT_CROSS_MAX_LOOPS,
  SIT_CROSS_MIN_LOOPS,
  SitAnimationName,
} from '../types/animations'
import { createSitSequenceState, stepSitSequence } from './sitSequence'

describe('stepSitSequence', () => {
  it('transitions from sit_idle into crossed-leg hold for multiple loops then exits cleanly', () => {
    const state = createSitSequenceState()
    // Advance mid-clip, then wrap to trigger the roll.
    expect(
      stepSitSequence(state, SitAnimationName.IDLE, 2.0, 4.33, true)
    ).toBeNull()
    const enter = stepSitSequence(
      state,
      SitAnimationName.IDLE,
      0.05,
      4.33,
      true,
      () => 0.1
    )
    expect(enter).toEqual({
      clip: SitAnimationName.CROSS_ENTER,
      loop: false,
      fadeSeconds: 0.15,
    })
    expect(state.crossLoopsRemaining).toBe(SIT_CROSS_MIN_LOOPS)

    // Enter finishes -> cross idle loop
    state.lastTime = 0
    expect(
      stepSitSequence(state, SitAnimationName.CROSS_ENTER, 1.5, 1.5, true)
    ).toEqual({
      clip: SitAnimationName.CROSS_IDLE,
      loop: true,
      fadeSeconds: 0.08,
    })

    // Hold for SIT_CROSS_MIN_LOOPS full loops before exiting
    state.lastTime = 0
    for (let i = 0; i < SIT_CROSS_MIN_LOOPS - 1; i++) {
      expect(
        stepSitSequence(state, SitAnimationName.CROSS_IDLE, 4.0, 6.0, true)
      ).toBeNull()
      expect(
        stepSitSequence(state, SitAnimationName.CROSS_IDLE, 0.1, 6.0, true)
      ).toBeNull()
    }
    expect(
      stepSitSequence(state, SitAnimationName.CROSS_IDLE, 4.0, 6.0, true)
    ).toBeNull()
    expect(
      stepSitSequence(state, SitAnimationName.CROSS_IDLE, 0.1, 6.0, true)
    ).toEqual({
      clip: SitAnimationName.CROSS_EXIT,
      loop: false,
      fadeSeconds: 0.08,
    })

    // Exit finishes -> sit_idle
    expect(
      stepSitSequence(state, SitAnimationName.CROSS_EXIT, 1.5, 1.5, true)
    ).toEqual({
      clip: SitAnimationName.IDLE,
      loop: true,
      fadeSeconds: 0.15,
    })
  })

  it('caps random loop count at SIT_CROSS_MAX_LOOPS', () => {
    const state = createSitSequenceState()
    state.lastTime = 3.0
    const rolls = [0.0, 0.999]
    let i = 0
    stepSitSequence(
      state,
      SitAnimationName.IDLE,
      0.01,
      4.33,
      true,
      () => rolls[i++]
    )
    expect(state.crossLoopsRemaining).toBe(SIT_CROSS_MAX_LOOPS)
  })

  it('falls back to sit_talk when crossed-leg clips are unavailable', () => {
    const state = createSitSequenceState()
    state.lastTime = 3.0
    expect(
      stepSitSequence(
        state,
        SitAnimationName.IDLE,
        0.01,
        4.33,
        false,
        () => 0.1
      )
    ).toEqual({
      clip: SitAnimationName.TALK,
      loop: false,
    })
  })
})

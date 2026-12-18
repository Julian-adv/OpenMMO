import { expect, it } from 'vitest'
import { FRAME_TIME_MS, simulationSteps } from './frameTiming'

it('keeps a step on early vsync without stepping twice when it recovers', () => {
  let simulated = 0
  for (const time of [14, 36, 48, 69, 81, 100]) {
    const steps = simulationSteps(time - simulated)
    expect(steps).toBe(1)
    simulated += steps * FRAME_TIME_MS
  }
  expect(simulated).toBeCloseTo(100)
})

it('keeps 60 simulation steps per second on fast and slow displays', () => {
  for (const hz of [30, 60, 90, 120, 144, 240]) {
    let count = 0
    for (let i = 1; i <= hz * 10; i++)
      count += simulationSteps(i * (1000 / hz) - count * FRAME_TIME_MS)
    expect(count).toBe(600)
  }
})

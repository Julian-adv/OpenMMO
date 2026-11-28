import { describe, it, expect } from 'vitest'
import { FootstepSounds, type Walker } from './footstep-sounds'

const DT = 1 / 60

const walker = (x: number, over: Partial<Walker> = {}): Walker => ({
  x,
  y: 0,
  z: 0,
  walking: true,
  ...over,
})

function setup(wood = true) {
  const played: number[] = []
  const lookups: number[] = []
  const steps = new FootstepSounds(
    (x) => {
      lookups.push(x)
      return wood ? 'wood' : null
    },
    (_, distance) => played.push(distance)
  )
  return { steps, played, lookups }
}

function walkFor(
  steps: FootstepSounds,
  seconds: number,
  over: Partial<Walker> = {}
) {
  for (let t = 0; t <= seconds; t += DT) steps.update(DT, walker(t * 3, over))
}

describe('FootstepSounds', () => {
  it('jogs at the clip cadence and looks the surface up only per step', () => {
    const { steps, played, lookups } = setup()
    walkFor(steps, 2)
    expect(played).toEqual([0, 0, 0, 0])
    expect(lookups).toHaveLength(4)
  })

  it('steps slower in walk mode and faster in run mode', () => {
    const walk = setup()
    walkFor(walk.steps, 2, { mode: 'walk' })
    expect(walk.played).toHaveLength(3)
    const run = setup()
    walkFor(run.steps, 2, { mode: 'run' })
    expect(run.played).toHaveLength(6)
  })

  it('does not count time spent standing still', () => {
    const { steps, played } = setup()
    for (let i = 0; i < 300; i++) steps.update(DT, walker(0))
    expect(played).toEqual([])
  })

  it('stays silent off wood', () => {
    const { steps, played } = setup(false)
    walkFor(steps, 2)
    expect(played).toEqual([])
  })

  it('ignores movement while not walking and teleports', () => {
    const { steps, played } = setup()
    walkFor(steps, 2, { walking: false })
    steps.update(DT, walker(0))
    steps.update(1, walker(50))
    expect(played).toEqual([])
  })

  it('reports how far a nearby walker is and drops distant ones', () => {
    const { steps, played } = setup()
    const self = walker(0, { walking: false })
    for (let t = 0; t <= 0.5; t += DT) {
      steps.update(DT, self, [
        [1, walker(6, { z: t * 3 })],
        [2, walker(30, { z: t * 3 })],
      ])
    }
    expect(played).toHaveLength(1)
    expect(played[0]).toBeCloseTo(6, 0)
  })
})

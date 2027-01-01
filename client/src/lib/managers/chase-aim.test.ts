import { describe, it, expect } from 'vitest'
import { WORLD_MIN_X, WORLD_MAX_X } from '../terrain/world-wrap'
import { chargeDistanceCorrection, computeChaseAim } from './chase-aim'

const at = (x: number, z: number, y = 0) => ({ x, y, z })

describe('computeChaseAim', () => {
  it('aims at the engage ring around the live target', () => {
    // Leg target where the server last clipped the chase; player has since
    // moved on to z=13.
    const aim = computeChaseAim(at(0, 0), at(0, 10.5), at(0, 13), 1.15)
    expect(aim).toBeDefined()
    expect(aim!.x).toBeCloseTo(0)
    expect(aim!.z).toBeCloseTo(13 - 1.15, 3)
  })

  it('stands still once inside the engage ring', () => {
    const aim = computeChaseAim(at(0, 12), at(0, 11), at(0, 13), 1.15)
    expect(aim).toEqual(at(0, 12))
  })

  it('keeps the leg target on an implausible shift (teleported target)', () => {
    const aim = computeChaseAim(at(0, 0), at(0, 2), at(0, 60), 1.15)
    expect(aim).toBeUndefined()
  })
})

describe('chargeDistanceCorrection', () => {
  it('retains large corrections and offsets while already at the target', () => {
    const offset = { x: 1.2, z: 0.2 }
    expect(
      chargeDistanceCorrection(offset, at(0, 0), at(0, 4), 0.91)
    ).toBeUndefined()
    expect(
      chargeDistanceCorrection(offset, at(0, 0), at(0, 0), 0.91)
    ).toBeUndefined()
  })

  it('limits catch-up to the end of the charge across the world seam', () => {
    const correction = chargeDistanceCorrection(
      { x: 1, z: 0.3 },
      at(WORLD_MAX_X - 0.25, 0),
      at(WORLD_MIN_X + 0.25, 0),
      0.91
    )
    expect(correction).toBeCloseTo(0.5)
  })
})

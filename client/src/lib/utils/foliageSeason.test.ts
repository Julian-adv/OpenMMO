import { describe, expect, it } from 'vitest'
import { foliageSeason, windLeafSeason, winterDay } from './foliageSeason'

describe('foliageSeason', () => {
  it('is green in summer, turned in autumn and bare in winter', () => {
    expect(foliageSeason(200)).toEqual({
      grassDry: 0,
      leafTurn: 0,
      leafFall: 0,
    })
    const autumn = foliageSeason(305)
    expect(autumn.leafTurn).toBeGreaterThan(0.8)
    expect(autumn.leafFall).toBe(0)
    expect(foliageSeason(45)).toEqual({ grassDry: 1, leafTurn: 0, leafFall: 1 })
  })

  it('stays continuous across the year boundary and through spring', () => {
    const before = foliageSeason(359.99)
    const after = foliageSeason(0)
    expect(before.grassDry).toBeCloseTo(after.grassDry)
    expect(before.leafFall).toBeCloseTo(after.leafFall)
    let prev = foliageSeason(60)
    for (let d = 60; d < 140; d += 0.5) {
      const s = foliageSeason(d)
      expect(Math.abs(s.leafFall - prev.leafFall)).toBeLessThan(0.05)
      expect(s.leafTurn).toBe(0)
      prev = s
    }
  })

  it('blows vivid leaves in autumn, sparse dry leaves in winter, and clears before spring budbreak', () => {
    expect(windLeafSeason(200)).toEqual({ share: 0, rate: 1, dry: 0 })

    const midAutumn = windLeafSeason(290)
    expect(midAutumn.share).toBeCloseTo(0.5)
    expect(midAutumn.rate).toBe(1)
    expect(midAutumn.dry).toBe(0)

    const peakAutumn = windLeafSeason(315)
    expect(peakAutumn.share).toBe(1)
    expect(peakAutumn.rate).toBe(1)
    expect(peakAutumn.dry).toBe(0)

    for (const d of [356, 0, 20, 55]) {
      expect(windLeafSeason(d)).toEqual({ share: 1, rate: 0.35, dry: 1 })
    }

    const earlyThaw = windLeafSeason(70)
    expect(earlyThaw.share).toBeCloseTo(0.5)
    expect(earlyThaw.rate).toBeCloseTo(0.675)
    expect(earlyThaw.dry).toBe(1)

    for (let d = 85; d <= 130; d += 5) {
      expect(windLeafSeason(d).share).toBe(0)
      expect(windLeafSeason(d).rate).toBe(1)
    }

    const beforeYearEnd = windLeafSeason(359.99)
    const afterYearEnd = windLeafSeason(0)
    expect(beforeYearEnd.share).toBeCloseTo(afterYearEnd.share)
    expect(beforeYearEnd.rate).toBeCloseTo(afterYearEnd.rate)
    expect(beforeYearEnd.dry).toBeCloseTo(afterYearEnd.dry)
  })

  it('counts winter days from 12/30', () => {
    expect(winterDay(-24 * 60)).toBeCloseTo(0)
    expect(winterDay(44 * 24 * 60)).toBeCloseTo(45)
  })
})

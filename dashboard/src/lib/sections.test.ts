import { describe, expect, it } from 'vitest'
import { DEFAULT_SECTION, dashboardSectionGroups, dashboardSections, getSection, intervalLabel, parseSectionHash } from './sections'

describe('sections', () => {
  it('parses valid hashes and falls back to default', () => {
    expect(parseSectionHash('#maids')).toBe('maids')
    expect(parseSectionHash('#mercenaries')).toBe('mercenaries')
    expect(parseSectionHash('rare-drops')).toBe('rare-drops')
    expect(parseSectionHash('')).toBe(DEFAULT_SECTION)
    expect(parseSectionHash('#unknown')).toBe(DEFAULT_SECTION)
  })

  it('groups all sections without duplicates and formats refresh intervals', () => {
    const flat = dashboardSectionGroups.flatMap((group) => group.items)
    expect(flat).toEqual(dashboardSections)
    expect(new Set(dashboardSections.map((section) => section.id)).size).toBe(dashboardSections.length)
    expect(getSection('maids').label).toBe('메이드 고용')
    expect(getSection('mercenaries').label).toBe('용병 고용')
    expect(intervalLabel(getSection('concurrent').intervalMs)).toBe('1분 갱신')
    expect(intervalLabel(getSection('countries').intervalMs)).toBe('5분 갱신')
    expect(intervalLabel(getSection('mercenaries').intervalMs)).toBe('5분 갱신')
    expect(intervalLabel(getSection('asset-traffic').intervalMs)).toBe('10분 갱신')
    expect(intervalLabel(getSection('maids').intervalMs)).toBe('1시간 갱신')
  })
})

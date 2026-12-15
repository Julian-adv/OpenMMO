import { describe, expect, it } from 'vitest'
import { render } from 'svelte/server'
import PetsPanel from './PetsPanel.svelte'
import { parsePetMetrics } from './pets'
import { getSection, parseSectionHash } from './sections'

const empty = {
  until: 1700000000,
  accounts: 0,
  puppy: { total: 0, boarded: 0 },
  kitten: { total: 0, boarded: 0 },
  crow: { total: 0, boarded: 0 },
}

function panel(history: ReturnType<typeof parsePetMetrics>) {
  const resource = { history, loading: false, refreshing: false, error: '', refresh() {} }
  return render(PetsPanel, { props: { resource } }).body
}

describe('pet adoptions', () => {
  it('shows the species shares and counts boarded pets in the total', () => {
    const metrics = parsePetMetrics({
      ...empty,
      accounts: 3,
      puppy: { total: 1, boarded: 0 },
      crow: { total: 3, boarded: 2 },
    })
    expect(metrics).toMatchObject({ accounts: 3, total: 4, boarded: 2 })
    const body = panel(metrics)
    expect(body).toMatch(/강아지.*25%.*고양이.*0%.*까마귀.*75%/s)
    expect(body).toContain('5분 갱신')
    expect(getSection(parseSectionHash('#pets')).label).toBe('펫 입양')
  })

  it('shows an empty state when no one has a pet', () => {
    expect(panel(parsePetMetrics(empty))).toContain('현재 입양된 펫이 없습니다.')
  })

  it('rejects inconsistent or missing counts', () => {
    expect(() => parsePetMetrics({ ...empty, accounts: 1 })).toThrow()
    expect(() => parsePetMetrics({ ...empty, crow: { total: 1, boarded: 2 }, accounts: 1 })).toThrow()
    expect(() => parsePetMetrics({ ...empty, kitten: null })).toThrow()
  })
})

import { describe, expect, it } from 'vitest'
import { classLabel, endReasonLabel, escortPercent, mercenarySubtitle, parseMercenaryHires, type MercenaryContractSummary } from './mercenaries'

const activeContract: MercenaryContractSummary = {
  id: 1,
  employer_name: '모험가A',
  employer_level: 40,
  mercenary_name: 'Alric',
  mercenary_class: 'priest',
  mercenary_level: 30,
  official: true,
  escrow: 85_000,
  fee: 0,
  total_ticks: 60,
  escorted_ticks: 15,
  paid_total: 0,
  started_at: 1_800_000_000,
  ends_at: 1_800_003_600,
  ended_at: null,
  end_reason: null,
}

const endedContract: MercenaryContractSummary = {
  ...activeContract,
  id: 2,
  employer_name: '모험가B',
  employer_level: 50,
  mercenary_name: '효린',
  mercenary_class: 'valkyrie',
  mercenary_level: 50,
  official: false,
  escrow: 67_500,
  fee: 6_750,
  escorted_ticks: 30,
  paid_total: 33_750,
  ended_at: 1_800_001_800,
  end_reason: 'employer_ended',
}

const data = {
  until: 1_800_100_000,
  active_contracts: 1,
  active_employers: 1,
  official_contracts: 1,
  applicant_contracts: 0,
  total_contracts: 2,
  applicants: 3,
  active: [activeContract],
  recent_ended: [endedContract],
}

describe('mercenaries', () => {
  it('accepts valid active and ended contracts', () => {
    expect(parseMercenaryHires(data)).toEqual(data)
    expect(parseMercenaryHires({
      ...data,
      active: [{
        ...activeContract,
        employer_name: null,
        employer_level: null,
        mercenary_name: null,
        mercenary_class: null,
        mercenary_level: null,
      }],
    })).toBeTruthy()
  })

  it('rejects malformed counts and contracts', () => {
    for (const broken of [
      null,
      { ...data, active_contracts: -1 },
      { ...data, official_contracts: 2 },
      { ...data, active_employers: 0 },
      { ...data, active_employers: 2 },
      { ...data, total_contracts: 1 },
      { ...data, active: [] },
      { ...data, active: [{ ...activeContract, total_ticks: 0 }] },
      { ...data, active: [{ ...activeContract, employer_level: 0 }] },
      { ...data, active: [{ ...activeContract, ended_at: 1_800_001_800 }] },
      { ...data, active: [{ ...activeContract, end_reason: 'completed' }] },
      { ...data, recent_ended: [{ ...endedContract, ended_at: null }] },
      { ...data, active: [{ ...activeContract, employer_name: '' }] },
      { ...data, recent_ended: null },
    ]) {
      expect(() => parseMercenaryHires(broken)).toThrow()
    }
  })

  it('formats labels, subtitles, and escort rates', () => {
    expect(classLabel('priest')).toBe('사제')
    expect(classLabel('valkyrie')).toBe('발키리')
    expect(classLabel('custom')).toBe('custom')
    expect(classLabel(null)).toBeNull()
    expect(endReasonLabel('completed')).toBe('만료')
    expect(endReasonLabel('employer_ended')).toBe('고용주 해지')
    expect(endReasonLabel('mercenary_quit')).toBe('용병 포기')
    expect(endReasonLabel('official_died')).toBe('공식 용병 사망')
    expect(endReasonLabel('unknown_reason')).toBe('unknown_reason')
    expect(endReasonLabel(null)).toBe('—')
    expect(mercenarySubtitle(activeContract)).toBe('사제 · Lv.30')
    expect(mercenarySubtitle({ ...activeContract, mercenary_class: null })).toBe('Lv.30')
    expect(mercenarySubtitle({ ...activeContract, mercenary_class: null, mercenary_level: null })).toBeNull()
    expect(escortPercent(activeContract)).toBe(25)
    expect(escortPercent(endedContract)).toBe(50)
  })
})

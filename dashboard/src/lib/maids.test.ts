import { describe, expect, it } from 'vitest'
import { endReasonLabel, estateSubtitle, parseMaidHires, type MaidContractSummary } from './maids'

const activeContract: MaidContractSummary = {
  id: 1,
  owner_name: '영주A',
  estate_name: '별빛 장원',
  maid_name: 'Tessaly',
  official: true,
  shift: 'day',
  days: 10,
  shifts_done: 3,
  shifts_absent: 0,
  guests_total: 4,
  served_total: 4,
  escrow: 140_000,
  fee: 0,
  paid_total: 60_000,
  created_at: 1_800_000_000,
  ended_at: null,
  end_reason: null,
}

const endedContract: MaidContractSummary = {
  ...activeContract,
  id: 2,
  owner_name: '영주B',
  estate_name: null,
  maid_name: '지원자1',
  official: false,
  shift: 'night',
  escrow: 0,
  fee: 20_000,
  ended_at: 1_800_050_000,
  end_reason: 'owner_ended',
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

describe('maids', () => {
  it('accepts valid active and ended contracts', () => {
    expect(parseMaidHires(data)).toEqual(data)
    expect(parseMaidHires({
      ...data,
      active: [{ ...activeContract, owner_name: null, estate_name: null, maid_name: null }],
    })).toBeTruthy()
  })

  it('rejects malformed counts and contracts', () => {
    for (const broken of [
      null,
      { ...data, active_contracts: -1 },
      { ...data, official_contracts: 2 },
      { ...data, active: [{ ...activeContract, shift: 'noon' }] },
      { ...data, active: [{ ...activeContract, days: 0 }] },
      { ...data, active: [{ ...activeContract, ended_at: 1_800_050_000 }] },
      { ...data, recent_ended: [{ ...endedContract, ended_at: null }] },
      { ...data, active: [{ ...activeContract, owner_name: '' }] },
      { ...data, recent_ended: null },
    ]) {
      expect(() => parseMaidHires(broken)).toThrow()
    }
  })

  it('formats end reasons and estate subtitles', () => {
    expect(endReasonLabel('completed')).toBe('만료')
    expect(endReasonLabel('owner_ended')).toBe('주인 해지')
    expect(endReasonLabel('unknown_reason')).toBe('unknown_reason')
    expect(endReasonLabel(null)).toBe('—')
    expect(estateSubtitle(activeContract)).toBe('별빛 장원')
    expect(estateSubtitle({ ...activeContract, estate_name: '영주A' })).toBeNull()
    expect(estateSubtitle(endedContract)).toBeNull()
  })
})

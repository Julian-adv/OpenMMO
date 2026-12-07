export type MaidContractShift = 'day' | 'night'

export interface MaidContractSummary {
  id: number
  owner_name: string | null
  estate_name: string | null
  maid_name: string | null
  official: boolean
  shift: MaidContractShift
  days: number
  shifts_done: number
  shifts_absent: number
  guests_total: number
  served_total: number
  escrow: number
  fee: number
  paid_total: number
  created_at: number
  ended_at: number | null
  end_reason: string | null
}

export interface MaidHireMetrics {
  until: number
  active_contracts: number
  active_employers: number
  official_contracts: number
  applicant_contracts: number
  total_contracts: number
  applicants: number
  active: MaidContractSummary[]
  recent_ended: MaidContractSummary[]
}

export const shiftLabels: Record<MaidContractShift, string> = {
  day: '주간',
  night: '야간',
}

export const endReasonLabels: Record<string, string> = {
  completed: '만료',
  owner_ended: '주인 해지',
  maid_quit: '메이드 퇴사',
  absent: '연속 결근',
  foreclosed: '영지 압류',
}

export function endReasonLabel(reason: string | null): string {
  if (reason === null) return '—'
  return Object.hasOwn(endReasonLabels, reason) ? endReasonLabels[reason] : reason
}

export function estateSubtitle(contract: MaidContractSummary): string | null {
  if (!contract.estate_name || contract.estate_name === contract.owner_name) return null
  return contract.estate_name
}

const count = (value: unknown): value is number => Number.isSafeInteger(value) && Number(value) >= 0
const text = (value: unknown): value is string => typeof value === 'string' && value.length > 0
const optionalText = (value: unknown): value is string | null => value === null || text(value)
const flag = (value: unknown): value is boolean => typeof value === 'boolean'
const object = (value: unknown) => value !== null && typeof value === 'object'

const validContract = (contract: MaidContractSummary, ended: boolean) =>
  object(contract)
  && Number.isSafeInteger(contract.id) && contract.id > 0
  && [contract.owner_name, contract.estate_name, contract.maid_name, contract.end_reason].every(optionalText)
  && flag(contract.official)
  && typeof contract.shift === 'string' && Object.hasOwn(shiftLabels, contract.shift)
  && count(contract.days) && contract.days > 0
  && [
    contract.shifts_done, contract.shifts_absent, contract.guests_total, contract.served_total,
    contract.escrow, contract.fee, contract.paid_total, contract.created_at,
  ].every(count)
  && (ended ? count(contract.ended_at) : contract.ended_at === null)

export function parseMaidHires(value: unknown): MaidHireMetrics {
  const data = value as MaidHireMetrics
  if (!object(data)
    || ![
      data.until, data.active_contracts, data.active_employers,
      data.official_contracts, data.applicant_contracts, data.total_contracts, data.applicants,
    ].every(count)
    || data.official_contracts + data.applicant_contracts !== data.active_contracts
    || !Array.isArray(data.active) || !data.active.every((c) => validContract(c, false))
    || !Array.isArray(data.recent_ended) || !data.recent_ended.every((c) => validContract(c, true))) {
    throw new Error('Invalid maid hires response')
  }
  return data
}

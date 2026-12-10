import {
  isCount, isOptionalText, isPositive, labelFrom, parseHireMetrics,
  type HireContractBase, type HireMetrics,
} from './hireMetrics'

export type MaidContractShift = 'day' | 'night'

export interface MaidContractSummary extends HireContractBase {
  owner_name: string | null
  estate_name: string | null
  maid_name: string | null
  shift: MaidContractShift
  days: number
  shifts_done: number
  shifts_absent: number
  guests_total: number
  served_total: number
  created_at: number
}

export type MaidHireMetrics = HireMetrics<MaidContractSummary>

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
  return labelFrom(endReasonLabels, reason, '—')
}

export function estateSubtitle(contract: MaidContractSummary): string | null {
  if (!contract.estate_name || contract.estate_name === contract.owner_name) return null
  return contract.estate_name
}

const validMaidContract = (contract: MaidContractSummary) =>
  isOptionalText(contract.owner_name)
  && isOptionalText(contract.estate_name)
  && isOptionalText(contract.maid_name)
  && typeof contract.shift === 'string' && Object.hasOwn(shiftLabels, contract.shift)
  && isPositive(contract.days)
  && isCount(contract.shifts_done)
  && isCount(contract.shifts_absent)
  && isCount(contract.guests_total)
  && isCount(contract.served_total)
  && isCount(contract.created_at)

export function parseMaidHires(value: unknown): MaidHireMetrics {
  return parseHireMetrics(value, validMaidContract, 'Invalid maid hires response')
}

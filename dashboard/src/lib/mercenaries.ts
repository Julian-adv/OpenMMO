import {
  isCount, isOptionalPositive, isOptionalText, isPositive, labelFrom, parseHireMetrics,
  type HireContractBase, type HireMetrics,
} from './hireMetrics'
import { formatCount } from './metrics'

export interface MercenaryContractSummary extends HireContractBase {
  employer_name: string | null
  employer_level: number | null
  mercenary_name: string | null
  mercenary_class: string | null
  mercenary_level: number | null
  total_ticks: number
  escorted_ticks: number
  started_at: number
  ends_at: number
}

export type MercenaryHireMetrics = HireMetrics<MercenaryContractSummary>

const classLabels: Record<string, string> = {
  knight: '기사',
  barbarian: '야만용사',
  caveman: '원시 전사',
  valkyrie: '발키리',
  ranger: '순찰자',
  samurai: '사무라이',
  monk: '수도사',
  priest: '사제',
  archaeologist: '고고학자',
  healer: '치유사',
  rogue: '도적',
  wizard: '마법사',
  tourist: '여행자',
  bard: '음유시인',
  merchant: '상인',
  guard: '경비병',
  maid: '시녀',
}

const endReasonLabels: Record<string, string> = {
  completed: '만료',
  employer_ended: '고용주 해지',
  mercenary_quit: '용병 포기',
  official_died: '공식 용병 사망',
}

export function classLabel(characterClass: string | null): string | null {
  return labelFrom(classLabels, characterClass, null)
}

export function endReasonLabel(reason: string | null): string {
  return labelFrom(endReasonLabels, reason, '—')
}

export function mercenarySubtitle(contract: MercenaryContractSummary): string | null {
  const label = classLabel(contract.mercenary_class)
  const level = contract.mercenary_level !== null ? `Lv.${formatCount(contract.mercenary_level)}` : null
  if (label && level) return `${label} · ${level}`
  return label ?? level
}

export function escortPercent(contract: MercenaryContractSummary): number {
  if (contract.total_ticks <= 0) return 0
  return Math.round((Math.min(contract.escorted_ticks, contract.total_ticks) / contract.total_ticks) * 100)
}

const validMercenaryContract = (contract: MercenaryContractSummary) =>
  isOptionalText(contract.employer_name)
  && isOptionalText(contract.mercenary_name)
  && isOptionalText(contract.mercenary_class)
  && isOptionalPositive(contract.employer_level)
  && isOptionalPositive(contract.mercenary_level)
  && isPositive(contract.total_ticks)
  && isCount(contract.escorted_ticks)
  && isCount(contract.started_at)
  && isCount(contract.ends_at)

export function parseMercenaryHires(value: unknown): MercenaryHireMetrics {
  return parseHireMetrics(value, validMercenaryContract, 'Invalid mercenary hires response')
}

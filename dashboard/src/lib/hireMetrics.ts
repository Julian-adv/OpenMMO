export interface HireContractBase {
  id: number
  official: boolean
  escrow: number
  fee: number
  paid_total: number
  ended_at: number | null
  end_reason: string | null
}

export interface HireMetrics<Contract extends HireContractBase> {
  until: number
  active_contracts: number
  active_employers: number
  official_contracts: number
  applicant_contracts: number
  total_contracts: number
  applicants: number
  active: Contract[]
  recent_ended: Contract[]
}

export const isCount = (value: unknown): value is number =>
  Number.isSafeInteger(value) && Number(value) >= 0

export const isPositive = (value: unknown): value is number =>
  isCount(value) && value > 0

export const isOptionalPositive = (value: unknown): value is number | null =>
  value === null || isPositive(value)

export const isOptionalText = (value: unknown): value is string | null =>
  value === null || (typeof value === 'string' && value.length > 0)

export function labelFrom(labels: Record<string, string>, key: string | null, empty: string): string
export function labelFrom(labels: Record<string, string>, key: string | null, empty: null): string | null
export function labelFrom(labels: Record<string, string>, key: string | null, empty: string | null): string | null {
  if (key === null) return empty
  return Object.hasOwn(labels, key) ? labels[key] : key
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object'

function validBaseContract(contract: HireContractBase, ended: boolean): boolean {
  return isObject(contract)
    && isPositive(contract.id)
    && typeof contract.official === 'boolean'
    && isCount(contract.escrow)
    && isCount(contract.fee)
    && isCount(contract.paid_total)
    && (ended
      ? isCount(contract.ended_at) && isOptionalText(contract.end_reason)
      : contract.ended_at === null && contract.end_reason === null)
}

export function parseHireMetrics<Contract extends HireContractBase>(
  value: unknown,
  validExtra: (contract: Contract) => boolean,
  errorMessage: string,
): HireMetrics<Contract> {
  const data = value as HireMetrics<Contract>
  if (!isObject(data)
    || !isCount(data.until)
    || !isCount(data.active_contracts)
    || !isCount(data.active_employers)
    || !isCount(data.official_contracts)
    || !isCount(data.applicant_contracts)
    || !isCount(data.total_contracts)
    || !isCount(data.applicants)
    || data.official_contracts + data.applicant_contracts !== data.active_contracts
    || data.active_employers > data.active_contracts
    || (data.active_contracts > 0 && data.active_employers === 0)
    || !Array.isArray(data.active)
    || !Array.isArray(data.recent_ended)
    || data.active.length !== data.active_contracts
    || data.total_contracts < data.active_contracts + data.recent_ended.length
    || !data.active.every((c) => validBaseContract(c, false) && validExtra(c))
    || !data.recent_ended.every((c) => validBaseContract(c, true) && validExtra(c))) {
    throw new Error(errorMessage)
  }
  return data
}

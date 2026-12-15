import { isCount } from './hireMetrics'

const kinds = [
  { key: 'puppy', label: '강아지' },
  { key: 'kitten', label: '고양이' },
  { key: 'crow', label: '까마귀' },
] as const

type PetCounts = { total: number, boarded: number }
type PetResponse = { until: number, accounts: number } & Record<typeof kinds[number]['key'], PetCounts>

export function parsePetMetrics(value: unknown) {
  const data = value as PetResponse
  if (!isCount(data?.until) || !isCount(data.accounts)) throw new Error('Invalid pet metrics')
  let total = 0
  let boarded = 0
  const rows = kinds.map(({ key, label }) => {
    const counts = data[key]
    if (!isCount(counts?.total) || !isCount(counts.boarded) || counts.boarded > counts.total) {
      throw new Error('Invalid pet counts')
    }
    total += counts.total
    boarded += counts.boarded
    return { label, total: counts.total, boarded: counts.boarded }
  })
  if (!isCount(total) || data.accounts > total || (total > 0 && !data.accounts)) {
    throw new Error('Invalid pet ownership')
  }
  return { until: data.until, accounts: data.accounts, total, boarded, rows }
}

export type PetMetrics = ReturnType<typeof parsePetMetrics>

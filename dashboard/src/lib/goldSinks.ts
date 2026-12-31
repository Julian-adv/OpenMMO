import type { GoldHours } from './metrics'
import { hasValidGoldRanking, type GoldRanking, type GoldRankingEntry } from './goldRanking'

export const itemSinkLabels = { item_purchase: '상인 구매', item_buyback: '상인 재매입', impound_fee: '압수품 반환' } as const

const unitSinks = new Set(['stall_tax', 'pawn_listing_fee', 'pawn_tax', 'land_tax', 'land_recovery', 'salon', 'blessing', 'other'])
const knownSink = (sink: unknown) => typeof sink === 'string' && (sink in itemSinkLabels || unitSinks.has(sink))

export type GoldSinkEntry = GoldRankingEntry & ({ sink: keyof typeof itemSinkLabels, item_def_id: string } |
  { sink: 'stall_tax' | 'pawn_listing_fee' | 'pawn_tax' | 'land_tax' | 'land_recovery' | 'salon' | 'blessing' | 'other', item_def_id?: never })

export type GoldSinks = GoldRanking<GoldSinkEntry>

export function goldSinkKey(entry: GoldSinkEntry): string {
  return `${entry.sink}:${entry.item_def_id ?? ''}`
}

/** Kinds this dashboard does not know, retired ones included, join the 기타 row. */
function foldUnknownSinks(data: GoldSinks): GoldSinks {
  if (!Array.isArray(data.entries) || data.entries.every((entry) => knownSink(entry?.sink))) return data
  const named = (entry: GoldSinkEntry) => knownSink(entry?.sink) && entry.sink !== 'other'
  const rest = data.entries.filter((entry) => !named(entry))
  const other: GoldSinkEntry = {
    sink: 'other',
    name: '기타',
    quantity: rest.reduce((total, entry) => total + entry?.quantity, 0),
    gold: rest.reduce((total, entry) => total + entry?.gold, 0),
  }
  return { ...data, entries: [...data.entries.filter(named), other].sort((a, b) => b.gold - a.gold) }
}

export function parseGoldSinks(value: unknown, hours: GoldHours): GoldSinks {
  if (!value || typeof value !== 'object') throw new Error('Invalid gold sinks response')
  const data = foldUnknownSinks(value as GoldSinks)
  const named = (id: unknown) => typeof id === 'string' && id.trim().length > 0
  if (!hasValidGoldRanking(data, hours, goldSinkKey, (entry) => entry.sink in itemSinkLabels
    ? named(entry.item_def_id)
    : unitSinks.has(entry.sink) && entry.item_def_id === undefined)) {
    throw new Error('Invalid gold sinks response')
  }
  return data
}

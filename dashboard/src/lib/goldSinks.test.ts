import { describe, expect, it } from 'vitest'
import { goldPeriods } from './metrics'
import { goldSinkKey, parseGoldSinks } from './goldSinks'

const until = 1_800_000_000
const entries = [
  { sink: 'item_purchase', item_def_id: 'iron_sword', name: '철검', quantity: 2, gold: 8000 },
  { sink: 'land_recovery', name: '토지 체납 복구 비용', quantity: 1, gold: 6000 },
  { sink: 'item_buyback', item_def_id: 'iron_sword', name: '철검', quantity: 1, gold: 4000 },
  { sink: 'land_tax', name: '토지세', quantity: 1, gold: 2000 },
  { sink: 'salon', name: '미장원 외형 변경', quantity: 1, gold: 1000 },
  { sink: 'blessing', name: '순간이동 주문서 축복', quantity: 1, gold: 500 },
  { sink: 'stall_tax', name: '가판 판매 수수료', quantity: 2, gold: 15 },
  { sink: 'other', name: '기타', quantity: 1, gold: 10 },
  { sink: 'pawn_tax', name: '전당포 판매세', quantity: 1, gold: 4 },
  { sink: 'pawn_listing_fee', name: '전당포 등록 수수료', quantity: 1, gold: 1 },
]
const data = { from: until - 86400, until, collection_started_at: until - 3600, total_gold: 21530, entries }

describe('gold consumption ranking', () => {
  it.each(goldPeriods)('accepts $label and distinguishes purchases from buybacks of the same item', ({ hours }) => {
    const response = { ...data, from: until - hours * 3600 }
    const parsed = parseGoldSinks(response, hours)
    expect(parsed).toEqual(response)
    expect(new Set(parsed.entries.map(goldSinkKey)).size).toBe(entries.length)
  })

  it('accepts empty and zero-value periods during the first collection hour', () => {
    const response = { ...data, collection_started_at: until + 120, entries: [], total_gold: 0 }
    expect(parseGoldSinks(response, 24)).toEqual(response)
    expect(parseGoldSinks({ ...response, entries: [{ ...entries[0], gold: 0 }] }, 24).entries).toHaveLength(1)
  })

  it('shows kinds it does not know as one 기타 row', () => {
    const response = {
      ...data,
      total_gold: 21530 + 30000 + 25000,
      entries: [
        { sink: 'npc_outfit', npc_id: 'rica', name: 'rica의 옷 한 벌', quantity: 1, gold: 30000 },
        { sink: 'npc_outfit', npc_id: 'karl', name: 'karl의 옷 한 벌', quantity: 1, gold: 25000 },
        ...entries,
      ],
    }
    const parsed = parseGoldSinks(response, 24)
    expect(parsed.entries[0]).toEqual({ sink: 'other', name: '기타', quantity: 3, gold: 55010 })
    expect(parsed.entries).toHaveLength(entries.length)
    expect(parsed.total_gold).toBe(response.total_gold)
  })

  it('rejects invalid totals, periods, categories, quantities, duplicate keys and ordering', () => {
    for (const invalid of [
      { total_gold: 1 }, { from: until }, { collection_started_at: -1 }, { collection_started_at: until + 3600 },
      { from: data.from + 1, until: until + 1 }, { entries: [...entries].reverse() },
      { entries: [entries[0], entries[0]], total_gold: 16000 },
      { entries: [{ ...entries[0], item_def_id: '' }], total_gold: 8000 },
      { entries: [{ ...entries[0], item_def_id: undefined }], total_gold: 8000 },
      { entries: [{ ...entries[1], item_def_id: 'iron_sword' }], total_gold: 6000 },
      { entries: [{ ...entries[7], item_def_id: 'iron_sword' }], total_gold: 10 },
      ...[0, -1, 1.5, Number.MAX_SAFE_INTEGER + 1].map((quantity) => ({ entries: [{ ...entries[0], quantity }], total_gold: 8000 })),
      ...[-1, Infinity, Number.MAX_SAFE_INTEGER + 1].map((gold) => ({ entries: [{ ...entries[0], gold }], total_gold: gold })),
    ]) expect(() => parseGoldSinks({ ...data, ...invalid }, 24)).toThrow()
  })
})

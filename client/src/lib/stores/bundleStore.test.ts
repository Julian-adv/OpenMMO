import { afterEach, expect, it } from 'vitest'
import { get } from 'svelte/store'
import {
  applyBundle,
  bundleRefresh,
  clearBundle,
  expectBundle,
  openedBundle,
} from './bundleStore'

function slot(instance_id: number, quantity: number) {
  return {
    instance_id,
    quantity,
    item_def_id: 'apple',
    enchant: 0,
  }
}

afterEach(() => {
  clearBundle()
})

it('applies ordered changes only to the open bundle', () => {
  expectBundle(1)
  const first = { bundle_id: 1, version: 1, items: [slot(10, 3), slot(11, 2)] }
  applyBundle(first)
  applyBundle({
    bundle_id: 1,
    version: 2,
    items: [slot(10, 1), slot(12, 4)],
    removed: [11],
  })
  applyBundle(first)
  applyBundle({ ...first, bundle_id: 2 })
  expect(get(openedBundle)?.items).toEqual([slot(10, 1), slot(12, 4)])
  expect(clearBundle(2)).toBe(false)
  expect(clearBundle(1)).toBe(true)
  applyBundle(first)
  expect(get(openedBundle)).toBeNull()
})

it('requests a fresh list on a version gap without overwriting the selection', () => {
  expectBundle(1)
  const first = { bundle_id: 1, version: 1, items: [slot(10, 3)] }
  applyBundle(first)
  applyBundle({ ...first, version: 3, items: [], removed: [10] })
  expect(get(bundleRefresh)).toBe(1)
  expect(get(openedBundle)).toEqual(first)
  expectBundle(1)
  applyBundle({ ...first, version: 3, items: [slot(11, 1)] })
  expect(get(bundleRefresh)).toBeNull()
  expect(get(openedBundle)?.items).toEqual([slot(11, 1)])
})

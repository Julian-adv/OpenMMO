import { get, writable } from 'svelte/store'
import type { ItemInstance } from '../network/networkTypes'

type Contents = { bundle_id: number; version: number; items: ItemInstance[] }
export const openedBundle = writable<Contents | null>(null)
export const bundleRefresh = writable<number | null>(null)
let expected: number | null = null

export function expectBundle(id: number) {
  if (expected !== id) openedBundle.set(null)
  expected = id
  bundleRefresh.set(null)
}

export function clearBundle(id?: number) {
  if (id !== undefined && id !== expected) return false
  expected = null
  openedBundle.set(null)
  bundleRefresh.set(null)
  return true
}

export function applyBundle(data: Contents & { removed?: number[] | null }) {
  if (data.bundle_id !== expected) return
  const old = get(openedBundle)
  if (old && old.version > data.version) return
  if (data.removed == null) {
    openedBundle.set(data)
    return
  }
  if (old?.version === data.version) return
  if (!old || data.version !== old.version + 1) {
    bundleRefresh.set(data.bundle_id)
    return
  }
  const items = new Map(old.items.map((i) => [i.instance_id, i]))
  for (const id of data.removed) items.delete(id)
  for (const item of data.items) items.set(item.instance_id, item)
  openedBundle.set({ ...data, items: [...items.values()] })
}

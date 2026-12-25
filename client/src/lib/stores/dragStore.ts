import { writable } from 'svelte/store'
import { getItemDef } from '../data/itemDefs'
import type { EquipSlot, ItemInstance } from '../network/networkTypes'
import { assignQuickslot, type QuickslotEntry } from './quickslotStore'
import { watchMode } from './watchStore'

export const FALLBACK_ICON = 'icon_frame.png'

export type ItemDragMeta = {
  instanceId: number
  defId: string
  enchant: number
  equipSlot: EquipSlot | null
  source:
    | { type: 'bag' }
    | { type: 'equipped'; slot: EquipSlot }
    | { type: 'rack' }
    | { type: 'storage' }
    | { type: 'bundle' }
  icon: string
  /** Icons and quantities for a multi-item selection. */
  groupItems?: { icon: string; quantity: number }[]
}

export type SkillDragMeta = {
  skill: Extract<QuickslotEntry, { skill: string }>['skill']
  source: { type: 'skill' }
  icon: string
}

export type DragMeta = ItemDragMeta | SkillDragMeta

export const dragMeta = writable<DragMeta | null>(null)
export const dragPos = writable({ x: 0, y: 0 })

export function isSlotCompatible(
  itemSlot: EquipSlot | null,
  targetSlot: EquipSlot
): boolean {
  if (!itemSlot) return false
  if (itemSlot === targetSlot) return true
  if (itemSlot === 'ring' && targetSlot === 'ring_left') return true
  return false
}

export function pointInRect(x: number, y: number, r: DOMRect): boolean {
  return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

/** Grow a rect outward by `m` px on every side (for forgiving hit-testing). */
export function inflateRect(r: DOMRect, m: number): DOMRect {
  return new DOMRect(r.x - m, r.y - m, r.width + 2 * m, r.height + 2 * m)
}

/** Nearest quickslot within the bar's forgiving drop zone, or -1. */
export function quickslotAt(x: number, y: number): number {
  // Rect-test the bar before listing the slots: this runs on every pointermove
  // and usually misses.
  const bar =
    document.querySelector<HTMLElement>('[data-quickslot]')?.parentElement
  if (
    !bar ||
    !pointInRect(x, y, inflateRect(bar.getBoundingClientRect(), 12))
  ) {
    return -1
  }
  let best = -1
  let bestDist = Infinity
  for (const el of bar.querySelectorAll<HTMLElement>('[data-quickslot]')) {
    const r = el.getBoundingClientRect()
    const dx = (r.left + r.right) / 2 - x
    const dy = (r.top + r.bottom) / 2 - y
    const dist = dx * dx + dy * dy
    if (dist < bestDist) {
      bestDist = dist
      best = Number(el.dataset.quickslot)
    }
  }
  return best
}

export function isOverSelector(
  selector: string,
  x: number,
  y: number
): boolean {
  for (const el of document.querySelectorAll(selector)) {
    if (pointInRect(x, y, el.getBoundingClientRect())) return true
  }
  return false
}

export function isOverInventory(x: number, y: number): boolean {
  return isOverSelector(
    '[data-panel="inventory"], [data-panel="inventoryBundle"]',
    x,
    y
  )
}

export function isOverAnyDialog(x: number, y: number): boolean {
  return isOverSelector('[role="dialog"]', x, y)
}

export function canBindQuickslot(meta: DragMeta): boolean {
  return (
    'skill' in meta ||
    (meta.groupItems === undefined &&
      meta.source.type !== 'storage' &&
      meta.source.type !== 'bundle' &&
      meta.source.type !== 'rack')
  )
}

export function dragItemIcons(
  items: readonly Pick<ItemInstance, 'item_def_id' | 'quantity'>[]
) {
  const quantities = new Map<string, number>()
  for (const { item_def_id, quantity } of items) {
    quantities.set(item_def_id, (quantities.get(item_def_id) ?? 0) + quantity)
  }
  return Array.from(quantities, ([id, quantity]) => ({
    icon: getItemDef(id)?.icon ?? FALLBACK_ICON,
    quantity,
  }))
}

const DRAG_THRESHOLD_SQ = 64

export function startDrag(
  e: PointerEvent,
  meta: DragMeta,
  onDrop?: (x: number, y: number) => void,
  /** Click below the drag threshold; do not also bind a native click handler. */
  onClick?: () => void
) {
  if (watchMode) return
  const target = e.currentTarget as HTMLElement
  target.setPointerCapture(e.pointerId)
  const startX = e.clientX
  const startY = e.clientY
  let started = false
  let ended = false
  const pos = { x: 0, y: 0 }

  function onMove(me: PointerEvent) {
    if (me.pointerId !== e.pointerId) return
    me.preventDefault()
    const dx = me.clientX - startX
    const dy = me.clientY - startY
    if (!started && dx * dx + dy * dy < DRAG_THRESHOLD_SQ) return
    if (!started) {
      started = true
      dragMeta.set(meta)
    }
    pos.x = me.clientX
    pos.y = me.clientY
    dragPos.set(pos)
  }

  function removeListeners() {
    target.removeEventListener('pointermove', onMove)
    target.removeEventListener('pointerup', onEnd)
    target.removeEventListener('pointercancel', onEnd)
    target.removeEventListener('lostpointercapture', onLostCapture)
    window.removeEventListener('blur', onLostCapture)
    window.removeEventListener('keydown', onKeydown)
  }

  function onEnd(ue: PointerEvent) {
    if (ue.pointerId !== e.pointerId) return
    ended = true
    removeListeners()
    if (target.hasPointerCapture(ue.pointerId)) {
      target.releasePointerCapture(ue.pointerId)
    }
    if (ue.type !== 'pointercancel') {
      if (started) {
        // Quickslots take priority over source-specific drop targets.
        const qsIndex = quickslotAt(ue.clientX, ue.clientY)
        if (qsIndex < 0) {
          onDrop?.(ue.clientX, ue.clientY)
        } else if (canBindQuickslot(meta)) {
          assignQuickslot(
            qsIndex,
            'skill' in meta
              ? { skill: meta.skill }
              : { defId: meta.defId, enchant: meta.enchant }
          )
        }
      } else {
        onClick?.()
      }
    }
    dragMeta.set(null)
  }

  function onLostCapture() {
    if (ended) return
    ended = true
    removeListeners()
    if (target.hasPointerCapture(e.pointerId)) {
      target.releasePointerCapture(e.pointerId)
    }
    dragMeta.set(null)
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') onLostCapture()
  }

  target.addEventListener('pointermove', onMove)
  target.addEventListener('pointerup', onEnd)
  target.addEventListener('pointercancel', onEnd)
  target.addEventListener('lostpointercapture', onLostCapture)
  window.addEventListener('blur', onLostCapture)
  window.addEventListener('keydown', onKeydown)
  return onLostCapture
}

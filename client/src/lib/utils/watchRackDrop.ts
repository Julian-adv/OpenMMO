import { get } from 'svelte/store'
import { networkManager } from '../network/socket'
import { isOverSelector } from '../stores/dragStore'
import { uniformWardrobe } from '../stores/maidStore'
import { watchRack } from '../stores/watchDutyStore'

/** With the rack window open, a lent piece goes back on the rack. */
export function putOnWatchRack(itemDefId: string): boolean {
  const rack = get(watchRack)
  if (!rack?.owed.includes(itemDefId)) return false
  networkManager.sendWatchRackMove(rack.objectId, itemDefId, false, false)
  return true
}

/** A lent piece dropped on the open rack window goes back on the rack. */
export function returnToWatchRack(
  itemDefId: string,
  x: number,
  y: number
): boolean {
  if (!isOverSelector('[data-watch-rack]', x, y)) return false
  return putOnWatchRack(itemDefId)
}

export function putInUniformWardrobe(itemId: number): boolean {
  const wardrobe = get(uniformWardrobe)
  if (!wardrobe?.returnable) return false
  if (!wardrobe.borrowed.some((item) => item.item_id === itemId)) return false
  networkManager.sendUniformWardrobeMove(
    wardrobe.wardrobe_id,
    itemId,
    false,
    false
  )
  return true
}

export function returnToUniformWardrobe(
  itemId: number,
  x: number,
  y: number
): boolean {
  if (!isOverSelector('[data-uniform-wardrobe]', x, y)) return false
  return putInUniformWardrobe(itemId)
}

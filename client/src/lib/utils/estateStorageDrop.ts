import { get, writable } from 'svelte/store'
import { getItemDef } from '../data/itemDefs'
import { isEstateStorageItem } from '../data/estateFurnitureDefs'
import { translate } from '../i18n'
import { networkManager } from '../network/socket'
import type {
  BagLineItem,
  EstateChestState,
  ItemInstance,
} from '../network/networkTypes'
import { isOverSelector } from '../stores/dragStore'
import {
  estateChestError,
  estateChestPending,
  openEstateChest,
} from '../stores/estateStorageStore'
import { inventoryStore } from '../stores/inventoryStore'
import { splitItemLines } from '../components/inventoryGroups'

export type PendingEstateDeposit = {
  item: ItemInstance
  max: number
}

export const pendingEstateDeposit = writable<PendingEstateDeposit | null>(null)

export function isBlockedEstateDeposit(itemDefId: string): boolean {
  const def = getItemDef(itemDefId)
  return isEstateStorageItem(itemDefId) || def?.untradeable === true
}

function baseUnitWeight(itemDefId: string): number {
  return getItemDef(itemDefId)?.weight ?? 1
}

export function estateStorageWeight(chest: EstateChestState): number {
  return chest.items.reduce(
    (sum, item) => sum + baseUnitWeight(item.item_def_id) * item.quantity,
    0
  )
}

export function fitTransferQty(
  quantity: number,
  remainingWeight: number,
  unitWeight: number
): number {
  if (unitWeight <= 0) return quantity
  return Math.min(
    quantity,
    Math.max(0, Math.floor((remainingWeight + 0.001) / unitWeight))
  )
}

function maxEstateDepositQty(
  chest: EstateChestState,
  item: ItemInstance
): number {
  return fitTransferQty(
    item.quantity,
    chest.max_weight - estateStorageWeight(chest),
    baseUnitWeight(item.item_def_id)
  )
}

function submitEstateTransfer(
  chest: EstateChestState,
  deposits: BagLineItem[],
  withdrawals: BagLineItem[]
): void {
  estateChestPending.set(true)
  estateChestError.set(null)
  networkManager.sendTransferEstateItems(
    chest.chest_id,
    deposits,
    withdrawals,
    chest.revision
  )
}

export function sendEstateTransfer(
  chest: EstateChestState,
  direction: 'deposit' | 'withdraw',
  item: ItemInstance,
  qty: number
): void {
  if (qty < 1 || get(estateChestPending)) return
  const source = direction === 'deposit' ? get(inventoryStore).bag : chest.items
  const lines = splitItemLines(source, item, qty)
  if (lines.length === 0) return
  submitEstateTransfer(
    chest,
    direction === 'deposit' ? lines : [],
    direction === 'withdraw' ? lines : []
  )
}

function isOverEstateStorage(x: number, y: number): boolean {
  return isOverSelector('[data-panel="storage"]', x, y)
}

function depositBlockedMessage(chest: EstateChestState): string {
  return translate(
    chest.family
      ? 'estateStorage.familyDepositBlocked'
      : 'estateStorage.taxOverdue'
  )
}

export function depositItemToEstateStorage(
  item: ItemInstance,
  x: number,
  y: number
): boolean {
  if (!isOverEstateStorage(x, y)) return false
  const chest = get(openEstateChest)
  if (!chest || get(estateChestPending)) return true
  if (!chest.can_deposit) {
    estateChestError.set(depositBlockedMessage(chest))
    return true
  }
  if (isBlockedEstateDeposit(item.item_def_id)) {
    estateChestError.set(translate('estateStorage.blockedItem'))
    return true
  }
  const max = maxEstateDepositQty(chest, item)
  if (max < 1) {
    estateChestError.set(translate('estateStorage.storageFull'))
    return true
  }
  estateChestError.set(null)
  if (max > 1) {
    pendingEstateDeposit.set({ item, max })
  } else {
    sendEstateTransfer(chest, 'deposit', item, 1)
  }
  return true
}

export function depositGroupToEstateStorage(
  ids: Iterable<number>,
  x: number,
  y: number
): boolean {
  if (!isOverEstateStorage(x, y)) return false
  const chest = get(openEstateChest)
  if (!chest || get(estateChestPending)) return true
  if (!chest.can_deposit) {
    estateChestError.set(depositBlockedMessage(chest))
    return true
  }
  const bagById = new Map(
    get(inventoryStore).bag.map((item) => [item.instance_id, item])
  )
  let remaining = chest.max_weight - estateStorageWeight(chest)
  const lines: BagLineItem[] = []
  let blockedCount = 0
  let overweightCount = 0
  for (const id of ids) {
    const item = bagById.get(id)
    if (!item) continue
    if (isBlockedEstateDeposit(item.item_def_id)) {
      blockedCount += 1
      continue
    }
    const unit = baseUnitWeight(item.item_def_id)
    if (unit > remaining + 0.001) {
      overweightCount += 1
      continue
    }
    remaining -= unit
    lines.push({ instance_id: item.instance_id, qty: 1 })
  }
  if (lines.length === 0) {
    estateChestError.set(
      translate(
        blockedCount > 0 && overweightCount === 0
          ? 'estateStorage.blockedItem'
          : 'estateStorage.storageFull'
      )
    )
    return true
  }
  submitEstateTransfer(chest, lines, [])
  return true
}

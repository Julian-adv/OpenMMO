import { npcNameById } from '../../data/traderDefs'
import {
  applyBundle,
  clearBundle,
  openedBundle,
} from '../../stores/bundleStore'
import { translate } from '../../i18n'
import { get } from 'svelte/store'
import { watchMode } from '../../stores/watchStore'
import { updatePlayer } from '../../stores/gameStore'
import { playPropSound } from '../../managers/sfxManager'
import {
  type GroundItemData,
  groundItemManager,
  nowMs,
} from '../../managers/groundItemManager'
import { setInventory, playerGold } from '../../stores/inventoryStore'
import { queueEnchantSuccess } from '../../stores/enchantSuccessStore'
import { stallManager } from '../../managers/stallManager'
import { tipHatManager } from '../../managers/tipHatManager'
import {
  handlePawnshopCollected,
  handlePawnshopDone,
  handlePawnshopPage,
  handlePawnshopRefused,
  handlePawnshopState,
  pendingPawnNotice,
  refreshPawnshop,
} from '../../stores/pawnshopStore'
import { closeStallPanel, openStall } from '../../stores/stallStore'
import { getItemDef, itemDisplayName } from '../../data/itemDefs'
import {
  shopSession,
  applyDealUpdate,
  setMerchantDeals,
  wasShopRequested,
  pendingTradeOffer,
  type BuybackEntry,
} from '../../stores/tradeStore'
import {
  dismissTradeRequest,
  enqueueTradeRequest,
  playerTrade,
  playerTradeError,
} from '../../stores/playerTradeStore'
import { applyImpoundState, openImpound } from '../../stores/impoundStore'
import type { ServerGroundItem } from '../networkTypes'
import {
  type HandlerMap,
  actorName,
  addSystemMessage,
  aliasHandlers,
  getGameState,
  isSelfPlayer,
} from './context'

function mapBuyback(
  entries:
    | {
        entry_id: number
        item_def_id: string
        enchant: number
        price: number
        quantity: number
      }[]
    | undefined
): BuybackEntry[] {
  return (entries ?? []).map((e) => ({
    entryId: e.entry_id,
    itemDefId: e.item_def_id,
    enchant: e.enchant,
    price: Number(e.price),
    quantity: e.quantity,
  }))
}

let petFetchSeq = 0

function sendPetAfter(ownerId: number, item: GroundItemData, treat?: number) {
  const { x, z } = item.position
  updatePlayer(ownerId, { petFetch: { x, z, seq: ++petFetchSeq, treat } })
}

function announceGroundItem(
  action: 'droppedItem' | 'pickedUpItem',
  name: string,
  itemDefId: string,
  quantity: number
) {
  addSystemMessage(
    translate(`system.${action}`, {
      name,
      item: itemDisplayName(itemDefId),
      amount: quantity > 1 ? ` x${quantity}` : '',
    })
  )
}

function reportPickup(
  item: GroundItemData | undefined,
  pickerId: number | null | undefined,
  petName?: string | null,
  remaining = 0
) {
  if (!item || pickerId == null) return
  if (petName != null) sendPetAfter(pickerId, item)
  // The server reports partial pickups and payouts to the owner.
  if (
    isSelfPlayer(pickerId) &&
    (remaining > 0 || getItemDef(item.itemDefId)?.category === 'currency')
  )
    return
  announceGroundItem(
    'pickedUpItem',
    petName ?? actorName(pickerId),
    item.itemDefId,
    item.quantity - remaining
  )
}

export const economyHandlers: HandlerMap = {
  PlayerTradeRequested(data) {
    enqueueTradeRequest(data.requester_id, data.requester_name)
  },
  PlayerTradeRequestResult(data) {
    addSystemMessage(data.message, { autoTranslate: true })
  },
  PlayerTradeUpdate(data) {
    dismissTradeRequest(data.state.them.player_id)
    playerTrade.set(data.state)
  },
  PlayerTradeEnded(data) {
    playerTrade.set(null)
    playerTradeError.set(null)
    addSystemMessage(data.message, { autoTranslate: true })
  },
  PlayerTradeError(data) {
    playerTradeError.set(data.message)
  },
  ImpoundOffered(data) {
    openImpound(data.npc_player_id)
  },
  ImpoundState(data) {
    applyImpoundState(data)
  },
  EquipmentEnchantSucceeded(data) {
    queueEnchantSuccess(data.player_id, data.weapon)
  },
  ...aliasHandlers(['InventoryState', 'InventoryUpdated'], (data) => {
    setInventory(data.inventory)
  }),
  ShelterFeeding(data) {
    const food = groundItemManager.items.get(data.instance_id)
    if (!food) return
    food.feedingUntil = nowMs() + 7000
    if (data.owner != null) {
      sendPetAfter(data.owner, food, data.instance_id)
    } else groundItemManager.shelterMeals.set(data.kind, data.instance_id)
  },
  BundleContents(data) {
    const old = get(openedBundle)
    if (
      data.removed == null &&
      old &&
      old.bundle_id === data.bundle_id &&
      old.version < data.version
    )
      addSystemMessage(translate('bundle.changed'))
    applyBundle(data)
  },
  BundleClosed(data) {
    if (clearBundle(data.bundle_id))
      addSystemMessage(translate('bundle.unreachable'))
  },
  BundleTaken(data) {
    if (data.partial) addSystemMessage(translate('bundle.partial'))
  },
  GroundItemSpawned(data) {
    const item = data.item as ServerGroundItem
    groundItemManager.spawn(item, { animateSpawn: true })
    if (item.dropped_by != null) {
      announceGroundItem(
        'droppedItem',
        actorName(item.dropped_by),
        item.item_def_id,
        item.quantity
      )
    } else if (getItemDef(item.item_def_id)?.category === 'dungeon_key') {
      playPropSound('keyDrop')
    }
  },
  GroundItemAppeared(data) {
    groundItemManager.spawn(data.item as ServerGroundItem)
  },
  GroundItemRemoved(data) {
    const taken =
      data.picked_up_by != null
        ? groundItemManager.items.get(data.instance_id)
        : undefined
    clearBundle(data.instance_id)
    groundItemManager.remove(data.instance_id)
    reportPickup(taken, data.picked_up_by, data.pet_name)
  },
  GroundItemQuantityChanged(data) {
    const pile = groundItemManager.items.get(data.instance_id)
    groundItemManager.setQuantity(data.instance_id, data.quantity)
    reportPickup(pile, data.picked_up_by, data.pet_name, data.quantity)
  },
  GroundItemClaimEnded(data) {
    groundItemManager.endClaim(data.instance_id)
  },
  InnBill(data) {
    shopSession.set({
      innBill: { amount: Number(data.amount), itemDefId: data.item_def_id },
      merchantPlayerId: data.npc_player_id,
      merchantName: npcNameById('chef'),
      catalog: [],
      sellRatePercent: 0,
      priceIndexPercent: 100,
      wishlist: [],
      stock: [],
      buyback: [],
    })
  },
  ShopState(data) {
    const session = {
      merchantPlayerId: data.merchant_player_id,
      merchantName: data.merchant_name,
      catalog: data.catalog ?? [],
      sellRatePercent: data.sell_rate_percent,
      priceIndexPercent: data.price_index_percent ?? 100,
      wishlist: data.wishlist ?? [],
      stock: (data.stock ?? []).map(
        (entry: { item_def_id: string; quantity: number }) => ({
          itemDefId: entry.item_def_id,
          quantity: entry.quantity,
        })
      ),
      buyback: mapBuyback(data.buyback),
    }
    setMerchantDeals(data.merchant_player_id, data.active_deals ?? [])
    // Open directly if requested or already open; unsolicited NPC offers show a toast.
    const current = get(shopSession)
    if (
      watchMode ||
      wasShopRequested(data.merchant_player_id) ||
      current?.merchantPlayerId === data.merchant_player_id
    ) {
      shopSession.set(session)
    } else {
      pendingTradeOffer.set({ session, offeredAt: Date.now() })
    }
  },
  GoldUpdate(data) {
    playerGold.set(Number(data.gold))
  },
  GoldGained(data) {
    const state = getGameState()
    const playerId = state.currentPlayer?.id
    if (playerId) {
      updatePlayer(playerId, {
        lastGoldInfo: {
          amount: Number(data.amount),
          trigger: (state.currentPlayer?.lastGoldInfo?.trigger ?? 0) + 1,
        },
      })
    }
  },
  TradeError(data) {
    addSystemMessage(data.message, {
      localization: data.localization,
      autoTranslate: true,
    })
  },
  DealUpdated(data) {
    applyDealUpdate(
      data.merchant_player_id,
      data.item_def_id,
      data.kind,
      data.modifier_pct,
      data.expires_in_secs
    )
  },
  BuybackUpdated(data) {
    shopSession.update((session) =>
      session && session.merchantPlayerId === data.merchant_player_id
        ? { ...session, buyback: mapBuyback(data.buyback) }
        : session
    )
  },
  ...aliasHandlers(['StallPlaced', 'StallAppeared'], (data) => {
    stallManager.spawn(data.stall)
  }),
  StallRemoved(data) {
    stallManager.remove(data.stall_id)
    if (get(openStall)?.stall_id === data.stall_id) closeStallPanel()
  },
  StallSignChanged(data) {
    stallManager.setSign(data.stall_id, data.sign)
  },
  StallState(data) {
    openStall.set(data)
  },
  PawnshopState: handlePawnshopState,
  PawnshopPage: handlePawnshopPage,
  PawnshopDone: handlePawnshopDone,
  PawnshopCollected(data) {
    handlePawnshopCollected(data.copper)
  },
  PawnshopRefused(data) {
    handlePawnshopRefused(data.reason)
  },
  PawnshopNotice(data) {
    pendingPawnNotice.set(data)
    refreshPawnshop()
  },
  ...aliasHandlers(['TipHatPlaced', 'TipHatAppeared'], (data) => {
    tipHatManager.spawn(data.tip_hat)
  }),
  TipHatRemoved(data) {
    tipHatManager.remove(data.tip_hat_id)
  },
}

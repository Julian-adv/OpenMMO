<script lang="ts">
  import { locale, t } from '../i18n'
  import { npcDisplayName } from '../i18n/npcs'
  import { SvelteMap } from 'svelte/reactivity'
  import './tradePanel.css'
  import { get } from 'svelte/store'
  import { assetUrl } from '../utils/assetUrl'
  import {
    shopSession,
    shopDeals,
    dealKey,
    type BuybackEntry,
    type DealKind,
  } from '../stores/tradeStore'
  import {
    furnitureShop,
    furnitureBasket,
    furnitureBasketTotal,
    furnitureCart,
    furniturePurchasePending,
    furnitureShopError,
    furnitureProduct,
    addFurnitureItemToBasket,
    removeFurnitureItemFromBasket,
  } from '../stores/furnitureShopStore'
  import { gameStore } from '../stores/gameStore'
  import { remotePlayerManager } from '../managers/remotePlayerManager'
  import { inventoryStore, playerGold } from '../stores/inventoryStore'
  import {
    displayName,
    itemDisplayName,
    getItemDef,
    innSpecials,
    type ItemDefinition,
  } from '../data/itemDefs'
  import { getNpcCapabilities } from '../data/traderDefs'
  import {
    exchangePrice,
    getMerchantByNpcName,
    isStockedByAnyMerchant,
  } from '../data/merchantDefs'
  import {
    DEAL_MAX_HALF_BAND_PCT,
    MAX_TRADE_DISTANCE_METERS,
  } from '../data/tradeConstants'
  import GoldAmount from './GoldAmount.svelte'
  import TradeAmount from './TradeAmount.svelte'
  import LandTaxDetails from './LandTaxDetails.svelte'
  import LandGoldDialog from './LandGoldDialog.svelte'
  import FamilyFoundSection from './FamilyFoundSection.svelte'
  import {
    landAccount,
    landAccountError,
    landTransferPending,
  } from '../stores/landAccountStore'
  import { itemTooltip } from '../actions/itemTooltip'
  import { draggablePanel } from '../actions/draggablePanel'
  import { networkManager } from '../network/socket'
  import { watchMode } from '../stores/watchStore'
  import QuantityPopup from './QuantityPopup.svelte'
  import {
    groupBagForSelection,
    createGroupAllocator,
    type SelectableGroup,
  } from './inventoryGroups'

  const session = $derived($shopSession)
  const traderName = $derived(
    session ? npcDisplayName(session.merchantName, $locale) : ''
  )
  const merchant = $derived(
    session ? getMerchantByNpcName(session.merchantName) : undefined
  )
  const specials = $derived(
    merchant?.id === 'miriel' || merchant?.id === 'cocoly' ? innSpecials : []
  )
  let orderSentAt = $state(0)

  function confirmBill() {
    if (watchMode || !session?.innBill || $playerGold < session.innBill.amount)
      return
    networkManager.sendPayInnBill(session.merchantPlayerId)
    shopSession.set(null)
  }

  function orderSpecial(itemDefId: string) {
    if (watchMode || !session || Date.now() - orderSentAt < 1500) return
    networkManager.sendOrderInnMeal(session.merchantPlayerId, itemDefId)
    orderSentAt = Date.now()
  }

  const currencyItem = $derived(merchant?.currencyItem)
  const currencyBalance = $derived(
    currencyItem
      ? $inventoryStore.bag
          .filter((item) => item.item_def_id === currencyItem && !item.locked)
          .reduce((sum, item) => sum + item.quantity, 0)
      : $playerGold
  )
  const isFurnitureShop = $derived(
    session?.merchantName === furnitureShop.clerkNpcName
  )
  const furnitureCheckoutPending = $derived(
    isFurnitureShop && $furniturePurchasePending
  )
  const buyCatalog = $derived(
    isFurnitureShop
      ? furnitureShop.products.map((product) => product.itemDefId)
      : (session?.catalog ?? [])
  )
  const isRegistrar = $derived(
    session !== null &&
      getNpcCapabilities(session.merchantName).traderId === 'steward'
  )
  const registrarMerchantId = $derived(
    isRegistrar ? session?.merchantPlayerId : undefined
  )
  const activeMerchantId = $derived(
    session && session.merchantPlayerId >= 0 ? session.merchantPlayerId : null
  )
  let transfer = $state<'deposit' | 'withdraw' | null>(null)

  $effect(() => {
    const merchantId = registrarMerchantId
    transfer = null
    if (watchMode || merchantId === undefined || merchantId < 0) return
    networkManager.sendLandAccount(merchantId)
    const timer = setInterval(() => {
      if (!get(landTransferPending)) networkManager.sendLandAccount(merchantId)
    }, 8000)
    return () => clearInterval(timer)
  })

  function confirmTransfer(amount: number) {
    if (watchMode || !session || !transfer || $landTransferPending) return
    landTransferPending.set(true)
    landAccountError.set(null)
    networkManager.sendLandTransfer(
      session.merchantPlayerId,
      amount,
      transfer === 'deposit'
    )
    transfer = null
  }

  interface CartEntry {
    kind: 'buy' | 'sell' | 'buyback'
    itemDefId: string
    groupKey?: string
    entryId?: number
    enchant?: number
    qty: number
    unitPrice: number
    dealPct?: number
  }

  interface PendingAdd {
    kind: 'buy' | 'sell'
    itemDefId: string
    group?: SelectableGroup
    def: ItemDefinition
    max: number
    defaultQty?: number
    unitPrice: number
  }

  let cart = $state<CartEntry[]>([])
  const cartEntries: CartEntry[] = $derived(
    isFurnitureShop ? [...$furnitureCart, ...cart] : cart
  )
  let pendingAdd = $state<PendingAdd | null>(null)
  let portraitFailed = $state(false)
  let now = $state(Date.now())

  let lastMerchantId: number | null = null
  $effect(() => {
    const id = session?.merchantPlayerId ?? null
    if (id !== lastMerchantId) {
      lastMerchantId = id
      cart = []
      pendingAdd = null
      portraitFailed = false
      orderSentAt = 0
    }
  })

  const portraitSrc = $derived.by(() => {
    if (!session || merchant?.id === 'pet_keeper') return null
    const traderId = session.innBill
      ? 'chef'
      : getNpcCapabilities(session.merchantName).traderId
    return traderId ? assetUrl(`/portraits/${traderId}.webp`) : null
  })

  const isResident = $derived(session !== null && session.wishlist.length > 0)

  $effect(() => {
    const merchantId = activeMerchantId
    if (merchantId === null) return
    const timer = setInterval(() => {
      now = Date.now()
      const me = get(gameStore).currentPlayer
      const merchant = remotePlayerManager.players.get(merchantId)
      if (!me || !merchant) {
        shopSession.set(null)
        return
      }
      const dx = me.position.x - merchant.position.x
      const dz = me.position.z - merchant.position.z
      if (dx * dx + dz * dz > MAX_TRADE_DISTANCE_METERS ** 2) {
        shopSession.set(null)
      }
    }, 300)
    return () => clearInterval(timer)
  })

  const sellEntries = $derived.by((): SelectableGroup[] => {
    if (
      !session ||
      isRegistrar ||
      session.sellRatePercent === 0 ||
      currencyItem
    )
      return []
    const wishlist = session.wishlist
    return groupBagForSelection(
      $inventoryStore.bag.filter((item) => !item.locked && !item.lent)
    ).filter((group) => {
      const basePrice = getItemDef(group.itemDefId)?.basePrice ?? 0
      return (
        basePrice > 0 &&
        (wishlist.length === 0 || wishlist.includes(group.itemDefId))
      )
    })
  })

  $effect(() => {
    const remaining = new SvelteMap(
      sellEntries.map((group) => [group.key, group.totalQty])
    )
    const buybackQty = new SvelteMap(
      (session?.buyback ?? []).map((e) => [e.entryId, e.quantity])
    )
    const next = cart.flatMap((entry) => {
      if (entry.kind === 'buyback') {
        // A later sale can merge into the entry, or a buyback elsewhere can take it.
        const qty = buybackQty.get(entry.entryId ?? -1)
        if (qty === undefined) return []
        return [qty === entry.qty ? entry : { ...entry, qty }]
      }
      if (entry.kind !== 'sell') return [entry]
      const key = entry.groupKey ?? ''
      const available = remaining.get(key) ?? 0
      const qty = Math.min(entry.qty, available)
      remaining.set(key, available - qty)
      return qty > 0 ? [qty === entry.qty ? entry : { ...entry, qty }] : []
    })
    if (
      next.length !== cart.length ||
      next.some((entry, index) => entry !== cart[index])
    )
      cart = next
    if (
      pendingAdd?.kind === 'sell' &&
      !remaining.has(pendingAdd.group?.key ?? '')
    )
      pendingAdd = null
  })

  function dealPct(itemDefId: string, kind: DealKind): number {
    if (!session || (isFurnitureShop && kind === 'buy')) return 0
    const deal = $shopDeals[dealKey(session.merchantPlayerId, itemDefId, kind)]
    if (!deal || deal.expiresAt <= now) return 0
    return deal.modifierPct
  }

  function isMarkup(kind: DealKind, pct: number): boolean {
    return kind === 'buy' ? pct > 0 : pct < 0
  }

  // Mirrors the server's integer price math (deals.rs / trade_base_price).
  function indexedBase(def: ItemDefinition): number {
    if (currencyItem && merchant) return exchangePrice(merchant, def.id) ?? 0
    const base = def.basePrice ?? 0
    if (!session || !def.consumable || !isStockedByAnyMerchant(def.id))
      return base
    return Math.max(1, Math.floor((base * session.priceIndexPercent) / 100))
  }

  function buyPrice(def: ItemDefinition, pct: number): number {
    const price = (indexedBase(def) * (100 + pct)) / 100
    return Math.max(1, currencyItem ? Math.ceil(price) : Math.floor(price))
  }

  function sellPrice(def: ItemDefinition, pct: number): number {
    if (!session) return 0
    const payout = Math.floor(
      ((def.basePrice ?? 0) * session.sellRatePercent * (100 + pct)) / 10000
    )
    // Merchants never pay above the cheapest possible buy (server sell_cap).
    const cap = isResident ? Infinity : buyPrice(def, -DEAL_MAX_HALF_BAND_PCT)
    return Math.max(1, Math.min(payout, cap))
  }

  const buyTotal = $derived(
    cartEntries.reduce(
      (sum, e) => (e.kind !== 'sell' ? sum + e.unitPrice * e.qty : sum),
      0
    )
  )
  const sellTotal = $derived(
    cartEntries.reduce(
      (sum, e) => (e.kind === 'sell' ? sum + e.unitPrice * e.qty : sum),
      0
    )
  )
  const netCost = $derived(buyTotal - sellTotal)
  const canConfirm = $derived(
    cartEntries.length > 0 &&
      netCost <= currencyBalance &&
      !furnitureCheckoutPending
  )

  const DEFAULT_BUY_QTY = 10

  function affordableQty(unitPrice: number): number {
    return Math.max(1, Math.floor(currencyBalance / Math.max(1, unitPrice)))
  }

  function addBuy(itemDefId: string, def: ItemDefinition, stockMax?: number) {
    if (watchMode) return
    if (isFurnitureShop) {
      addFurnitureItemToBasket(itemDefId)
      return
    }
    // The first added unit carries any haggled deal (single-use server-side).
    const pct = dealPct(itemDefId, 'buy')
    const hasDealEntry = cart.some(
      (e) => e.kind === 'buy' && e.itemDefId === itemDefId && e.dealPct
    )
    if (pct !== 0 && !hasDealEntry) {
      cart.push({
        kind: 'buy',
        itemDefId,
        qty: 1,
        unitPrice: buyPrice(def, pct),
        dealPct: pct,
      })
      return
    }
    const unitPrice = indexedBase(def)
    const max =
      stockMax !== undefined
        ? Math.max(1, stockMax - reservedBuyQty(itemDefId))
        : affordableQty(unitPrice)
    if (!def.stackable || max <= 1 || merchant?.id === 'pet_keeper') {
      addBuyUnits(itemDefId, unitPrice, 1)
      return
    }
    pendingAdd = {
      kind: 'buy',
      itemDefId,
      def,
      max,
      defaultQty: Math.min(max, DEFAULT_BUY_QTY, affordableQty(unitPrice)),
      unitPrice,
    }
  }

  function addBuyUnits(itemDefId: string, unitPrice: number, qty: number) {
    const existing = cart.find(
      (e) => e.kind === 'buy' && e.itemDefId === itemDefId && !e.dealPct
    )
    if (existing) {
      existing.qty += qty
    } else {
      cart.push({ kind: 'buy', itemDefId, qty, unitPrice })
    }
  }

  function addSell(group: SelectableGroup, def: ItemDefinition) {
    if (watchMode) return
    const pct = dealPct(group.itemDefId, 'sell')
    const hasDealEntry = cart.some(
      (e) => e.kind === 'sell' && e.itemDefId === group.itemDefId && e.dealPct
    )
    if (pct !== 0 && !hasDealEntry) {
      cart.push({
        kind: 'sell',
        itemDefId: group.itemDefId,
        groupKey: group.key,
        enchant: group.enchant,
        qty: 1,
        unitPrice: sellPrice(def, pct),
        dealPct: pct,
      })
      return
    }
    const max = group.totalQty - reservedQty(group.key)
    if (max <= 0) return
    const unitPrice = sellPrice(def, 0)
    if (max <= 1) {
      addSellUnits(group, unitPrice, 1)
      return
    }
    pendingAdd = {
      kind: 'sell',
      itemDefId: group.itemDefId,
      group,
      def,
      max,
      unitPrice,
    }
  }

  function addSellUnits(
    group: SelectableGroup,
    unitPrice: number,
    qty: number
  ) {
    const existing = cart.find(
      (e) => e.kind === 'sell' && e.groupKey === group.key && !e.dealPct
    )
    if (existing) {
      existing.qty += qty
    } else {
      cart.push({
        kind: 'sell',
        itemDefId: group.itemDefId,
        groupKey: group.key,
        enchant: group.enchant,
        qty,
        unitPrice,
      })
    }
  }

  function confirmPendingAdd(qty: number) {
    if (!pendingAdd) return
    const { kind, itemDefId, group, unitPrice } = pendingAdd
    if (kind === 'buy') {
      addBuyUnits(itemDefId, unitPrice, qty)
    } else if (group) {
      addSellUnits(group, unitPrice, qty)
    }
    pendingAdd = null
  }

  function cancelPendingAdd() {
    pendingAdd = null
  }

  function addBuyback(entry: BuybackEntry) {
    if (watchMode) return
    if (inCartBuyback(entry.entryId)) return
    cart.push({
      kind: 'buyback',
      itemDefId: entry.itemDefId,
      entryId: entry.entryId,
      enchant: entry.enchant,
      qty: entry.quantity,
      unitPrice: entry.price,
    })
  }

  function inCartBuyback(entryId: number): boolean {
    return cart.some((e) => e.kind === 'buyback' && e.entryId === entryId)
  }

  function removeOne(entry: CartEntry) {
    if (isFurnitureShop && entry.kind === 'buy') {
      removeFurnitureItemFromBasket(entry.itemDefId)
      return
    }
    if (entry.kind === 'buyback' || --entry.qty <= 0) {
      cart = cart.filter((e) => e !== entry)
    }
  }

  function reservedQty(groupKey: string): number {
    return cart
      .filter((e) => e.kind === 'sell' && e.groupKey === groupKey)
      .reduce((sum, e) => sum + e.qty, 0)
  }

  function reservedBuyQty(itemDefId: string): number {
    return cart
      .filter((e) => e.kind === 'buy' && e.itemDefId === itemDefId)
      .reduce((sum, e) => sum + e.qty, 0)
  }

  function dealsFirst(entries: CartEntry[]): CartEntry[] {
    return [...entries].sort(
      (a, b) => Number(Boolean(b.dealPct)) - Number(Boolean(a.dealPct))
    )
  }

  function onConfirm() {
    if (watchMode || !session || !canConfirm) return
    pendingAdd = null
    const allocator = createGroupAllocator()
    const sellItems = dealsFirst(cart.filter((e) => e.kind === 'sell'))
      .filter((e) => e.groupKey !== undefined)
      .flatMap((e) => {
        const group = sellEntries.find((g) => g.key === e.groupKey)
        if (!group) return []
        return allocator
          .take(group, e.qty)
          .map((l) => ({ instance_id: l.instanceId, qty: l.qty }))
      })
    const buyItems = dealsFirst(cart.filter((e) => e.kind === 'buy')).map(
      (e) => ({ item_def_id: e.itemDefId, qty: e.qty })
    )
    const buybackIds = cart
      .filter((e) => e.kind === 'buyback' && e.entryId !== undefined)
      .map((e) => e.entryId!)

    // Sell first so the proceeds can fund purchases.
    if (sellItems.length > 0) {
      networkManager.sendSellItems(session.merchantPlayerId, sellItems)
    }
    if (isFurnitureShop && $furnitureBasket.length > 0) {
      furniturePurchasePending.set(true)
      furnitureShopError.set(null)
      networkManager.sendCheckoutFurniture(
        $furnitureBasket.map((line) => ({
          display_id: line.displayId,
          quantity: line.quantity,
        })),
        $playerGold + sellTotal,
        $furnitureBasketTotal
      )
    }
    if (buyItems.length > 0) {
      networkManager.sendBuyItems(session.merchantPlayerId, buyItems)
    }
    if (buybackIds.length > 0) {
      networkManager.sendBuybackItems(session.merchantPlayerId, buybackIds)
    }
    cart = []
  }
</script>

{#snippet panelHeader(title: string)}
  {#if portraitSrc && !portraitFailed}
    <img
      class="merchant-portrait"
      src={portraitSrc}
      alt={traderName}
      draggable="false"
      onerror={() => (portraitFailed = true)}
    />
  {/if}
  <div class="panel-header" data-drag-handle>
    <span class="panel-title">{title}</span>
    <button
      class="close-btn"
      aria-label={$t('common.close')}
      onclick={() => shopSession.set(null)}>&times;</button
    >
  </div>
{/snippet}

{#if session?.innBill}
  {@const meal = getItemDef(session.innBill.itemDefId)}
  {@const balance = $playerGold - session.innBill.amount}
  <div
    class="trade-window inn-bill"
    role="dialog"
    aria-label={$t('trade.payInnBill')}
    data-panel="trade"
    use:draggablePanel={'trade'}
  >
    {@render panelHeader(`${traderName} · ${$t('trade.payInnBill')}`)}
    <div class="cart-line cart-current">
      <span class="cart-label">{$t('trade.yourGold')}</span>
      <GoldAmount copper={$playerGold} />
    </div>
    <div class="cart-line">
      {#if meal}
        <img
          class="item-icon"
          src="/items/{meal.icon}"
          alt=""
          draggable="false"
        />
      {/if}
      <span class="item-name"
        >{itemDisplayName(session.innBill.itemDefId, 0, $locale)}</span
      >
      <span class="cart-total"
        >−<GoldAmount copper={session.innBill.amount} /></span
      >
    </div>
    <div class="cart-footer">
      {#if balance < 0}
        <span class="checkout-error" role="status"
          >{$t('server.insufficientGold')}</span
        >
      {:else}
        <div class="cart-line">
          <span class="cart-label">{$t('trade.after')}</span>
          <GoldAmount copper={balance} />
        </div>
      {/if}
      <div class="bill-actions">
        <button
          class="confirm-btn cancel"
          onclick={() => shopSession.set(null)}
        >
          {$t('common.cancel')}
        </button>
        <button
          class="confirm-btn"
          disabled={watchMode || balance < 0}
          onclick={confirmBill}
        >
          {$t('trade.payInnBill')}
        </button>
      </div>
    </div>
  </div>
{:else if session}
  <div
    class="trade-window"
    class:estate-window={isRegistrar}
    role="dialog"
    aria-label={isRegistrar
      ? $t('trade.estate')
      : currencyItem
        ? $t('trade.exchange')
        : $t('trade.title')}
    data-panel="trade"
    use:draggablePanel={'trade'}
  >
    {@render panelHeader(
      isRegistrar
        ? $t('trade.estateTitle', { name: traderName })
        : isResident
          ? $t('trade.residentTitle', { name: traderName })
          : currencyItem
            ? $t('trade.exchangeTitle', { name: traderName })
            : $t('trade.shopTitle', { name: traderName })
    )}

    <div class="trade-columns">
      <div class="trade-column">
        <div class="column-title">
          {isRegistrar
            ? $t('trade.estateSupplies')
            : currencyItem
              ? $t('trade.exchange')
              : $t('trade.buy')}
        </div>
        <div class="item-list">
          {#each specials as special (special.id)}
            <button
              class="item-row"
              disabled={watchMode || now - orderSentAt < 1500}
              onclick={() => orderSpecial(special.id)}
              use:itemTooltip={{ def: special, side: 'left' }}
            >
              <img
                class="item-icon"
                src="/items/{special.icon}"
                alt=""
                draggable="false"
              />
              <span class="item-name special">
                {displayName(special, 0, $locale)}
                <small>
                  {$t('trade.tableOrder')}
                </small>
              </span>
              <span class="item-price">
                <GoldAmount copper={special.basePrice ?? 0} />
              </span>
            </button>
          {/each}
          {#each buyCatalog as itemDefId (itemDefId)}
            {@const def = getItemDef(itemDefId)}
            {#if def}
              {@const pct = dealPct(itemDefId, 'buy')}
              <button
                class="item-row"
                disabled={furnitureCheckoutPending}
                onclick={() => addBuy(itemDefId, def)}
                use:itemTooltip={{ def, side: 'left' }}
              >
                <img
                  class="item-icon"
                  src="/items/{def.icon}"
                  alt=""
                  draggable="false"
                />
                <span class="item-name">{displayName(def, 0, $locale)}</span>
                {#if pct !== 0}
                  <span class="deal-badge" class:markup={isMarkup('buy', pct)}
                    >{pct > 0 ? '+' : ''}{pct}%</span
                  >
                {/if}
                <span class="item-price"
                  ><TradeAmount
                    {currencyItem}
                    amount={isFurnitureShop
                      ? (furnitureProduct(itemDefId)?.price ?? 0)
                      : buyPrice(def, pct)}
                  /></span
                >
              </button>
            {/if}
          {/each}
          {#each session.stock as entry (entry.itemDefId)}
            {@const def = getItemDef(entry.itemDefId)}
            {#if def}
              {@const pct = dealPct(entry.itemDefId, 'buy')}
              <button
                class="item-row"
                disabled={reservedBuyQty(entry.itemDefId) >= entry.quantity}
                onclick={() => addBuy(entry.itemDefId, def, entry.quantity)}
                use:itemTooltip={{ def, side: 'left' }}
              >
                <img
                  class="item-icon"
                  src="/items/{def.icon}"
                  alt=""
                  draggable="false"
                />
                <span class="item-name">
                  {displayName(def, 0, $locale)}{entry.quantity > 1
                    ? ` ×${entry.quantity}`
                    : ''}
                </span>
                {#if pct !== 0}
                  <span class="deal-badge" class:markup={isMarkup('buy', pct)}
                    >{pct > 0 ? '+' : ''}{pct}%</span
                  >
                {/if}
                <span class="item-price"
                  ><GoldAmount copper={buyPrice(def, pct)} /></span
                >
              </button>
            {/if}
          {:else}
            {#if isResident}
              <div class="empty-note">{$t('trade.nothingForSale')}</div>
            {/if}
          {/each}
          {#if !isRegistrar && session.buyback.length > 0}
            <div class="column-title buyback-title">{$t('trade.buyback')}</div>
            {#each session.buyback as entry (entry.entryId)}
              {@const def = getItemDef(entry.itemDefId)}
              {#if def}
                <button
                  class="item-row"
                  disabled={inCartBuyback(entry.entryId) ||
                    furnitureCheckoutPending}
                  onclick={() => addBuyback(entry)}
                  use:itemTooltip={{ def, side: 'left' }}
                >
                  <img
                    class="item-icon"
                    src="/items/{def.icon}"
                    alt=""
                    draggable="false"
                  />
                  <span class="item-name">
                    {displayName(
                      def,
                      entry.enchant > 0 ? entry.enchant : 0,
                      $locale
                    )}{entry.quantity > 1 ? ` ×${entry.quantity}` : ''}
                  </span>
                  <span class="item-price"
                    ><GoldAmount copper={entry.price * entry.quantity} /></span
                  >
                </button>
              {/if}
            {/each}
          {/if}
        </div>
        {#if isRegistrar}<LandTaxDetails
            onwithdraw={() => (transfer = 'withdraw')}
          />{/if}
        {#if isRegistrar && session}<FamilyFoundSection
            merchantPlayerId={session.merchantPlayerId}
          />{/if}
      </div>

      <div class="trade-column cart-column">
        {#if isRegistrar}
          <button
            class="wallet-button"
            disabled={!$landAccount?.plots ||
              $playerGold <= 0 ||
              $landTransferPending}
            onclick={() => (transfer = 'deposit')}
            title={$t('trade.depositTitle')}
          >
            <span>{$t('trade.yourGold')}</span><GoldAmount
              copper={$playerGold}
            />
          </button>
          <p class="deposit-hint">{$t('trade.depositHint')}</p>
        {:else}
          <div class="cart-line cart-current">
            <span class="cart-label">{$t('trade.current')}</span>
            <TradeAmount amount={currencyBalance} {currencyItem} />
          </div>
        {/if}
        <div class="column-title">
          {isRegistrar
            ? $t('trade.purchase')
            : currencyItem
              ? $t('trade.exchangeCart')
              : $t('trade.cart')}
        </div>
        <div class="item-list">
          {#each cartEntries as entry (entry.kind + ':' + (entry.groupKey ?? entry.entryId ?? entry.itemDefId) + (entry.dealPct ? ':deal' : ''))}
            {@const def = getItemDef(entry.itemDefId)}
            {#if def}
              <button
                class="item-row"
                disabled={furnitureCheckoutPending}
                onclick={() => removeOne(entry)}
                use:itemTooltip={{ def, side: 'left' }}
              >
                <span
                  class="cart-kind {entry.kind}"
                  title={entry.kind === 'sell'
                    ? $t('trade.sellLabel')
                    : currencyItem
                      ? $t('trade.exchange')
                      : $t('trade.buy')}
                >
                  {entry.kind === 'sell'
                    ? $t('trade.sellShort')
                    : currencyItem
                      ? $t('trade.exchangeShort')
                      : $t('trade.buyShort')}
                </span>
                <img
                  class="item-icon"
                  src="/items/{def.icon}"
                  alt=""
                  draggable="false"
                />
                <span class="item-name">
                  {displayName(def, entry.enchant ?? 0, $locale)}{entry.qty > 1
                    ? ` ×${entry.qty}`
                    : ''}
                </span>
                {#if entry.dealPct}
                  <span
                    class="deal-badge"
                    class:markup={isMarkup(
                      entry.kind === 'sell' ? 'sell' : 'buy',
                      entry.dealPct
                    )}
                  >
                    {entry.dealPct > 0 ? '+' : ''}{entry.dealPct}%
                  </span>
                {/if}
                <span class="item-price {entry.kind}">
                  {entry.kind === 'sell' ? '+' : '−'}<TradeAmount
                    {currencyItem}
                    amount={entry.unitPrice * entry.qty}
                  />
                </span>
              </button>
            {/if}
          {:else}
            <div class="empty-note">{$t('trade.emptyCart')}</div>
          {/each}
        </div>
        <div class="cart-footer">
          {#if isFurnitureShop && $furnitureShopError}
            <p class="checkout-error" role="status">{$furnitureShopError}</p>
          {/if}
          <div class="cart-line">
            <span class="cart-label">{$t('trade.total')}</span>
            <span class="cart-total" class:earn={netCost < 0}>
              {netCost === 0 ? '' : netCost < 0 ? '+' : '−'}<TradeAmount
                {currencyItem}
                amount={Math.abs(netCost)}
              />
            </span>
          </div>
          <div class="cart-line">
            <span class="cart-label">{$t('trade.after')}</span>
            <TradeAmount amount={currencyBalance - netCost} {currencyItem} />
          </div>
          <button
            class="confirm-btn"
            disabled={!canConfirm}
            onclick={onConfirm}
          >
            {furnitureCheckoutPending
              ? $t('trade.paying')
              : currencyItem
                ? $t('trade.exchange')
                : $t('common.confirm')}
          </button>
        </div>
      </div>

      {#if !isRegistrar && !currencyItem && session.sellRatePercent > 0}
        <div class="trade-column">
          <div class="column-title">
            {$t('trade.sell', { rate: session.sellRatePercent })}
          </div>
          <div class="item-list">
            {#each sellEntries as group (group.key)}
              {@const def = getItemDef(group.itemDefId)}
              {#if def}
                {@const reserved = reservedQty(group.key)}
                {@const pct = dealPct(group.itemDefId, 'sell')}
                <button
                  class="item-row"
                  disabled={reserved >= group.totalQty ||
                    furnitureCheckoutPending}
                  onclick={() => addSell(group, def)}
                  use:itemTooltip={{
                    def,
                    item: {
                      instance_id: group.instances[0].instanceId,
                      item_def_id: group.itemDefId,
                      quantity: group.totalQty,
                      enchant: group.enchant,
                    },
                    side: 'right',
                  }}
                >
                  <img
                    class="item-icon"
                    src="/items/{def.icon}"
                    alt=""
                    draggable="false"
                  />
                  <span class="item-name">
                    {displayName(def, group.enchant, $locale)}{group.totalQty >
                    1
                      ? ` ×${group.totalQty}`
                      : ''}
                  </span>
                  {#if pct !== 0}
                    <span
                      class="deal-badge"
                      class:markup={isMarkup('sell', pct)}
                      >{pct > 0 ? '+' : ''}{pct}%</span
                    >
                  {/if}
                  <span class="item-price"
                    ><GoldAmount copper={sellPrice(def, pct)} /></span
                  >
                </button>
              {/if}
            {:else}
              <div class="empty-note">{$t('trade.nothingToSell')}</div>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  </div>
{/if}

{#if session && isRegistrar && transfer}
  <LandGoldDialog
    deposit={transfer === 'deposit'}
    max={transfer === 'deposit' ? $playerGold : ($landAccount?.treasury ?? 0)}
    onconfirm={confirmTransfer}
    oncancel={() => (transfer = null)}
  />
{/if}

<QuantityPopup
  visible={pendingAdd !== null}
  itemName={pendingAdd
    ? displayName(pendingAdd.def, pendingAdd.group?.enchant ?? 0, $locale)
    : ''}
  icon={pendingAdd?.def.icon ?? ''}
  max={pendingAdd?.max ?? 1}
  defaultQty={pendingAdd?.defaultQty}
  stepSize={pendingAdd?.kind === 'buy' ? 10 : 1}
  onConfirm={confirmPendingAdd}
  onCancel={cancelPendingAdd}
/>

<style>
  .inn-bill {
    width: 280px;
  }

  @media (max-height: 400px) {
    .inn-bill {
      overflow-y: auto;
    }
  }

  .bill-actions {
    display: grid;
    grid-template-columns: 1fr 2fr;
    gap: 8px;
  }

  .bill-actions .confirm-btn.cancel {
    background: rgb(255 255 255 / 6%);
    border-color: rgb(255 255 255 / 18%);
    color: inherit;
  }

  .checkout-error {
    color: #f0b8b8;
  }
  .estate-window .trade-column {
    width: 260px;
  }
  .estate-window .trade-columns {
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  .estate-window .item-list {
    flex-shrink: 0;
  }
  .estate-window .cart-column {
    width: 240px;
  }
  .wallet-button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    width: 100%;
    padding: 9px;
    font: inherit;
    color: #e7d7ae;
    border: 1px solid #cbb77855;
    border-radius: 4px;
    background: #cbb77812;
    cursor: pointer;
  }
  .wallet-button:hover:not(:disabled) {
    background: #cbb77825;
  }
  .wallet-button:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .deposit-hint {
    color: #8999a7;
    font-size: 12px;
    margin: 6px 0 12px;
  }
  @media (max-width: 600px) {
    .estate-window .trade-columns {
      flex-direction: column;
    }
    .estate-window .trade-column,
    .estate-window .cart-column {
      width: min(280px, 75vw);
      padding: 0;
      border: 0;
    }
  }

  .merchant-portrait {
    position: absolute;
    left: 0;
    bottom: 100%;
    width: 160px;
    pointer-events: none;
    user-select: none;
    filter: drop-shadow(0 4px 8px rgba(0, 0, 0, 0.5));
  }

  .cart-column {
    width: 210px;
    padding: 0 10px;
    border-left: 1px solid rgba(255, 255, 255, 0.12);
    border-right: 1px solid rgba(255, 255, 255, 0.12);
  }

  .buyback-title {
    margin-top: 8px;
    padding-top: 6px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }

  .item-name.special {
    white-space: normal;
  }

  .special small {
    display: block;
    color: #d9c38b;
  }

  .item-price {
    color: #ffd700;
    flex-shrink: 0;
  }

  .item-price.buy,
  .item-price.buyback {
    color: #ff9a8a;
  }

  .item-price.sell {
    color: #8ae29a;
  }

  .cart-kind {
    flex-shrink: 0;
    min-width: 14px;
    font-weight: 700;
    text-align: center;
  }

  .cart-kind.buy,
  .cart-kind.buyback {
    color: #ff9a8a;
  }

  .cart-kind.sell {
    color: #8ae29a;
  }

  .deal-badge {
    flex-shrink: 0;
    padding: 0 4px;
    border-radius: 3px;
    font-weight: 700;
    background: rgba(60, 110, 60, 0.85);
    color: #b8f0b8;
  }

  .deal-badge.markup {
    background: rgba(120, 60, 60, 0.85);
    color: #f0b8b8;
  }

  .cart-current {
    padding-bottom: 4px;
    margin-bottom: 4px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.15);
  }

  .cart-footer {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }

  .cart-line {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }

  .cart-label {
    color: #9fb2c3;
    font-weight: 700;
  }

  .cart-total {
    font-weight: 700;
    color: #ff9a8a;
  }

  .cart-total.earn {
    color: #8ae29a;
  }

  @media (max-width: 600px), (pointer: coarse) {
    .merchant-portrait {
      display: none;
    }

    .cart-column {
      width: 165px;
      padding: 0 6px;
    }

    .confirm-btn {
      min-height: 30px;
    }
  }
</style>

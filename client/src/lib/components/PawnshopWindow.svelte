<script lang="ts">
  import { locale, t } from '../i18n'
  import './tradePanel.css'
  import {
    PAWN_FILTER_MAX,
    PAWN_PAGE_SIZE,
    browsePawnshop,
    buyPawnItem,
    closePawnshop,
    collectPawnProceeds,
    listPawnItem,
    pawnTax,
    pawnTimeLeft,
    pawnshopSession,
    withdrawPawnItem,
    type PawnListing,
    type PawnSort,
  } from '../stores/pawnshopStore'
  import { inventoryStore, playerGold } from '../stores/inventoryStore'
  import {
    displayName,
    getItemDef,
    getTradeableItemDefs,
    itemDisplayName,
  } from '../data/itemDefs'
  import { mountOverlay } from '../stores/overlayStack'
  import { draggablePanel } from '../actions/draggablePanel'
  import { itemTooltip } from '../actions/itemTooltip'
  import { closeOnLeaveNpc } from '../utils/closeOnLeave'
  import { parseGold } from '../utils/currency'
  import { sortBag } from './inventorySort'
  import GoldAmount from './GoldAmount.svelte'
  import type { ItemInstance } from '../network/networkTypes'

  type Tab = 'browse' | 'sell' | 'mine'
  const SORTS: PawnSort[] = ['newest', 'price_asc', 'price_desc']
  const catalogue = getTradeableItemDefs()

  const session = $derived($pawnshopSession)
  const npcId = $derived(session?.npcPlayerId)
  let tab = $state<Tab>('browse')
  let search = $state('')
  let chosen = $state<PawnListing | null>(null)
  let draft = $state<{ item: ItemInstance; quantity: number } | null>(null)
  let priceText = $state('')

  $effect(() => mountOverlay('pawnshop', closePawnshop))
  $effect(() => closeOnLeaveNpc(npcId, closePawnshop))

  // A lot that sold or a bag item that left closes its form.
  $effect(() => {
    if (chosen && !session?.lots.some((lot) => lot.id === chosen?.id))
      chosen = null
  })
  $effect(() => {
    if (draft && !bag.some((i) => i.instance_id === draft?.item.instance_id))
      draft = null
  })

  const bag = $derived(
    sortBag($inventoryStore.bag).filter(
      (item) =>
        !item.locked && !item.lent && !getItemDef(item.item_def_id)?.untradeable
    )
  )
  const slotsLeft = $derived(
    session ? session.terms.max_listings - session.mine.length : 0
  )
  const price = $derived(parseGold(priceText))
  const tax = $derived(
    session && price !== null ? pawnTax(price, session.terms.tax_percent) : 0
  )
  const draftValid = $derived(
    !!session &&
      !!draft &&
      Number.isSafeInteger(draft.quantity) &&
      draft.quantity > 0 &&
      draft.quantity <= draft.item.quantity &&
      price !== null &&
      price > 0 &&
      price <= session.terms.max_price
  )
  const pages = $derived(
    session ? Math.max(1, Math.ceil(session.total / PAWN_PAGE_SIZE)) : 1
  )

  let tooBroad = $state(false)
  let searchTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => () => clearTimeout(searchTimer))

  function searchLots() {
    clearTimeout(searchTimer)
    searchTimer = setTimeout(() => {
      const query = search.trim().toLocaleLowerCase()
      const itemDefIds = query
        ? catalogue
            .filter((def) =>
              `${def.name} ${displayName(def, 0, $locale)}`
                .toLocaleLowerCase()
                .includes(query)
            )
            .map((def) => def.id)
        : []
      tooBroad = itemDefIds.length > PAWN_FILTER_MAX
      // No kind matches: ask for one that cannot exist rather than for all.
      browsePawnshop({
        itemDefIds:
          query && itemDefIds.length === 0
            ? [query]
            : itemDefIds.slice(0, PAWN_FILTER_MAX),
        page: 0,
      })
    }, 300)
  }

  function submit() {
    if (!draft || !draftValid || price === null) return
    listPawnItem(draft.item.instance_id, draft.quantity, price)
    draft = null
  }
</script>

{#snippet lotRow(lot: PawnListing, onclick?: () => void, selected = false)}
  {@const def = getItemDef(lot.item_def_id)}
  <svelte:element
    this={onclick ? 'button' : 'div'}
    class="item-row lot"
    role={onclick ? undefined : 'group'}
    class:still={!onclick}
    class:selected
    {onclick}
    use:itemTooltip={def ? { def, enchant: lot.enchant, side: 'right' } : null}
  >
    {#if def}
      <img class="item-icon" src="/items/{def.icon}" alt="" draggable="false" />
    {/if}
    <span class="lot-body">
      <span class="lot-line">
        <span class="lot-name"
          >{itemDisplayName(
            lot.item_def_id,
            lot.enchant,
            $locale
          )}{lot.quantity > 1 ? ` ×${lot.quantity}` : ''}</span
        >
        <span class="price"><GoldAmount copper={lot.price} /></span>
      </span>
      <span class="lot-line muted">
        <span class="seller">{lot.seller_name}</span>
        <span class:warn={lot.secs_left <= 0}
          >{pawnTimeLeft(lot.secs_left)}</span
        >
      </span>
    </span>
  </svelte:element>
{/snippet}

{#if session}
  <div
    class="trade-window pawnshop"
    role="dialog"
    aria-label={$t('pawnshop.title')}
    use:draggablePanel={'pawnshop'}
  >
    <header class="panel-header" data-drag-handle>
      <span class="panel-title">{$t('pawnshop.title')}</span>
      <button
        class="close-btn"
        onclick={closePawnshop}
        aria-label={$t('common.close')}>×</button
      >
    </header>

    <nav class="tabs" aria-label={$t('pawnshop.title')}>
      <button class:active={tab === 'browse'} onclick={() => (tab = 'browse')}
        >{$t('pawnshop.browse')}</button
      >
      <button class:active={tab === 'sell'} onclick={() => (tab = 'sell')}
        >{$t('pawnshop.sell')}</button
      >
      <button class:active={tab === 'mine'} onclick={() => (tab = 'mine')}
        >{$t('pawnshop.mine', {
          used: session.mine.length,
          max: session.terms.max_listings,
        })}</button
      >
    </nav>

    {#if session.notice}
      <p class="notice" class:failed={session.notice.failed} role="status">
        {session.notice.text}
      </p>
    {/if}

    {#if tab === 'browse'}
      <div class="filters">
        <input
          class="text-field"
          aria-label={$t('pawnshop.search')}
          placeholder={$t('pawnshop.search')}
          bind:value={search}
          oninput={searchLots}
        />
        <select
          class="text-field sort"
          aria-label={$t('pawnshop.sort')}
          value={session.query.sort}
          onchange={(e) =>
            browsePawnshop({
              sort: e.currentTarget.value as PawnSort,
              page: 0,
            })}
        >
          {#each SORTS as sort (sort)}
            <option value={sort}>{$t(`pawnshop.sort.${sort}`)}</option>
          {/each}
        </select>
      </div>
      {#if tooBroad}<p class="terms">{$t('pawnshop.tooBroad')}</p>{/if}
      <div class="item-list">
        {#each session.lots as lot (lot.id)}
          {@render lotRow(
            lot,
            () => (chosen = chosen?.id === lot.id ? null : lot),
            chosen?.id === lot.id
          )}
          {#if chosen?.id === lot.id}
            <div class="lot-action">
              {#if lot.own}
                <span class="muted">{$t('pawnshop.refused.own_listing')}</span>
              {:else}
                <span class="muted">
                  {$t('pawnshop.balanceAfter')}
                  <GoldAmount copper={$playerGold - lot.price} />
                </span>
                <button
                  class="confirm-btn"
                  disabled={session.pending || lot.price > $playerGold}
                  onclick={() => buyPawnItem(lot)}>{$t('pawnshop.buy')}</button
                >
              {/if}
            </div>
          {/if}
        {:else}
          <div class="empty-note">{$t('pawnshop.empty')}</div>
        {/each}
      </div>
      <div class="pager">
        <button
          class="page-btn"
          aria-label={$t('pawnshop.previous')}
          disabled={session.query.page <= 0}
          onclick={() => browsePawnshop({ page: session.query.page - 1 })}
          >‹</button
        >
        <span>{session.query.page + 1} / {pages}</span>
        <button
          class="page-btn"
          aria-label={$t('pawnshop.next')}
          disabled={session.query.page + 1 >= pages}
          onclick={() => browsePawnshop({ page: session.query.page + 1 })}
          >›</button
        >
      </div>
    {:else if tab === 'sell'}
      <p class="terms">
        {$t('pawnshop.terms', {
          days: session.terms.listing_days,
          tax: session.terms.tax_percent,
        })}
      </p>
      <div class="item-list">
        {#each bag as item (item.instance_id)}
          {@const def = getItemDef(item.item_def_id)}
          <button
            class="item-row"
            class:selected={draft?.item.instance_id === item.instance_id}
            onclick={() => {
              draft = { item, quantity: item.quantity }
              priceText = ''
            }}
            use:itemTooltip={def ? { def, item, side: 'right' } : null}
          >
            {#if def}
              <img
                class="item-icon"
                src="/items/{def.icon}"
                alt=""
                draggable="false"
              />
            {/if}
            <span class="item-name"
              >{itemDisplayName(item.item_def_id, item.enchant, $locale)}</span
            >
            <span class="muted">×{item.quantity}</span>
          </button>
        {:else}
          <div class="empty-note">{$t('pawnshop.emptyBag')}</div>
        {/each}
      </div>
      {#if draft}
        <div class="draft">
          <span class="draft-name"
            >{itemDisplayName(
              draft.item.item_def_id,
              draft.item.enchant,
              $locale
            )}</span
          >
          {#if draft.item.quantity > 1}
            <label>
              <span class="muted">{$t('pawnshop.quantity')}</span>
              <input
                class="text-field qty"
                type="number"
                min="1"
                max={draft.item.quantity}
                bind:value={draft.quantity}
              />
            </label>
          {/if}
          <label class="price-field">
            <span class="muted">{$t('pawnshop.price')}</span>
            <input
              class="text-field"
              placeholder="1g 20s, 350"
              bind:value={priceText}
              onkeydown={(e) => e.key === 'Enter' && submit()}
            />
          </label>
          <div class="lot-line receipt">
            <span class="muted"
              >{$t('pawnshop.tax', { percent: session.terms.tax_percent })}
              <GoldAmount copper={tax} /></span
            >
            <span
              >{$t('pawnshop.receive')}
              <GoldAmount copper={(price ?? 0) - tax} /></span
            >
          </div>
          {#if slotsLeft <= 0}
            <p class="notice failed">{$t('pawnshop.refused.listings_full')}</p>
          {/if}
          <button
            class="confirm-btn"
            disabled={!draftValid || slotsLeft <= 0 || session.pending}
            onclick={submit}>{$t('pawnshop.list')}</button
          >
        </div>
      {/if}
    {:else}
      <div class="proceeds">
        <span
          >{$t('pawnshop.proceeds')}
          <GoldAmount copper={session.proceeds} /></span
        >
        <button
          class="confirm-btn"
          disabled={session.sales.length === 0 || session.pending}
          onclick={collectPawnProceeds}>{$t('pawnshop.collect')}</button
        >
      </div>
      <div class="item-list">
        {#each session.sales as sale, index (index)}
          <div class="lot-line sale">
            <span class="lot-name"
              >{itemDisplayName(
                sale.item_def_id,
                sale.enchant,
                $locale
              )}{sale.quantity > 1 ? ` ×${sale.quantity}` : ''}</span
            >
            <span class="muted">{$t('pawnshop.sold')}</span>
            <GoldAmount copper={sale.price - sale.tax} />
          </div>
        {/each}
        {#each session.mine as lot (lot.id)}
          {@render lotRow(lot)}
          <div class="lot-action">
            <span class="muted">
              {#if lot.secs_left > 0}
                {$t('pawnshop.receive')}
                <GoldAmount copper={lot.price - lot.tax} />
              {/if}
            </span>
            <button
              class="confirm-btn"
              disabled={session.pending}
              onclick={() => withdrawPawnItem(lot.id)}
              >{$t('pawnshop.withdraw')}</button
            >
          </div>
        {/each}
        {#if session.mine.length === 0 && session.sales.length === 0}
          <div class="empty-note">{$t('pawnshop.emptyMine')}</div>
        {/if}
      </div>
    {/if}

    <footer>
      <span class="muted">{$t('pawnshop.purse')}</span>
      <GoldAmount copper={$playerGold} />
    </footer>
  </div>
{/if}

<style>
  .pawnshop {
    z-index: 45;
    box-sizing: border-box;
    width: 380px;
  }

  .tabs {
    display: flex;
    gap: 6px;
    margin-bottom: 8px;
  }

  .tabs button {
    flex: 1;
    padding: 6px 4px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    border-radius: 4px;
    background: transparent;
    color: #9fb2c3;
    font: inherit;
    cursor: pointer;
  }

  .tabs button.active {
    border-color: #f0c040;
    background: rgba(240, 192, 64, 0.12);
    color: #f0c040;
  }

  .filters,
  .lot-line,
  .lot-action,
  .proceeds,
  .pager,
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .filters {
    margin-bottom: 8px;
  }

  .text-field {
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    padding: 4px 6px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.35);
    color: #e6edf3;
    font: inherit;
  }

  .text-field:focus-visible {
    border-color: #f0c040;
    outline: none;
  }

  .sort {
    flex: 0 0 120px;
  }

  .sort option {
    background: #0a1016;
  }

  .item-row.selected {
    border-color: #f0c040;
    background: rgba(240, 192, 64, 0.12);
  }

  .trade-window .item-row.still {
    background: none;
    cursor: default;
  }

  .lot-body {
    flex: 1;
    min-width: 0;
  }

  .lot-line,
  .lot-action,
  .proceeds {
    justify-content: space-between;
  }

  .lot-name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .seller {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .price {
    font-size: 13px;
    font-weight: 700;
  }

  .muted {
    color: #9fb2c3;
  }

  .warn {
    color: #ff9a8a;
  }

  .lot-action {
    flex-shrink: 0;
    padding: 0 4px 6px;
  }

  .sale {
    flex-shrink: 0;
    padding: 6px 4px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.12);
  }

  .proceeds {
    padding-bottom: 8px;
  }

  .notice,
  .terms {
    margin: 0 0 8px;
    line-height: 1.45;
  }

  .notice {
    color: #b7e0b7;
  }

  .notice.failed {
    color: #f0a0a0;
  }

  .terms {
    color: #9fb2c3;
  }

  .draft {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }

  .draft label {
    display: flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }

  .draft-name,
  .receipt,
  .draft .notice {
    flex: 1 1 100%;
  }

  .price-field {
    flex: 1;
  }

  .qty {
    width: 70px;
  }

  .pager {
    justify-content: center;
    padding-top: 8px;
  }

  .page-btn {
    min-width: 32px;
    min-height: 28px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    border-radius: 4px;
    background: transparent;
    color: #e6edf3;
    font: inherit;
    cursor: pointer;
  }

  .page-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }

  footer {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }
</style>

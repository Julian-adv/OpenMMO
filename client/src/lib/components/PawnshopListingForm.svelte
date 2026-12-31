<script lang="ts">
  import { untrack } from 'svelte'
  import { locale, t } from '../i18n'
  import { itemTooltip } from '../actions/itemTooltip'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import type { ItemInstance } from '../network/networkTypes'
  import { playerGold } from '../stores/inventoryStore'
  import {
    listPawnItem,
    pawnCharges,
    selectPawnItem,
    type PawnTerms,
  } from '../stores/pawnshopStore'
  import { parseGold } from '../utils/currency'
  import GoldAmount from './GoldAmount.svelte'

  let {
    item,
    terms,
    pending,
  }: {
    item: ItemInstance
    terms: PawnTerms
    pending: boolean
  } = $props()

  const def = $derived(getItemDef(item.item_def_id))
  let quantity = $state(untrack(() => item.quantity))
  let priceText = $state('')
  const price = $derived.by(() => {
    const amount = parseGold(priceText) ?? 0
    return amount > 0 && amount <= terms.max_price ? amount : 0
  })
  const charges = $derived(pawnCharges(price, terms))
  const insufficient = $derived(charges.fee > $playerGold)
  const valid = $derived(
    !pending &&
      !insufficient &&
      price > 0 &&
      Number.isSafeInteger(quantity) &&
      quantity > 0 &&
      quantity <= item.quantity
  )

  function submit(event: SubmitEvent) {
    event.preventDefault()
    if (valid) listPawnItem(item.instance_id, quantity, price)
  }
</script>

<form onsubmit={submit}>
  <div class="selected-item">
    {#if def}
      <img
        class="item-icon"
        src="/items/{def.icon}"
        alt=""
        draggable="false"
        use:itemTooltip={{ def, item, side: 'right' }}
      />
    {/if}
    <strong>
      {itemDisplayName(item.item_def_id, item.enchant, $locale)}
      {#if item.quantity > 1}×{item.quantity}{/if}
    </strong>
    <button
      type="button"
      class="close-btn"
      aria-label={$t('common.cancel')}
      disabled={pending}
      onclick={() => selectPawnItem(null)}>×</button
    >
  </div>
  <div class="fields">
    {#if item.quantity > 1 || quantity !== 1}
      <label>
        {$t('pawnshop.quantity')}
        <input
          class="text-field qty"
          type="number"
          min="1"
          max={item.quantity}
          disabled={pending}
          bind:value={quantity}
        />
      </label>
    {/if}
    <label class="price-field">
      {$t('pawnshop.price')}
      <input
        class="text-field"
        placeholder="1g 20s"
        disabled={pending}
        bind:value={priceText}
      />
    </label>
  </div>
  <dl class="receipt">
    <div>
      <dt>{$t('pawnshop.tax', { percent: terms.tax_percent })}</dt>
      <dd><GoldAmount copper={charges.total} /></dd>
    </div>
    <div class="tax-part" class:insufficient>
      <dt>{$t('pawnshop.fee', { percent: terms.listing_fee_bps / 100 })}</dt>
      <dd><GoldAmount copper={charges.fee} /></dd>
    </div>
    <div class="tax-part">
      <dt>
        {$t('pawnshop.saleTax', {
          percent: (terms.tax_percent * 100 - terms.listing_fee_bps) / 100,
        })}
      </dt>
      <dd><GoldAmount copper={charges.saleTax} /></dd>
    </div>
    <div class="payout">
      <dt>{$t('pawnshop.receive')}</dt>
      <dd><GoldAmount copper={charges.proceeds} /></dd>
    </div>
  </dl>
  <div class="actions">
    {#if insufficient}
      <span class="insufficient" role="status">
        {$t('pawnshop.refused.not_enough_gold')}
      </span>
    {/if}
    <button class="confirm-btn" disabled={!valid}>{$t('pawnshop.list')}</button>
  </div>
</form>

<style>
  form {
    display: grid;
    gap: 8px;
    padding: 8px;
    border: 1px solid rgba(240, 192, 64, 0.4);
    border-radius: 5px;
    background: rgba(240, 192, 64, 0.06);
  }
  .selected-item,
  .fields,
  .actions,
  label {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  strong {
    flex: 1;
    overflow-wrap: anywhere;
  }
  .fields {
    flex-wrap: wrap;
    color: #b6c6d4;
  }
  .receipt {
    --row-gap: 5px;
    display: grid;
    gap: var(--row-gap);
    margin: 0;
    color: #b6c6d4;
  }
  .receipt > div {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: baseline;
    gap: 8px;
  }
  .tax-part dt {
    position: relative;
    padding-left: 20px;
  }
  .tax-part dt::before,
  .tax-part:has(+ .tax-part) dt::after {
    content: '';
    position: absolute;
    left: 5px;
    border-left: 1px solid #8294a3;
  }
  .tax-part dt::before {
    top: 0;
    bottom: 50%;
    width: 9px;
    border-bottom: 1px solid #8294a3;
  }
  .tax-part:has(+ .tax-part) dt::after {
    top: 50%;
    bottom: calc(-1 * var(--row-gap));
  }
  dd {
    margin: 0;
  }
  .price-field input,
  dd {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .payout {
    padding-top: 6px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
    color: #e6edf3;
    font-weight: 700;
  }
  .insufficient {
    color: #ff9f90;
  }
  label {
    gap: 5px;
    white-space: nowrap;
  }
  .price-field {
    flex: 1 1 140px;
  }
  .fields input.qty {
    width: 66px;
  }
  .actions .confirm-btn {
    margin-top: 0;
    margin-left: auto;
    flex-shrink: 0;
  }
</style>

<script lang="ts">
  import './containerPanel.css'
  import { locale, t } from '../i18n'
  import { activeDebuffs } from '../stores/debuffStore'
  import { inventoryVisible } from '../stores/debugStore'
  import { closeWatchAutoPanel, watchMode } from '../stores/watchStore'
  import { closeOnLeaveChest } from '../utils/closeOnLeave'
  import {
    carriedItemWeight,
    carryLimit,
    carryWeight,
    liveArmorMult,
  } from '../stores/inventoryStore'
  import {
    estateChestError,
    estateChestPending,
    openEstateChest,
  } from '../stores/estateStorageStore'
  import { UNIFORM_WARDROBE } from '../stores/maidStore'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import type { ItemInstance } from '../network/networkTypes'
  import {
    FALLBACK_ICON,
    dragMeta,
    isOverInventory,
    startDrag,
  } from '../stores/dragStore'
  import { mountOverlay } from '../stores/overlayStack'
  import { draggablePanel } from '../actions/draggablePanel'
  import { itemTooltip } from '../actions/itemTooltip'
  import { buildInventorySlots } from './inventorySlots'
  import { sortBag } from './inventorySort'
  import QuantityPopup from './QuantityPopup.svelte'
  import WeightBar from './WeightBar.svelte'
  import {
    estateStorageWeight,
    fitTransferQty,
    isBlockedEstateDeposit,
    pendingEstateDeposit,
    sendEstateTransfer,
    type PendingEstateDeposit,
  } from '../utils/estateStorageDrop'

  const STORAGE_COLUMNS = 4
  const STORAGE_MIN_ROWS = 6

  type PendingTransfer = PendingEstateDeposit & {
    direction: 'deposit' | 'withdraw'
  }

  let pendingWithdraw = $state<PendingEstateDeposit | null>(null)

  const chest = $derived($openEstateChest)
  const chestId = $derived(chest?.chest_id)
  const isOpen = $derived(chest !== null)
  const stored = $derived(sortBag(chest?.items ?? []))
  const slots = $derived(
    buildInventorySlots(stored, STORAGE_COLUMNS, STORAGE_MIN_ROWS)
  )
  const storageWeight = $derived(chest ? estateStorageWeight(chest) : 0)
  const armorMultiplier = $derived(liveArmorMult($activeDebuffs))

  const depositNotice = $derived(
    chest?.family
      ? $t('estateStorage.familyDepositBlocked')
      : $t('estateStorage.taxOverdue')
  )

  const canDropFromBag = $derived(
    chest !== null &&
      chest.can_deposit &&
      $dragMeta !== null &&
      !('skill' in $dragMeta) &&
      $dragMeta.source.type === 'bag' &&
      ($dragMeta.groupItems !== undefined ||
        !isBlockedEstateDeposit($dragMeta.defId))
  )

  const activeQuantity = $derived<PendingTransfer | null>(
    pendingWithdraw
      ? { direction: 'withdraw', ...pendingWithdraw }
      : $pendingEstateDeposit
        ? { direction: 'deposit', ...$pendingEstateDeposit }
        : null
  )

  function cancelQuantity() {
    pendingWithdraw = null
    pendingEstateDeposit.set(null)
  }

  function close() {
    estateChestError.set(null)
    openEstateChest.set(null)
    closeWatchAutoPanel(inventoryVisible)
  }

  $effect(() => {
    if (isOpen) return mountOverlay('estateStorage', close)
    cancelQuantity()
  })

  $effect(() => closeOnLeaveChest(chestId, close))

  function maxWithdrawQty(item: ItemInstance): number {
    if (!chest?.can_withdraw) return 0
    return fitTransferQty(
      item.quantity,
      $carryLimit - $carryWeight,
      carriedItemWeight({ ...item, quantity: 1 }, armorMultiplier)
    )
  }

  function requestWithdraw(item: ItemInstance) {
    if (watchMode || !chest || $estateChestPending) return
    if (!chest.can_withdraw) {
      estateChestError.set($t('estateStorage.familyWithdrawBlocked'))
      return
    }
    const max = maxWithdrawQty(item)
    if (max < 1) {
      estateChestError.set($t('estateStorage.bagFull'))
      return
    }
    estateChestError.set(null)
    if (max > 1) {
      pendingWithdraw = { item, max }
    } else {
      sendEstateTransfer(chest, 'withdraw', item, 1)
    }
  }

  function confirmQuantity(qty: number) {
    const choice = activeQuantity
    if (!choice || !chest) return
    const clamped = Math.min(qty, choice.max)
    cancelQuantity()
    sendEstateTransfer(chest, choice.direction, choice.item, clamped)
  }

  function onPointerDown(e: PointerEvent, item: ItemInstance) {
    if (watchMode || e.button !== 0 || $estateChestPending) return
    e.preventDefault()
    const def = getItemDef(item.item_def_id)
    startDrag(
      e,
      {
        instanceId: item.instance_id,
        defId: item.item_def_id,
        enchant: item.enchant,
        equipSlot: def?.equipSlot ?? null,
        source: { type: 'storage' },
        icon: def?.icon ?? FALLBACK_ICON,
      },
      (x, y) => {
        if (isOverInventory(x, y)) requestWithdraw(item)
      }
    )
  }
</script>

{#if chest}
  <div
    class="container-panel"
    class:drop-target={canDropFromBag}
    role="dialog"
    aria-label={$t('estateStorage.aria')}
    data-panel="storage"
    use:draggablePanel={'storage'}
  >
    <div class="panel-header" data-drag-handle>
      <span class="panel-title">
        {itemDisplayName(chest.item_def_id, 0, $locale)}
      </span>
      <button class="close-btn" onclick={close} aria-label={$t('common.close')}
        >&times;</button
      >
    </div>

    {#if !chest.can_deposit}
      <p class="notice">{depositNotice}</p>
    {/if}
    {#if !chest.can_withdraw}
      <p class="notice">{$t('estateStorage.familyWithdrawBlocked')}</p>
    {/if}
    {#if $estateChestError}
      <p class="error">{$estateChestError}</p>
    {/if}
    <p class="container-hint">
      {$t(
        chest.item_def_id === UNIFORM_WARDROBE
          ? 'estateStorage.uniformWardrobeHint'
          : 'estateStorage.hint'
      )}
    </p>

    <div class="container-grid">
      {#each slots as slot, i (slot?.instance_id ?? `empty-${i}`)}
        {@const def = slot ? getItemDef(slot.item_def_id) : null}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="grid-cell"
          class:occupied={slot !== null}
          use:itemTooltip={def && slot
            ? { def, item: slot, side: 'right' }
            : null}
          ondblclick={() => {
            if (slot) requestWithdraw(slot)
          }}
          onpointerdown={(e: PointerEvent) => {
            if (slot) onPointerDown(e, slot)
          }}
        >
          {#if def}
            <img
              class="item-icon"
              src="/items/{def.icon}"
              alt=""
              draggable="false"
            />
          {/if}
          {#if slot && slot.enchant > 0}
            <span class="item-enchant">+{slot.enchant}</span>
          {/if}
          {#if slot && slot.quantity > 1}
            <span class="item-qty">{slot.quantity}</span>
          {/if}
        </div>
      {/each}
    </div>

    <WeightBar
      current={storageWeight}
      max={chest.max_weight}
      label={$t('estateStorage.storageWeight')}
    />
  </div>
{/if}

<QuantityPopup
  visible={activeQuantity !== null}
  itemName={activeQuantity
    ? itemDisplayName(
        activeQuantity.item.item_def_id,
        activeQuantity.item.enchant,
        $locale
      )
    : ''}
  icon={activeQuantity
    ? (getItemDef(activeQuantity.item.item_def_id)?.icon ?? '')
    : ''}
  max={activeQuantity?.max ?? 1}
  onConfirm={confirmQuantity}
  onCancel={cancelQuantity}
/>

<style>
  .notice,
  .error {
    width: 0;
    min-width: 100%;
    box-sizing: border-box;
    margin: 0 0 8px;
    padding: 7px 9px;
    border-radius: 4px;
  }

  .notice {
    background: rgba(139, 100, 29, 0.28);
    color: #ffd98b;
  }

  .error {
    background: rgba(166, 55, 55, 0.28);
    color: #ffaaaa;
  }
</style>

<script lang="ts">
  import './containerPanel.css'
  import './inventorySelection.css'
  import { locale, t } from '../i18n'
  import { draggablePanel } from '../actions/draggablePanel'
  import { itemTooltip } from '../actions/itemTooltip'
  import { mountOverlay } from '../stores/overlayStack'
  import { openedBundle, bundleRefresh } from '../stores/bundleStore'
  import {
    FALLBACK_ICON,
    dragItemIcons,
    isOverInventory,
    startDrag,
  } from '../stores/dragStore'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import { networkManager } from '../network/socket'
  import { closeOnLeave } from '../utils/closeOnLeave'
  import { groundItemManager } from '../managers/groundItemManager'
  import type { ItemInstance } from '../network/networkTypes'
  import { buildInventorySlots } from './inventorySlots'
  import QuantityStepper from './QuantityStepper.svelte'

  const id = $derived($openedBundle?.bundle_id)
  const items = $derived($openedBundle?.items ?? [])
  const slots = $derived(buildInventorySlots(items, 5, 1))
  let selectMode = $state(false)
  let selected = $state<Record<number, { qty: number; available: number }>>({})
  let activeId = $state<number | null>(null)
  const active = $derived(items.find((i) => i.instance_id === activeId))
  const editing = $derived(active && pickFor(active))

  function pickFor(item: ItemInstance) {
    const pick = selected[item.instance_id]
    return pick?.available === item.quantity ? pick : undefined
  }

  const chosen = $derived(selectedItems())

  function selectedItems(dragged?: ItemInstance) {
    const result: ItemInstance[] = []
    for (const item of items) {
      const pick = pickFor(item)
      if (!pick && item !== dragged) continue
      result.push(
        pick && pick.qty !== item.quantity
          ? { ...item, quantity: pick.qty }
          : item
      )
    }
    return result
  }

  function clearSelection() {
    selected = {}
    activeId = null
  }

  function toggleSelectMode() {
    selectMode = !selectMode
    clearSelection()
  }

  function toggle(item: ItemInstance) {
    if (!selectMode) return
    const key = item.instance_id
    if (pickFor(item)) {
      delete selected[key]
      if (activeId === key) activeId = null
    } else {
      selected[key] = { qty: item.quantity, available: item.quantity }
      activeId = key
    }
  }

  function take(group: ItemInstance[] | null) {
    const bundle = $openedBundle
    if (!bundle) return
    const lines =
      group?.map(({ instance_id, quantity }) => ({
        instance_id,
        qty: quantity,
      })) ?? null
    networkManager.sendTakeFromBundle(bundle.bundle_id, bundle.version, lines)
    clearSelection()
  }

  function onPointerDown(e: PointerEvent, item: ItemInstance) {
    const bundle = $openedBundle
    if (!bundle || e.button !== 0) return
    const def = getItemDef(item.item_def_id)
    const group = selectMode ? selectedItems(item) : null
    startDrag(
      e,
      {
        instanceId: item.instance_id,
        defId: item.item_def_id,
        enchant: item.enchant,
        equipSlot: null,
        groupItems: group ? dragItemIcons(group) : undefined,
        source: { type: 'bundle' },
        icon: def?.icon ?? FALLBACK_ICON,
      },
      (x, y) => {
        if (!isOverInventory(x, y) || $openedBundle !== bundle) return
        take(group ?? [item])
      },
      () => toggle(item)
    )
  }

  function close() {
    if (id !== undefined) networkManager.sendCloseBundle(id)
  }
  $effect(() => {
    if ($bundleRefresh !== null) networkManager.sendOpenBundle($bundleRefresh)
  })
  $effect(() => {
    const key = id
    selectMode = false
    clearSelection()
    if (key === undefined) return
    const overlay = mountOverlay('bundle', close)
    const stop = closeOnLeave(
      () => groundItemManager.items.get(key)?.position ?? null,
      2.5,
      close
    )
    return () => {
      stop()
      overlay()
    }
  })
</script>

{#if $openedBundle}
  <div
    class="container-panel bundle-window"
    role="dialog"
    aria-label={$t('bundle.title')}
    data-panel="bundle"
    use:draggablePanel={'bundle'}
  >
    <div class="panel-header" data-drag-handle>
      <span class="panel-title">{$t('bundle.title')} ({items.length})</span>
      <button
        class="mode-btn select-btn"
        class:active={selectMode}
        aria-pressed={selectMode}
        title={$t('bundle.selectHint')}
        onclick={toggleSelectMode}
      >
        {selectMode ? $t('common.cancel') : $t('inventory.select')}
      </button>
      <button class="close-btn" onclick={close} aria-label={$t('common.close')}
        >&times;</button
      >
    </div>
    <div class="container-grid">
      {#each slots as item, i (item?.instance_id ?? `empty-${i}`)}
        {#if item}
          {@const def = getItemDef(item.item_def_id)}
          {@const pick = pickFor(item)}
          {@const name = itemDisplayName(
            item.item_def_id,
            item.enchant,
            $locale
          )}
          <button
            class="grid-cell"
            class:selected={!!pick}
            aria-pressed={selectMode ? !!pick : undefined}
            aria-label={item.quantity > 1 ? name + ' ×' + item.quantity : name}
            use:itemTooltip={def ? { def, item, side: 'left' } : null}
            onpointerdown={(e) => onPointerDown(e, item)}
            onclick={(e) => {
              if (e.detail === 0) {
                if (selectMode) toggle(item)
                else take([item])
              }
            }}
            ondblclick={() => {
              if (!selectMode) take([item])
            }}
          >
            <img
              class="item-icon"
              src="/items/{def?.icon ?? FALLBACK_ICON}"
              alt=""
              draggable="false"
            />
            {#if item.enchant > 0}
              <span class="item-enchant">+{item.enchant}</span>
            {/if}
            {#if item.quantity > 1}
              <span class="item-qty"
                >{pick && pick.qty !== item.quantity
                  ? pick.qty + '/'
                  : ''}{item.quantity}</span
              >
            {/if}
            {#if pick}<span class="item-selected-check">&check;</span>{/if}
          </button>
        {:else}
          <div class="grid-cell" aria-hidden="true"></div>
        {/if}
      {/each}
    </div>
    {#if active && editing && active.quantity > 1}
      <div class="quantity">
        <span
          >{itemDisplayName(active.item_def_id, active.enchant, $locale)}</span
        >
        <QuantityStepper
          compact
          bind:value={editing.qty}
          max={active.quantity}
        />
      </div>
    {/if}
    <footer>
      <button
        disabled={selectMode && !chosen.length}
        onclick={() => take(selectMode ? chosen : null)}
      >
        {selectMode ? $t('bundle.selected') : $t('bundle.all')}
      </button>
    </footer>
  </div>
{/if}

<style>
  .bundle-window {
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    max-height: calc(100dvh - 64px);
  }
  @media (max-width: 600px) and (min-height: 500px) {
    .bundle-window {
      top: calc(8px + env(safe-area-inset-top));
      transform: translateX(-50%);
      max-height: clamp(184px, 100dvh - 370px, 350px);
    }
  }
  .bundle-window .container-grid {
    grid-template-columns: repeat(5, var(--container-slot-size));
  }
  button.grid-cell {
    padding: 0;
    background: transparent;
    touch-action: pan-y;
  }
  button.grid-cell:hover {
    border-color: #d2aa50;
  }
  .select-btn {
    margin-left: auto;
  }
  .quantity {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 8px;
    width: 0;
    min-width: 100%;
    justify-content: space-between;
  }
  .quantity span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  footer button {
    width: 100%;
    margin-top: 8px;
    color: #e6edf3;
    border: 1px solid #ffffff33;
    border-radius: 4px;
    padding: 6px 2px;
    font-size: 11px;
    font-weight: 700;
    background: #36526b;
  }
  footer button:hover:enabled {
    border-color: #ffffff80;
  }
  footer button:disabled {
    cursor: default;
    color: #8393a4;
    background: #ffffff0d;
  }
</style>

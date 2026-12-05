<script lang="ts">
  import './containerPanel.css'
  import { locale, t } from '../i18n'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import { networkManager } from '../network/socket'
  import { characterPanelVisible } from '../stores/debugStore'
  import { mountOverlay } from '../stores/overlayStack'
  import { closeWatchAutoPanel, watchMode } from '../stores/watchStore'
  import { closeOnLeaveChest } from '../utils/closeOnLeave'
  import {
    FALLBACK_ICON,
    dragMeta,
    isOverInventory,
    isOverSelector,
    startDrag,
  } from '../stores/dragStore'
  import {
    uniformWardrobe,
    type UniformWardrobeItem,
  } from '../stores/maidStore'
  import { draggablePanel } from '../actions/draggablePanel'
  import { itemTooltip } from '../actions/itemTooltip'
  import { buildInventorySlots } from './inventorySlots'

  const WARDROBE_COLUMNS = 4
  const WARDROBE_MIN_ROWS = 4

  const wardrobe = $derived($uniformWardrobe)
  const wardrobeId = $derived(wardrobe?.wardrobe_id)
  const isOpen = $derived(wardrobe !== null)
  const cells = $derived(
    buildInventorySlots(
      wardrobe?.available ?? [],
      WARDROBE_COLUMNS,
      WARDROBE_MIN_ROWS
    )
  )
  const returning = $derived(
    $dragMeta !== null &&
      !('skill' in $dragMeta) &&
      $dragMeta.source.type !== 'rack' &&
      !!wardrobe?.returnable &&
      wardrobe.borrowed.some((item) => item.item_id === $dragMeta?.instanceId)
  )
  const close = () => {
    uniformWardrobe.set(null)
    closeWatchAutoPanel(characterPanelVisible)
  }

  $effect(() => {
    if (isOpen) return mountOverlay('uniformWardrobe', close)
  })

  $effect(() => closeOnLeaveChest(wardrobeId, close))

  function move(itemId: number, take: boolean, equip: boolean) {
    if (watchMode || !wardrobe) return
    networkManager.sendUniformWardrobeMove(
      wardrobe.wardrobe_id,
      itemId,
      take,
      equip
    )
  }

  function dragOff(e: PointerEvent, item: UniformWardrobeItem) {
    if (watchMode || e.button !== 0) return
    e.preventDefault()
    const def = getItemDef(item.item_def_id)
    startDrag(
      e,
      {
        instanceId: item.item_id,
        defId: item.item_def_id,
        enchant: item.enchant,
        equipSlot: def?.equipSlot ?? null,
        source: { type: 'rack' },
        icon: def?.icon ?? FALLBACK_ICON,
      },
      (x, y) => {
        if (isOverSelector('.character-panel', x, y)) {
          move(item.item_id, true, true)
        } else if (isOverInventory(x, y)) {
          move(item.item_id, true, false)
        }
      }
    )
  }
</script>

{#if wardrobe}
  <div
    class="container-panel"
    class:drop-target={returning}
    role="dialog"
    aria-label={$t('maid.wardrobe.title')}
    data-panel="uniformWardrobe"
    data-uniform-wardrobe
    use:draggablePanel={'uniformWardrobe'}
  >
    <div class="panel-header" data-drag-handle>
      <span class="panel-title">{$t('maid.wardrobe.title')}</span>
      <button class="close-btn" onclick={close} aria-label={$t('common.close')}
        >&times;</button
      >
    </div>

    <p class="container-hint">
      {$t(
        wardrobe.returnable
          ? 'maid.wardrobe.returnHint'
          : wardrobe.available.length > 0
            ? 'maid.wardrobe.takeHint'
            : wardrobe.borrowed.length > 0
              ? 'maid.wardrobe.keepHint'
              : 'maid.wardrobe.emptyHint'
      )}
    </p>

    {#if wardrobe.borrowed.length > 0}
      <div class="owed-section">
        <span class="owed-label">{$t('maid.wardrobe.borrowedLabel')}</span>
        <div class="owed-list">
          {#snippet chipBody(
            item: UniformWardrobeItem,
            def: ReturnType<typeof getItemDef>
          )}
            {#if def}
              <img
                class="owed-icon"
                src="/items/{def.icon}"
                alt=""
                draggable="false"
              />
            {/if}
            <span
              >{itemDisplayName(item.item_def_id, item.enchant, $locale)}</span
            >
          {/snippet}
          {#each wardrobe.borrowed as item (item.item_id)}
            {@const def = getItemDef(item.item_def_id)}
            {#if wardrobe.returnable && !watchMode}
              <button
                type="button"
                class="owed-chip returnable"
                onclick={() => move(item.item_id, false, false)}
                use:itemTooltip={def
                  ? { def, enchant: item.enchant, side: 'right' }
                  : null}
              >
                {@render chipBody(item, def)}
              </button>
            {:else}
              <span
                class="owed-chip"
                use:itemTooltip={def
                  ? { def, enchant: item.enchant, side: 'right' }
                  : null}
              >
                {@render chipBody(item, def)}
              </span>
            {/if}
          {/each}
        </div>
      </div>
    {/if}

    <div class="container-grid">
      {#each cells as item, i (i)}
        {@const def = item ? getItemDef(item.item_def_id) : null}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="grid-cell"
          class:occupied={item !== null}
          use:itemTooltip={def && item
            ? { def, enchant: item.enchant, side: 'right' }
            : null}
          ondblclick={() => {
            if (item) move(item.item_id, true, true)
          }}
          onpointerdown={(e: PointerEvent) => {
            if (item) dragOff(e, item)
          }}
        >
          {#if def && item}
            <img
              class="item-icon"
              src="/items/{def.icon}"
              alt={itemDisplayName(def.id, item.enchant, $locale)}
              draggable="false"
            />
          {/if}
        </div>
      {/each}
    </div>
  </div>
{/if}

<style>
  .drop-target {
    outline: 2px solid #d6aad2;
    outline-offset: -2px;
  }
  .owed-section {
    width: 0;
    min-width: 100%;
    box-sizing: border-box;
    margin: 0 0 8px;
    padding: 8px 10px 6px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .owed-label {
    font-size: 11px;
    color: rgba(230, 237, 243, 0.72);
  }
  .owed-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .owed-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 7px;
    border-radius: 5px;
    border: 1px solid rgba(214, 170, 210, 0.45);
    background: rgba(214, 170, 210, 0.12);
    color: #f0dff0;
    font-size: 11.5px;
    font-family: inherit;
  }
  button.owed-chip.returnable {
    cursor: pointer;
    border-color: rgba(255, 196, 92, 0.7);
    background: rgba(255, 196, 92, 0.14);
    color: #ffe3a3;
  }
  button.owed-chip.returnable:hover {
    background: rgba(255, 196, 92, 0.25);
  }
  .owed-icon {
    width: 16px;
    height: 16px;
    object-fit: contain;
  }
</style>

<script lang="ts">
  import './containerPanel.css'
  import { locale, t } from '../i18n'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import { networkManager } from '../network/socket'
  import { inventoryVisible } from '../stores/debugStore'
  import { mountOverlay } from '../stores/overlayStack'
  import { inventoryStore } from '../stores/inventoryStore'
  import { closeWatchAutoPanel, watchMode } from '../stores/watchStore'
  import { closeOnLeaveOrigin } from '../utils/closeOnLeave'
  import {
    FALLBACK_ICON,
    dragMeta,
    isOverInventory,
    isOverSelector,
    startDrag,
  } from '../stores/dragStore'
  import { watchRack } from '../stores/watchDutyStore'
  import { draggablePanel } from '../actions/draggablePanel'
  import { itemTooltip } from '../actions/itemTooltip'
  import { buildInventorySlots } from './inventorySlots'

  const RACK_COLUMNS = 4
  const RACK_MIN_ROWS = 6

  const rack = $derived($watchRack)
  const isOpen = $derived(rack !== null)
  const cells = $derived(
    buildInventorySlots(rack?.onRack ?? [], RACK_COLUMNS, RACK_MIN_ROWS)
  )
  /** A lent piece is being dragged from the bag or the body: it can land here. */
  const returning = $derived(
    $dragMeta !== null &&
      !('skill' in $dragMeta) &&
      $dragMeta.source.type !== 'rack' &&
      !!rack?.owed.includes($dragMeta.defId)
  )
  const close = () => {
    watchRack.set(null)
    closeWatchAutoPanel(inventoryVisible)
  }

  $effect(() => {
    if (isOpen) return mountOverlay('watchRack', close)
  })

  const rackObjectId = $derived(rack?.objectId)

  $effect(() => {
    if (rackObjectId === undefined || rackObjectId < 0) return
    return closeOnLeaveOrigin(4.5, close)
  })

  /** Lent pieces the player holds, in the bag or worn. */
  const held = $derived(
    new Set(
      [...$inventoryStore.bag, ...Object.values($inventoryStore.equipped)].map(
        (item) => item?.item_def_id
      )
    )
  )
  const missing = $derived(rack ? rack.owed.filter((id) => !held.has(id)) : [])

  function move(itemDefId: string, take: boolean, equip: boolean) {
    if (watchMode || !rack) return
    networkManager.sendWatchRackMove(rack.objectId, itemDefId, take, equip)
  }

  /** Drag a piece off the rack: onto the character to wear it, into the bag to carry it. */
  function dragOff(e: PointerEvent, itemDefId: string) {
    if (watchMode || e.button !== 0) return
    e.preventDefault()
    const def = getItemDef(itemDefId)
    startDrag(
      e,
      {
        instanceId: 0,
        defId: itemDefId,
        enchant: 0,
        equipSlot: def?.equipSlot ?? null,
        source: { type: 'rack' },
        icon: def?.icon ?? FALLBACK_ICON,
      },
      (x, y) => {
        if (isOverSelector('.character-panel', x, y))
          move(itemDefId, true, true)
        else if (isOverInventory(x, y)) move(itemDefId, true, false)
      }
    )
  }
</script>

{#if rack}
  <div
    class="container-panel"
    class:drop-target={returning}
    role="dialog"
    aria-label={$t('watch.rack.title')}
    data-panel="watchRack"
    data-watch-rack
    use:draggablePanel={'watchRack'}
  >
    <div class="panel-header" data-drag-handle>
      <span class="panel-title">{$t('watch.rack.title')}</span>
      <button class="close-btn" onclick={close} aria-label={$t('common.close')}
        >&times;</button
      >
    </div>

    <p class="container-hint">
      {$t(
        rack.owed.length === 0
          ? 'watch.rack.takeHint'
          : rack.returnable
            ? 'watch.rack.putHint'
            : 'watch.rack.keepHint'
      )}
    </p>

    {#if rack.owed.length > 0}
      <div class="owed-section">
        <span class="owed-label">{$t('watch.rack.owedLabel')}</span>
        <div class="owed-list">
          {#each rack.owed as id (id)}
            {@const def = getItemDef(id)}
            <span class="owed-chip" class:missing={!held.has(id)}>
              {#if def}
                <img
                  class="owed-icon"
                  src="/items/{def.icon}"
                  alt=""
                  draggable="false"
                />
              {/if}
              <span>{itemDisplayName(id, 0, $locale)}</span>
            </span>
          {/each}
        </div>
      </div>
    {/if}

    <div class="container-grid">
      {#each cells as id, i (i)}
        {@const def = id ? getItemDef(id) : null}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="grid-cell"
          class:occupied={id !== null}
          use:itemTooltip={def ? { def, side: 'right' } : null}
          ondblclick={() => {
            if (id) move(id, true, true)
          }}
          onpointerdown={(e: PointerEvent) => {
            if (id) dragOff(e, id)
          }}
        >
          {#if def}
            <img
              class="item-icon"
              src="/items/{def.icon}"
              alt={itemDisplayName(def.id, 0, $locale)}
              draggable="false"
            />
          {/if}
        </div>
      {/each}
    </div>

    {#if !watchMode && rack.returnable && missing.length > 0}
      <button
        class="settle"
        onclick={() => networkManager.sendWatchRackSettle(rack.objectId)}
      >
        {$t('watch.rack.settleLost')}
      </button>
    {/if}
  </div>
{/if}

<style>
  .owed-section {
    width: 0;
    min-width: 100%;
    margin: 0 0 8px;
    padding: 6px 8px;
    box-sizing: border-box;
    border: 1px solid rgba(95, 212, 255, 0.25);
    border-radius: 6px;
    background: rgba(16, 42, 58, 0.45);
  }

  .owed-label {
    display: block;
    margin-bottom: 5px;
    color: #8be6ff;
    font-size: 11px;
    font-weight: 700;
  }

  .owed-list {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }

  .owed-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px 2px 4px;
    border: 1px solid rgba(95, 212, 255, 0.35);
    border-radius: 4px;
    background: rgba(9, 24, 36, 0.78);
    color: #e6f6ff;
    font-size: 11px;
  }

  .owed-chip.missing {
    border-color: rgba(240, 140, 120, 0.5);
    color: #ffb8aa;
  }

  .owed-icon {
    width: 16px;
    height: 16px;
    object-fit: contain;
    image-rendering: pixelated;
  }

  .settle {
    margin-top: 8px;
    padding: 7px 10px;
    border: 1px solid rgba(240, 192, 64, 0.6);
    border-radius: 6px;
    background: rgba(240, 192, 64, 0.12);
    color: #f0c040;
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
</style>

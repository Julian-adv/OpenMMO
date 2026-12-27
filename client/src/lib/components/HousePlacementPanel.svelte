<script lang="ts">
  import { locale, t } from '../i18n'
  import { getItemDef, itemDisplayName } from '../data/itemDefs'
  import { networkManager } from '../network/socket'
  import { inventoryStore } from '../stores/inventoryStore'
  import {
    houseDemolitionError,
    houseDemolitionMode,
    houseDemolitionPending,
    housePlacementMode,
    rotateHousePlacement,
    startHouseDemolitionSelection,
    stopHouseDemolitionSelection,
    stopHousePlacement,
  } from '../stores/housePlacementStore'

  const scrolls = $derived(
    $inventoryStore.bag.flatMap((item) => {
      const def = getItemDef(item.item_def_id)
      return def?.category === 'house_scroll' ? [{ item, def }] : []
    })
  )

  const placingName = $derived.by(() => {
    const mode = $housePlacementMode
    const item = $inventoryStore.bag.find(
      (i) => i.instance_id === mode?.instanceId
    )
    return item
      ? itemDisplayName(item.item_def_id, 0, $locale)
      : (mode?.itemName ?? '')
  })

  function place(instanceId: number) {
    networkManager.sendUseItem(instanceId)
  }
</script>

<div class="house-content">
  <section>
    <strong>{$t('house.scrolls')}</strong>
    {#if scrolls.length === 0}
      <small>{$t('house.noScrolls')}</small>
    {:else}
      <div class="house-list">
        {#each scrolls as { item, def } (item.instance_id)}
          <div class="house-row">
            <img src="/items/{def.icon}" alt="" />
            <span>{itemDisplayName(item.item_def_id, 0, $locale)}</span>
            <button
              disabled={$housePlacementMode !== null ||
                $houseDemolitionMode !== null ||
                $houseDemolitionPending !== null}
              onclick={() => place(item.instance_id)}
              >{$t('house.place')}</button
            >
          </div>
        {/each}
      </div>
    {/if}
  </section>

  {#if $housePlacementMode}
    <section class="placement-status">
      <strong>{$t('house.placing', { item: placingName })}</strong>
      <span
        class:error={$housePlacementMode.reasonKey !== null ||
          $housePlacementMode.error !== null}
      >
        {$housePlacementMode.pending
          ? $t('house.building')
          : $housePlacementMode.reasonKey
            ? $t($housePlacementMode.reasonKey)
            : ($housePlacementMode.error ?? $t('house.clickToBuild'))}
      </span>
      <small>{$t('house.placeHint')}</small>
      <button
        disabled={$housePlacementMode.pending}
        onclick={rotateHousePlacement}
        >{$t('house.rotate', {
          degrees: $housePlacementMode.quarterTurns * 90,
        })}</button
      >
      <button onclick={stopHousePlacement}>{$t('house.cancelPlacement')}</button
      >
    </section>
  {/if}

  <section>
    <strong>{$t('house.demolish.heading')}</strong>
    {#if $houseDemolitionMode}
      <span
        class:error={$houseDemolitionMode.targetHouseId !== null &&
          !$houseDemolitionMode.valid}
        >{$t($houseDemolitionMode.reasonKey)}</span
      >
      <small>{$t('house.demolish.hint')}</small>
      <button class="danger" onclick={stopHouseDemolitionSelection}
        >{$t('house.demolish.cancelSelection')}</button
      >
    {:else}
      <small>{$t('house.demolish.intro')}</small>
      <button
        class="danger"
        disabled={$housePlacementMode !== null ||
          $houseDemolitionPending !== null}
        onclick={startHouseDemolitionSelection}
        >{$t(
          $houseDemolitionPending
            ? 'house.demolish.pending'
            : 'house.demolish.start'
        )}</button
      >
    {/if}
  </section>

  {#if $houseDemolitionError}
    <div class="error" role="status">{$houseDemolitionError}</div>
  {/if}
</div>

<style>
  .house-content {
    display: grid;
    gap: 12px;
    min-width: 310px;
    padding: 12px 16px;
    border-block: 1px solid rgba(226, 185, 59, 0.3);
    font-family: 'Courier New', monospace;
    font-size: 12px;
  }
  section,
  .placement-status {
    display: grid;
    gap: 7px;
  }
  .house-list {
    display: grid;
    gap: 5px;
  }
  .house-row {
    display: grid;
    grid-template-columns: 24px 1fr auto;
    align-items: center;
    gap: 8px;
    padding: 6px;
    border-radius: 5px;
    background: rgba(0, 0, 0, 0.22);
  }
  img {
    width: 24px;
    height: 24px;
    object-fit: contain;
  }
  button {
    cursor: pointer;
    color: #f3e8d2;
    background: #3a3024;
    border: 1px solid #766247;
    border-radius: 4px;
    padding: 5px 9px;
    font-family: inherit;
    font-size: 11px;
    font-weight: bold;
  }
  button.danger {
    border-color: #8b4941;
    background: #4a2723;
  }
  button:disabled {
    cursor: not-allowed;
    opacity: 0.45;
  }
  small {
    color: #aaa;
  }
  .placement-status span,
  section > span {
    color: #9ee69a;
  }
  .error,
  .placement-status span.error {
    color: #ff8989;
  }
</style>

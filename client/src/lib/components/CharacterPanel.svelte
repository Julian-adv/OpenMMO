<script lang="ts">
  import './loanedSlot.css'
  import { locale, t } from '../i18n'
  import { itemDisplayName } from '../data/itemDefs'
  import ItemLockButton from './ItemLockButton.svelte'
  import SkillListItem from './SkillListItem.svelte'
  import { ABILITIES, isAbilityAvailable } from '../data/abilities'
  import {
    inventoryStore,
    isTorchItemDefId,
    itemLockMode,
    playerEffectiveStats,
    wornAmmoStack,
  } from '../stores/inventoryStore'
  import type { EffectiveStatKey, EquipSlot } from '../stores/inventoryStore'
  import { getItemDef, isRangedWeapon, isTwoHanded } from '../data/itemDefs'
  import { networkManager } from '../network/socket'
  import type {
    CharacterAttributes,
    CharacterClass,
    Gender,
  } from '../network/networkTypes'
  import { levelProgress } from '../utils/xpProgress'
  import { useAbility } from '../utils/useAbility'
  import { equipBgCandidates, equipBgFilter } from '../utils/equipBackground'
  import { SvelteSet } from 'svelte/reactivity'
  import { skillsStore } from '../stores/skillsStore'
  import {
    dragMeta,
    startDrag,
    isSlotCompatible,
    isOverInventory,
    isOverAnyDialog,
    FALLBACK_ICON,
  } from '../stores/dragStore'
  import {
    putInUniformWardrobe,
    putOnWatchRack,
    returnToUniformWardrobe,
    returnToWatchRack,
  } from '../utils/watchRackDrop'
  import { isLoanedWatchItem, watchRack } from '../stores/watchDutyStore'
  import { itemTooltip } from '../actions/itemTooltip'
  import { draggablePanel } from '../actions/draggablePanel'
  import CharacterStatusPane from './CharacterStatusPane.svelte'
  import { earnedTitles } from '../stores/titleStore'
  import { gameStore, visibleMana } from '../stores/gameStore'
  import { tempHealth } from '../stores/playerHealthDisplay'
  import { titleName, titleStrBonus } from '../data/titleDefs'
  import {
    characterPanelTab,
    type CharacterPanelTab,
  } from '../stores/debugStore'
  import { watchMode } from '../stores/watchStore'

  interface Props {
    visible: boolean
    name: string
    characterClass: CharacterClass
    level: number
    currentXp: number
    currentHp: number
    maxHp: number
    gender: Gender
    attributes: CharacterAttributes
    onClose: () => void
  }

  let {
    visible,
    name,
    characterClass,
    gender,
    level,
    currentXp,
    currentHp,
    maxHp,
    attributes,
    onClose,
  }: Props = $props()

  const equipBgList = $derived(equipBgCandidates(characterClass, gender))
  const failedEquipBgs = new SvelteSet<string>()
  const equipBg = $derived(
    equipBgList.find((path) => !failedEquipBgs.has(path)) ?? equipBgList.at(-1)
  )

  // Use base stats until the first server update.
  function withBonus(key: EffectiveStatKey): string {
    const base = attributes[key]
    const eff = $playerEffectiveStats?.[key] ?? base
    return eff > base ? `${eff} (+${eff - base})` : `${eff}`
  }

  const classLabel = $derived(
    $t(
      characterClass === 'caveman' && gender === 'female'
        ? 'class.cavewoman'
        : `class.${characterClass}`
    )
  )

  const TABS: CharacterPanelTab[] = ['stats', 'skills', 'status', 'titles']

  const draggedItem = $derived(
    $dragMeta && !('skill' in $dragMeta) ? $dragMeta : null
  )

  const availableAbilities = $derived(
    ABILITIES.filter((ability) =>
      isAbilityAvailable(ability.id, characterClass, $skillsStore.learned)
    )
  )

  // null = wire slot without a panel cell yet (shirt until its items ship)
  const SLOT_POSITIONS: Record<
    EquipSlot,
    { top: number; left: number } | null
  > = {
    head: { top: 9, left: 50 },
    ear: { top: 20, left: 70 },
    neck: { top: 20, left: 30 },
    chest: { top: 30, left: 50 },
    hands: { top: 31, left: 10 },
    main_hand: { top: 45, left: 10 },
    off_hand: { top: 45, left: 90 },
    ring: { top: 59, left: 10 },
    ring_left: { top: 59, left: 90 },
    belt: { top: 45, left: 50 },
    pants: { top: 60, left: 50 },
    boots: { top: 88, left: 50 },
    back: { top: 31, left: 90 },
    shirt: null,
  }

  const VISIBLE_SLOTS = (
    Object.entries(SLOT_POSITIONS) as [
      EquipSlot,
      { top: number; left: number } | null,
    ][]
  ).flatMap(([slot, pos]) => (pos ? [{ slot, ...pos }] : []))

  // Bows occupy the left-hand cell; melee two-handers lock it.
  const mainHandId = $derived($inventoryStore.equipped.main_hand?.item_def_id)
  const heldInLeft = $derived(isRangedWeapon(mainHandId))
  const offHandBlocked = $derived(isTwoHanded(mainHandId) && !heldInLeft)

  // The right-hand cell shows compatible ammo from the bag.
  const ammoKind = $derived(
    heldInLeft ? getItemDef(mainHandId ?? '')?.ammoKind : undefined
  )

  const ammoCell = $derived(wornAmmoStack($inventoryStore) ?? null)

  /** The stored slot a panel cell stands in for. */
  function slotBehind(cell: EquipSlot): EquipSlot {
    if (heldInLeft && cell === 'off_hand') return 'main_hand'
    return cell
  }

  const xpInfo = $derived(levelProgress(level, currentXp))

  function unequip(slot: EquipSlot) {
    if (watchMode) return
    networkManager.sendUnequipItem(slot)
  }

  function onEquipPointerDown(
    e: PointerEvent,
    slot: EquipSlot,
    item: {
      instance_id: number
      item_def_id: string
      enchant: number
      locked?: boolean
      lent?: boolean
    }
  ) {
    if (e.button !== 0) return
    e.preventDefault()
    const def = getItemDef(item.item_def_id)

    startDrag(
      e,
      {
        instanceId: item.instance_id,
        defId: item.item_def_id,
        enchant: item.enchant,
        equipSlot: def?.equipSlot ?? null,
        source: { type: 'equipped', slot },
        icon: def?.icon ?? FALLBACK_ICON,
      },
      (x, y) => {
        if (isOverInventory(x, y)) {
          networkManager.sendUnequipItem(slot)
          return
        }
        if (returnToWatchRack(item.item_def_id, x, y)) return
        if (returnToUniformWardrobe(item.instance_id, x, y)) return
        if (!item.locked && !item.lent && !isOverAnyDialog(x, y)) {
          networkManager.sendDropItems([
            { instance_id: item.instance_id, qty: 1 },
          ])
        }
      }
    )
  }
</script>

{#if visible}
  <div
    class="character-panel"
    role="dialog"
    aria-label={$t('characterPanel.title')}
    use:draggablePanel={'character'}
  >
    <div class="panel-header" data-drag-handle>
      <span class="panel-title">{name}</span>
      <span class="panel-class">{classLabel}</span>
      <button
        class="close-btn"
        aria-label={$t('common.close')}
        onclick={onClose}>&times;</button
      >
    </div>

    <div class="panel-section">
      <div class="tab-row">
        {#each TABS as tab (tab)}
          <button
            class="tab"
            class:active={$characterPanelTab === tab}
            aria-pressed={$characterPanelTab === tab}
            onclick={() => characterPanelTab.set(tab)}
            >{$t(`characterPanel.${tab}`)}</button
          >
        {/each}
      </div>
      <!-- Keep the stats pane laid out to preserve panel size. -->
      <div class="tab-panes">
        <div
          class="pane-stats"
          class:pane-hidden={$characterPanelTab !== 'stats'}
        >
          <div class="stats-grid">
            <div class="stat-row">
              <span class="stat-label">{$t('stat.level')}</span>
              <span class="stat-value level-value">{level}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.hp')}</span>
              <span class="stat-value hp-value"
                >{currentHp}/{maxHp}{#if $tempHealth}
                  <span class="temp-hp">+{$tempHealth}</span
                  >{/if}{#if $playerEffectiveStats?.maxHpBonus}
                  <span class="stat-bonus"
                    >(+{$playerEffectiveStats.maxHpBonus})</span
                  >{/if}</span
              >
            </div>
            {#if $visibleMana}
              <div class="stat-row">
                <span class="stat-label">{$t('stat.mp')}</span>
                <span class="stat-value mana-value"
                  >{$visibleMana.mana}/{$visibleMana.max_mana}</span
                >
              </div>
            {/if}
            <div class="stat-row">
              <span class="stat-label">{$t('stat.guard')}</span>
              <span class="stat-value guard-value">{withBonus('guard')}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.criticalChance')}</span>
              <span class="stat-value"
                >{$playerEffectiveStats
                  ? `${$playerEffectiveStats.criticalChancePercent}%`
                  : '—'}</span
              >
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.str')}</span>
              <span class="stat-value">{withBonus('str')}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.dex')}</span>
              <span class="stat-value">{attributes.dex}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.con')}</span>
              <span class="stat-value">{attributes.con}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.int')}</span>
              <span class="stat-value">{withBonus('int')}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.wis')}</span>
              <span class="stat-value">{attributes.wis}</span>
            </div>
            <div class="stat-row">
              <span class="stat-label">{$t('stat.cha')}</span>
              <span class="stat-value">{withBonus('cha')}</span>
            </div>
          </div>
          <div class="exp-block">
            <div class="exp-header">
              <span class="stat-label exp-label">{$t('stat.exp')}</span>
              <span class="exp-text"
                >{xpInfo.gainedXp}/{xpInfo.neededXp} ({xpInfo.percent}%)</span
              >
            </div>
            <div
              class="exp-track"
              role="progressbar"
              aria-label={$t('stat.exp')}
              aria-valuemin={0}
              aria-valuemax={xpInfo.neededXp}
              aria-valuenow={xpInfo.gainedXp}
            >
              <span class="exp-fill" style={`width: ${xpInfo.progress * 100}%`}
              ></span>
            </div>
          </div>
          <div class="equip-section">
            <img
              class="equip-bg"
              src={equipBg}
              alt=""
              draggable="false"
              style:filter={equipBgFilter(equipBg)}
              onerror={() => {
                if (equipBg) failedEquipBgs.add(equipBg)
              }}
            />
            {#each VISIBLE_SLOTS as { slot, top, left } (slot)}
              {@const stored = slotBehind(slot)}
              {@const torchSwapTarget =
                slot === 'off_hand' &&
                isTwoHanded(mainHandId) &&
                draggedItem?.source.type === 'bag' &&
                isTorchItemDefId(draggedItem.defId)}
              {@const blocked =
                offHandBlocked && slot === 'off_hand' && !torchSwapTarget}
              {@const isQuiverCell = heldInLeft && slot === 'main_hand'}
              {@const ammo = isQuiverCell ? ammoCell : null}
              {@const item = isQuiverCell
                ? ammo
                : $inventoryStore.equipped[stored]}
              {@const def = item ? getItemDef(item.item_def_id) : null}
              {@const isDropTarget =
                torchSwapTarget ||
                (isQuiverCell
                  ? draggedItem !== null &&
                    ammoKind !== undefined &&
                    getItemDef(draggedItem.defId)?.ammoKind === ammoKind
                  : !blocked &&
                    draggedItem &&
                    isSlotCompatible(draggedItem.equipSlot, stored))}
              {@const loaned =
                !ammo &&
                item != null &&
                isLoanedWatchItem(item.item_def_id, $watchRack)}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                class="equip-slot"
                class:loaned-slot={loaned}
                class:blocked
                class:drop-target={isDropTarget}
                style="top:{top}%;left:{left}%"
                title={torchSwapTarget
                  ? $t('characterPanel.equipTorch')
                  : blocked
                    ? $t('characterPanel.bothHandsOccupied')
                    : item
                      ? undefined
                      : isQuiverCell
                        ? $t('characterPanel.noArrows')
                        : $t(`slot.${slot}`)}
                data-equip-slot={torchSwapTarget
                  ? 'off_hand'
                  : isQuiverCell || blocked
                    ? undefined
                    : stored}
                data-ammo-kind={isQuiverCell ? ammoKind : undefined}
                use:itemTooltip={item && def
                  ? { def, item, side: left > 50 ? 'left' : 'right' }
                  : null}
                ondblclick={() => {
                  if (watchMode) return
                  if (ammo) networkManager.sendSelectAmmo(null)
                  else if (
                    item &&
                    !putOnWatchRack(item.item_def_id) &&
                    !putInUniformWardrobe(item.instance_id)
                  )
                    unequip(stored)
                }}
                onpointerdown={(e: PointerEvent) => {
                  if (item && !ammo) onEquipPointerDown(e, stored, item)
                }}
              >
                {#if def}
                  <img
                    class="equip-icon"
                    src="/items/{def.icon}"
                    alt={itemDisplayName(def.id, 0, $locale)}
                    draggable="false"
                  />
                {/if}
                {#if ammo}
                  <span class="item-count">{ammo.quantity}</span>
                {:else if item && item.enchant > 0}
                  <span class="item-enchant">+{item.enchant}</span>
                {/if}
                {#if item && ($itemLockMode || item.locked)}
                  <ItemLockButton {item} />
                {/if}
              </div>
            {/each}
          </div>
        </div>
        {#if $characterPanelTab === 'skills'}
          <div class="pane-skills">
            {#if availableAbilities.length > 0}
              <ul class="ability-list" aria-label={$t('characterPanel.skills')}>
                {#each availableAbilities as ability (ability.id)}
                  <li>
                    <SkillListItem
                      {...ability}
                      name={$t(`ability.${ability.id}.name`)}
                      description={$t(`ability.${ability.id}.description`)}
                      onUse={() => {
                        if (!watchMode) useAbility(ability.id)
                      }}
                    />
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
        {/if}
        {#if $characterPanelTab === 'status'}
          <div class="pane-status">
            <CharacterStatusPane />
          </div>
        {/if}
        {#if $characterPanelTab === 'titles'}
          <div class="pane-titles">
            {#if $earnedTitles.length > 0}
              <div
                class="titles-list"
                role="radiogroup"
                aria-label={$t('characterPanel.titles')}
              >
                <label class="title-row">
                  <input
                    type="radio"
                    name="active-title"
                    checked={!$gameStore.currentPlayer?.title}
                    onchange={() => networkManager.sendSetActiveTitle(null)}
                  />
                  <span class="title-none">{$t('characterPanel.noTitle')}</span>
                </label>
                {#each $earnedTitles as id (id)}
                  <label class="title-row">
                    <input
                      type="radio"
                      name="active-title"
                      checked={$gameStore.currentPlayer?.title === id}
                      onchange={() => networkManager.sendSetActiveTitle(id)}
                    />
                    <span>
                      {$titleName(id)}
                      {#if titleStrBonus(id)}
                        <span class="title-bonus"
                          >{$t('stat.str')} +{titleStrBonus(id)}</span
                        >
                      {/if}
                    </span>
                  </label>
                {/each}
              </div>
            {:else}
              <div class="skills-empty">{$t('characterPanel.noTitlesYet')}</div>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .character-panel {
    --character-panel-width: 364px;
    --equip-section-height: 540px;
    --equip-slot-size: 64px;
    --equip-icon-size: 56px;
    --section-gap: 8px;
    position: fixed;
    left: 16px;
    top: 45%;
    transform: translateY(-50%);
    z-index: 40;
    width: var(--character-panel-width);
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    backdrop-filter: blur(4px);
    padding: 10px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    border-radius: 10px;
    background: rgba(6, 10, 14, 0.88);
    color: #e6edf3;
    font-family: 'Noto Sans KR', sans-serif;
    font-size: 12px;
    pointer-events: auto;
  }

  .panel-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding-bottom: 8px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.15);
    margin-bottom: 8px;
  }

  .panel-title {
    font-size: 14px;
    font-weight: 700;
    color: #f0c040;
  }

  .close-btn {
    background: none;
    border: none;
    color: #9fb2c3;
    font-size: 18px;
    cursor: pointer;
    padding: 0 2px;
    line-height: 1;
  }

  .close-btn:hover {
    color: #fff;
  }

  .panel-class {
    font-size: 11px;
    color: #9fb2c3;
  }

  .panel-section {
    margin-bottom: var(--section-gap);
  }

  .tab-panes {
    position: relative;
  }

  .pane-stats {
    display: flex;
    flex-direction: column;
    gap: var(--section-gap);
  }

  .pane-hidden {
    visibility: hidden;
  }

  .pane-skills,
  .pane-status,
  .pane-titles {
    position: absolute;
    inset: 0;
    overflow-y: auto;
  }

  .pane-skills {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .titles-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: #d5e5f6;
    cursor: pointer;
  }

  .title-bonus {
    color: #68d391;
  }

  .title-none {
    color: #9fb2c3;
  }

  .tab-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 4px;
  }

  .tab {
    background: none;
    border: 1px solid transparent;
    border-radius: 4px;
    padding: 3px 8px;
    font-family: inherit;
    font-size: 11px;
    color: #64798c;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    cursor: pointer;
  }

  .tab:hover {
    color: #cfe3ff;
  }

  .tab.active {
    color: #9fc5ff;
    border-color: rgba(159, 197, 255, 0.45);
    background: rgba(159, 197, 255, 0.08);
  }

  .stats-grid {
    display: grid;
    /* The middle column holds HP, the widest value. */
    grid-template-columns: 1fr 1.2fr 1fr;
    gap: 2px;
  }

  .stat-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 4px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.04);
  }

  .stat-label {
    font-size: 10px;
    color: #9fb2c3;
    min-width: 34px;
  }

  .stat-value {
    font-size: 13px;
    font-weight: 700;
    color: #f5f9fc;
  }

  .level-value {
    color: #f0c040;
  }

  .mana-value {
    color: #60a5fa;
  }

  .hp-value {
    color: #6ee7b7;
    white-space: nowrap;
  }

  .temp-hp {
    color: #faf089;
  }

  .stat-bonus {
    font-size: 11px;
    font-weight: 600;
  }

  .guard-value {
    color: #a78bfa;
  }

  .exp-block {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .exp-header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 10px;
  }

  .exp-label {
    color: #9fc5ff;
  }

  .exp-text {
    font-size: 11px;
    color: #d5e5f6;
  }

  .exp-track {
    position: relative;
    height: 7px;
    border-radius: 999px;
    overflow: hidden;
    background: rgba(64, 98, 135, 0.45);
    border: 1px solid rgba(166, 200, 238, 0.25);
  }

  .exp-fill {
    position: absolute;
    inset: 0 auto 0 0;
    background: linear-gradient(90deg, #58a6ff 0%, #7fd0ff 100%);
    box-shadow: 0 0 10px rgba(88, 166, 255, 0.4);
  }

  .ability-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 6px 0;
    list-style: none;
  }

  .skills-empty {
    padding: 4px 0;
    color: #9fb2c3;
    font-size: 11px;
  }

  .equip-section {
    position: relative;
    border-radius: 6px;
    min-height: var(--equip-section-height);
  }

  .equip-bg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
    object-position: center bottom;
    opacity: 0.4;
    pointer-events: none;
  }

  .equip-slot {
    position: absolute;
    width: var(--equip-slot-size);
    height: var(--equip-slot-size);
    transform: translate(-50%, -50%);
    border: 1px solid rgba(255, 255, 255, 0.3);
    border-radius: 6px;
    background: rgba(148, 156, 164, 0.34);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
  }

  .equip-slot.blocked {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .equip-slot:hover {
    border-color: rgba(240, 192, 64, 0.6);
    background: rgba(166, 158, 126, 0.42);
    z-index: 10;
  }

  .equip-slot.drop-target {
    border-color: rgba(88, 255, 88, 0.8);
    background: rgba(88, 160, 88, 0.4);
    box-shadow: 0 0 8px rgba(88, 255, 88, 0.4);
  }

  .equip-icon {
    width: var(--equip-icon-size);
    height: var(--equip-icon-size);
    image-rendering: pixelated;
    pointer-events: none;
  }

  .item-enchant {
    left: 4px;
  }

  /* How many rounds are left in the chosen pile. Bottom-right, clear of the
     enchant badge, which no ammunition ever carries. White rather than the
     gold the coin readouts use: this is a count of arrows, not money. */
  .item-count {
    position: absolute;
    right: 4px;
    bottom: 2px;
    font-size: 11px;
    font-weight: 700;
    color: #ffffff;
    text-shadow: 0 0 3px rgba(0, 0, 0, 0.9);
    pointer-events: none;
  }

  @media (max-width: 600px), (pointer: coarse) {
    .character-panel {
      --character-panel-width: min(
        292px,
        calc(
          100vw - 16px - env(safe-area-inset-left) - env(safe-area-inset-right)
        )
      );
      --equip-section-height: min(
        330px,
        calc(
          100dvh - 228px - env(safe-area-inset-top) -
            env(safe-area-inset-bottom)
        )
      );
      --equip-slot-size: 44px;
      --equip-icon-size: 38px;
      --section-gap: 6px;
      left: calc(8px + env(safe-area-inset-left));
      top: calc(8px + env(safe-area-inset-top));
      transform: none;
      max-height: calc(
        100dvh - 16px - env(safe-area-inset-top) - env(safe-area-inset-bottom)
      );
      padding: 8px;
      border-radius: 8px;
      overflow-y: auto;
      overscroll-behavior: contain;
      -webkit-overflow-scrolling: touch;
    }

    .panel-header {
      padding-bottom: 6px;
      margin-bottom: 6px;
      gap: 8px;
    }

    .panel-title {
      min-width: 0;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      font-size: 13px;
    }

    .panel-class {
      font-size: 10px;
      white-space: nowrap;
    }

    .close-btn {
      min-width: 32px;
      min-height: 32px;
      font-size: 22px;
    }

    .tab-row {
      margin-bottom: 3px;
    }

    .tab {
      font-size: 10px;
      min-height: 24px;
    }

    .stat-row {
      gap: 4px;
      padding: 2px 3px;
    }

    .stat-label {
      min-width: 28px;
      font-size: 9px;
    }

    .stat-value {
      font-size: 11px;
    }

    .exp-header {
      gap: 6px;
    }

    .exp-text {
      font-size: 10px;
    }

    .exp-track {
      height: 6px;
    }
  }

  @media (max-width: 340px) {
    .character-panel {
      --equip-section-height: min(
        300px,
        calc(
          100dvh - 220px - env(safe-area-inset-top) -
            env(safe-area-inset-bottom)
        )
      );
      --equip-slot-size: 40px;
      --equip-icon-size: 34px;
    }
  }
</style>

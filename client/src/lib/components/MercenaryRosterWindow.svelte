<script lang="ts">
  import './hudDialog.css'
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { mountOverlay } from '../stores/overlayStack'
  import { watchMode } from '../stores/watchStore'
  import { closeOnLeaveNpc } from '../utils/closeOnLeave'
  import { itemDisplayName } from '../data/itemDefs'
  import { COPPER_PER_GOLD, formatGold } from '../utils/currency'
  import {
    mercenaryEscortPercent,
    mercenaryHireCost,
    mercenaryRoster,
    MERCENARY_MAX_LEVEL_ABOVE,
  } from '../stores/mercenaryStore'

  const roster = $derived($mercenaryRoster)
  const npcId = $derived(roster?.npcPlayerId)
  let tab = $state<'hire' | 'work'>('hire')
  let picked = $state<number | null>(null)
  let rateGold = $state(3)
  let intro = $state('')
  let ending = $state<number | null>(null)
  let opened = $state(false)

  const close = () => {
    mercenaryRoster.set(null)
    opened = false
  }

  $effect(() => mountOverlay('mercenaryRoster', close))
  $effect(() => closeOnLeaveNpc(npcId, close))

  $effect(() => {
    if (roster && !opened) {
      opened = true
      tab = 'hire'
      rateGold = Math.round(roster.hourlyRate / 100) / 100
      intro = roster.intro ?? ''
      picked = null
    }
  })

  const pickedEntry = $derived(
    roster?.entries.find((e) => e.character_id === picked) ?? null
  )
  const cost = $derived(
    pickedEntry
      ? mercenaryHireCost(pickedEntry.hourly_rate, pickedEntry.official)
      : null
  )
  const maxLevel = $derived(
    roster ? roster.employerLevel + MERCENARY_MAX_LEVEL_ABOVE : 0
  )
  const minGold = $derived(roster ? roster.minRate / COPPER_PER_GOLD : 0.5)
  const maxGold = $derived(roster ? roster.maxRate / COPPER_PER_GOLD : 10)
  const parsedRateCopper = $derived(
    Math.round(Math.max(0, Number(rateGold) || 0) * COPPER_PER_GOLD)
  )

  function hire() {
    if (watchMode || !roster || !pickedEntry) return
    networkManager.sendMercenaryOffer(
      roster.npcPlayerId,
      pickedEntry.character_id
    )
    picked = null
  }

  function apply() {
    if (watchMode || !roster) return
    networkManager.sendMercenaryApply(
      roster.npcPlayerId,
      parsedRateCopper,
      intro
    )
  }

  function switchToMaids() {
    if (!roster) return
    const targetNpc = roster.npcPlayerId
    close()
    networkManager.sendMaidDeskVisit(targetNpc)
  }

  function formatLeft(secs: number) {
    const m = Math.floor(secs / 60)
    const s = secs % 60
    return `${m}:${String(s).padStart(2, '0')}`
  }
</script>

{#if roster}
  <div class="hud-dialog-layer">
    <div
      class="hud-dialog merc-dialog"
      role="dialog"
      aria-labelledby="merc-title"
    >
      <div class="panel-header">
        <h2 class="panel-title" id="merc-title">{$t('maid.title')}</h2>
        <button
          type="button"
          class="close-btn"
          onclick={close}
          title={$t('common.close')}
          aria-label={$t('common.close')}>&times;</button
        >
      </div>

      <div class="office-switch" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected="false"
          onclick={switchToMaids}>{$t('maid.officeTabMaids')}</button
        >
        <button type="button" role="tab" class="active" aria-selected="true"
          >{$t('maid.officeTabMercenaries')}</button
        >
      </div>

      <div class="tabs" role="tablist">
        <button
          type="button"
          role="tab"
          class:active={tab === 'hire'}
          aria-selected={tab === 'hire'}
          onclick={() => (tab = 'hire')}>{$t('mercenary.tabHire')}</button
        >
        <button
          type="button"
          role="tab"
          class:active={tab === 'work'}
          aria-selected={tab === 'work'}
          onclick={() => (tab = 'work')}>{$t('mercenary.tabWork')}</button
        >
      </div>

      {#if tab === 'hire'}
        <p class="hint">
          {$t('mercenary.hireIntro', { maxLevel })}
        </p>
        {#if roster.entries.length === 0}
          <p class="hint">{$t('mercenary.empty')}</p>
        {:else}
          <ul class="entries">
            {#each roster.entries as entry (entry.character_id)}
              <li class:picked={picked === entry.character_id}>
                <div class="who">
                  <strong class="name">{entry.name}</strong>
                  {#if entry.official}
                    <span class="badge">{$t('maid.official')}</span>
                  {/if}
                  <span class="badge class-badge"
                    >{$t(`class.${entry.class}`)}</span
                  >
                  <span class="meta">
                    {$t('maid.level', { level: entry.level })} · Guard {entry.guard}
                  </span>
                  <span class="rate">
                    {entry.official && entry.hourly_rate === 0
                      ? $t('mercenary.firstFree')
                      : formatGold(entry.hourly_rate)}
                  </span>
                </div>
                {#if entry.weapon_def_id}
                  <p class="meta">
                    {$t('mercenary.weapon', {
                      weapon: itemDisplayName(
                        entry.weapon_def_id,
                        entry.weapon_enchant
                      ),
                    })}
                  </p>
                {/if}
                {#if entry.intro}<p class="intro">{entry.intro}</p>{/if}
                <p class="meta">
                  {$t('mercenary.record', {
                    completed: entry.record.completed,
                    contracts: entry.record.contracts,
                    escort: mercenaryEscortPercent(entry.record),
                  })}
                </p>
                {#if entry.hired}
                  <p class="meta">{$t('mercenary.hired')}</p>
                {:else if !entry.online}
                  <p class="meta">{$t('mercenary.offline')}</p>
                {:else if entry.level > maxLevel}
                  <p class="meta warn">
                    {$t('mercenary.levelTooHigh', { maxLevel })}
                  </p>
                {:else if roster.contracts.length === 0 && !watchMode}
                  <button
                    type="button"
                    class="btn primary choose-btn"
                    class:active={picked === entry.character_id}
                    onclick={() =>
                      (picked =
                        picked === entry.character_id
                          ? null
                          : entry.character_id)}>{$t('maid.choose')}</button
                  >
                {/if}
              </li>
            {/each}
          </ul>
        {/if}

        {#if pickedEntry && cost}
          <div class="terms">
            <p class="meta">
              {#if pickedEntry.official && cost.escrow === 0}
                {$t('mercenary.firstFreeTerms')}
              {:else if cost.fee > 0}
                {$t('mercenary.costWithFee', {
                  escrow: formatGold(cost.escrow),
                  fee: formatGold(cost.fee),
                })}
              {:else}
                {$t('mercenary.cost', { escrow: formatGold(cost.escrow) })}
              {/if}
            </p>
            <div class="row">
              <button
                type="button"
                class="btn primary"
                disabled={watchMode}
                onclick={hire}
              >
                {pickedEntry.official
                  ? $t('mercenary.hireNow')
                  : $t('mercenary.sendOffer')}
              </button>
              <button type="button" class="btn" onclick={() => (picked = null)}
                >{$t('common.cancel')}</button
              >
            </div>
          </div>
        {/if}
      {:else}
        <p class="hint">{$t('mercenary.workIntro')}</p>
        <label class="field">
          <span
            >{$t('mercenary.rateLabel', {
              min: formatGold(roster.minRate),
              max: formatGold(roster.maxRate),
            })}</span
          >
          <input
            type="number"
            min={minGold}
            max={maxGold}
            step="0.1"
            bind:value={rateGold}
            disabled={watchMode}
          />
        </label>
        <label class="field">
          <span>{$t('maid.introLabel')}</span>
          <input
            type="text"
            maxlength={80}
            bind:value={intro}
            disabled={watchMode}
          />
        </label>
        <div class="row">
          <button
            type="button"
            class="btn primary"
            disabled={watchMode}
            onclick={apply}
          >
            {roster.listed ? $t('mercenary.update') : $t('mercenary.apply')}
          </button>
          {#if roster.listed}
            <button
              type="button"
              class="btn"
              disabled={watchMode}
              onclick={() => {
                networkManager.sendMercenaryWithdraw()
                mercenaryRoster.update((r) =>
                  r ? { ...r, listed: false, intro: null } : r
                )
              }}>{$t('maid.withdraw')}</button
            >
          {/if}
        </div>

        {#if roster.offers.length > 0}
          <h3 class="section-title">{$t('maid.offers')}</h3>
          <ul class="entries">
            {#each roster.offers as offer (offer.offer_id)}
              <li>
                <p class="intro">
                  {$t('mercenary.offerLine', {
                    employer: offer.employer_name,
                    level: offer.employer_level,
                    wage: formatGold(offer.hourly_rate),
                  })}
                </p>
                <div class="row">
                  <button
                    type="button"
                    class="btn primary"
                    disabled={watchMode}
                    onclick={() =>
                      networkManager.sendMercenaryOfferRespond(
                        offer.offer_id,
                        true
                      )}>{$t('maid.accept')}</button
                  >
                  <button
                    type="button"
                    class="btn"
                    disabled={watchMode}
                    onclick={() =>
                      networkManager.sendMercenaryOfferRespond(
                        offer.offer_id,
                        false
                      )}>{$t('maid.decline')}</button
                  >
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}

      {#if roster.contracts.length > 0}
        <h3 class="section-title">{$t('maid.contracts')}</h3>
        <ul class="entries">
          {#each roster.contracts as contract (contract.contract_id)}
            <li>
              <p class="intro">
                {$t('mercenary.contractLine', {
                  employer: contract.employer_name,
                  mercenary: contract.mercenary_name,
                  escorted: contract.escorted_ticks,
                  total: contract.total_ticks,
                  time: formatLeft(contract.secs_left),
                })}
              </p>
              {#if ending === contract.contract_id}
                <p class="meta">
                  {contract.as_employer
                    ? $t('mercenary.endAsk')
                    : $t('mercenary.quitAsk')}
                </p>
                <div class="row">
                  <button
                    type="button"
                    class="btn danger"
                    disabled={watchMode}
                    onclick={() => {
                      ending = null
                      networkManager.sendMercenaryEndContract(
                        contract.contract_id
                      )
                    }}>{$t('maid.yes')}</button
                  >
                  <button
                    type="button"
                    class="btn"
                    onclick={() => (ending = null)}>{$t('maid.no')}</button
                  >
                </div>
              {:else}
                <button
                  type="button"
                  class="btn danger choose-btn"
                  disabled={watchMode}
                  onclick={() => (ending = contract.contract_id)}
                >
                  {contract.as_employer ? $t('maid.end') : $t('maid.quit')}
                </button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
{/if}

<style>
  .merc-dialog {
    width: 440px;
    max-height: calc(100vh - 32px);
    overflow-y: auto;
    line-height: 1.5;
    scrollbar-width: thin;
    scrollbar-color: rgba(113, 128, 150, 0.5) transparent;
  }
  .office-switch,
  .tabs {
    display: flex;
    gap: 6px;
  }
  .office-switch button,
  .tabs button {
    flex: 1;
    padding: 5px 8px;
    border: 1px solid rgba(255, 255, 255, 0.18);
    border-radius: 4px;
    background: none;
    color: #9fb2c3;
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
  .office-switch button.active {
    border-color: rgba(126, 200, 255, 0.65);
    background: rgba(126, 200, 255, 0.14);
    color: #9cd6ff;
  }
  .tabs button.active {
    border-color: rgba(240, 192, 64, 0.65);
    background: rgba(240, 192, 64, 0.12);
    color: #f0c040;
  }
  .section-title {
    margin: 2px 0 0;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
    color: #f0c040;
    font-size: 12px;
    font-weight: 700;
  }
  .meta {
    color: #9fb2c3;
    font-size: 11px;
  }
  .meta.warn {
    color: #f0a875;
  }
  .intro {
    color: #d5e5f6;
  }
  .entries {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 38vh;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: rgba(113, 128, 150, 0.5) transparent;
  }
  .entries li {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 6px;
    background: rgba(255, 255, 255, 0.03);
  }
  .entries li.picked {
    border-color: rgba(240, 192, 64, 0.65);
    background: rgba(240, 192, 64, 0.08);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .name {
    color: #f5f9fc;
    font-size: 13px;
  }
  .rate {
    margin-left: auto;
    color: #f0c040;
    font-size: 12px;
    font-weight: 700;
  }
  .badge {
    padding: 1px 6px;
    border: 1px solid rgba(240, 192, 64, 0.45);
    border-radius: 999px;
    background: rgba(240, 192, 64, 0.1);
    color: #f0c040;
    font-size: 10px;
    font-weight: 700;
    line-height: 1.3;
    white-space: nowrap;
  }
  .badge.class-badge {
    border-color: rgba(126, 200, 255, 0.45);
    background: rgba(126, 200, 255, 0.1);
    color: #9cd6ff;
  }
  .choose-btn {
    align-self: flex-start;
    margin-top: 2px;
    padding: 3px 10px;
  }
  .terms {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: #9fb2c3;
    font-size: 11px;
  }
  input {
    min-width: 0;
    padding: 5px 7px;
    border: 1px solid rgba(255, 255, 255, 0.2);
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.35);
    color: #e6edf3;
    font: inherit;
    font-size: 12px;
    color-scheme: dark;
  }
  input:focus-visible {
    border-color: #f0c040;
    outline: none;
  }
  .row {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .btn.primary:hover:not(:disabled),
  .btn.primary.active {
    border-color: #f0c040;
    background: rgba(240, 192, 64, 0.14);
    color: #ffe07a;
  }
  .btn.danger {
    border-color: rgba(255, 143, 143, 0.55);
    color: #ff8f8f;
  }
  .btn.danger:hover:not(:disabled) {
    border-color: rgba(255, 143, 143, 0.85);
    background: rgba(255, 143, 143, 0.12);
    color: #ffb3b3;
  }
</style>

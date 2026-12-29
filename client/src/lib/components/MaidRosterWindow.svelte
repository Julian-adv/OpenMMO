<script lang="ts">
  import './hudDialog.css'
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { mountOverlay } from '../stores/overlayStack'
  import { watchMode } from '../stores/watchStore'
  import { closeOnLeaveNpc } from '../utils/closeOnLeave'
  import {
    contractEscrow,
    maidRoster,
    MAX_DAYS,
    OFFICIAL_MAX_DAYS,
    OFFICIAL_SHIFT_WAGE,
    SHIFT_WAGE,
    type MaidRosterEntry,
    type MaidShift,
  } from '../stores/maidStore'
  import { formatGold } from '../utils/currency'

  const roster = $derived($maidRoster)
  const npcId = $derived(roster?.npcPlayerId)
  let tab = $state<'hire' | 'work'>('hire')
  let picked = $state<number | null>(null)
  let shift = $state<MaidShift>('Day')
  let days = $state(3)
  let intro = $state('')
  let ending = $state<number | null>(null)
  let opened = $state(false)

  const close = () => {
    maidRoster.set(null)
    opened = false
  }

  $effect(() => mountOverlay('maidRoster', close))

  $effect(() => closeOnLeaveNpc(npcId, close))

  // Pick the tab and intro once per opening.
  $effect(() => {
    if (roster && !opened) {
      opened = true
      tab = roster.ownsEstate ? 'hire' : 'work'
      intro = roster.intro ?? ''
      picked = null
    }
  })

  const pickedEntry = $derived(
    roster?.entries.find((entry) => entry.character_id === picked) ?? null
  )
  const maxDays = $derived(pickedEntry?.official ? OFFICIAL_MAX_DAYS : MAX_DAYS)
  const cost = $derived(
    contractEscrow(
      Math.min(Math.max(days, 1), maxDays),
      pickedEntry?.official ?? false
    )
  )

  function record(entry: MaidRosterEntry) {
    return $t('maid.record', {
      shifts: entry.record.shifts,
      served: entry.record.served,
      guests: entry.record.guests,
      absent: entry.record.absent,
    })
  }

  function hire() {
    if (watchMode || !roster || !pickedEntry) return
    networkManager.sendMaidOffer(
      roster.npcPlayerId,
      pickedEntry.character_id,
      shift,
      Math.min(Math.max(Math.round(days), 1), maxDays)
    )
    picked = null
  }
</script>

{#if roster}
  <div class="hud-dialog-layer">
    <div
      class="hud-dialog maid-dialog"
      role="dialog"
      aria-labelledby="maid-title"
    >
      <div class="panel-header">
        <h2 class="panel-title" id="maid-title">{$t('maid.title')}</h2>
        <button
          type="button"
          class="close-btn"
          onclick={close}
          title={$t('common.close')}
          aria-label={$t('common.close')}>&times;</button
        >
      </div>

      <div class="office-switch" role="tablist">
        <button type="button" role="tab" class="active" aria-selected="true"
          >{$t('maid.officeTabMaids')}</button
        >
        <button
          type="button"
          role="tab"
          aria-selected="false"
          onclick={() => {
            const targetNpc = roster.npcPlayerId
            close()
            networkManager.sendMercenaryDeskVisit(targetNpc)
          }}>{$t('maid.officeTabMercenaries')}</button
        >
      </div>

      <div class="tabs" role="tablist">
        <button
          type="button"
          role="tab"
          class:active={tab === 'hire'}
          aria-selected={tab === 'hire'}
          onclick={() => (tab = 'hire')}>{$t('maid.tabHire')}</button
        >
        <button
          type="button"
          role="tab"
          class:active={tab === 'work'}
          aria-selected={tab === 'work'}
          onclick={() => (tab = 'work')}>{$t('maid.tabWork')}</button
        >
      </div>

      {#if tab === 'hire'}
        <p class="hint">
          {$t('maid.hireIntro', {
            official: formatGold(OFFICIAL_SHIFT_WAGE),
            applicant: formatGold(SHIFT_WAGE),
          })}
        </p>
        {#if !roster.ownsEstate}
          <p class="hint">{$t('maid.needEstate')}</p>
        {/if}
        {#if roster.entries.length === 0}
          <p class="hint">{$t('maid.empty')}</p>
        {:else}
          <ul class="entries">
            {#each roster.entries as entry (entry.character_id)}
              <li class:picked={picked === entry.character_id}>
                <div class="who">
                  <strong class="name">{entry.name}</strong>
                  {#if entry.official}<span class="badge"
                      >{$t('maid.official')}</span
                    >{/if}
                  <span class="meta"
                    >{$t('maid.level', { level: entry.level })} · {$t(
                      entry.female ? 'maid.female' : 'maid.male'
                    )}</span
                  >
                </div>
                {#if entry.intro}<p class="intro">{entry.intro}</p>{/if}
                <p class="meta">{record(entry)}</p>
                {#if entry.hired}
                  <p class="meta">
                    {$t('maid.hiredFor', {
                      shift: $t(`maid.shift.${entry.hired}`),
                    })}
                  </p>
                {:else if roster.ownsEstate && !watchMode}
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
        {#if pickedEntry}
          <div class="terms">
            <div class="terms-grid">
              <label class="field">
                {$t('maid.shiftLabel')}
                <select bind:value={shift}>
                  <option value="Day">{$t('maid.shift.Day')}</option>
                  <option value="Night">{$t('maid.shift.Night')}</option>
                </select>
              </label>
              <label class="field">
                {$t('maid.daysLabel', { max: maxDays })}
                <input type="number" min="1" max={maxDays} bind:value={days} />
              </label>
            </div>
            <p class="meta">
              {$t(cost.fee ? 'maid.costWithFee' : 'maid.cost', {
                escrow: formatGold(cost.escrow),
                fee: formatGold(cost.fee),
              })}
            </p>
            <div class="actions">
              <button type="button" class="btn primary large" onclick={hire}
                >{$t(
                  pickedEntry.official ? 'maid.hireNow' : 'maid.sendOffer'
                )}</button
              >
            </div>
          </div>
        {/if}
      {:else}
        <p class="hint">
          {$t('maid.workIntro', { wage: formatGold(SHIFT_WAGE) })}
        </p>
        <label class="field">
          {$t('maid.introLabel')}
          <input maxlength="80" bind:value={intro} />
        </label>
        {#if !watchMode}
          <div class="row">
            <button
              type="button"
              class="btn primary large"
              onclick={() =>
                networkManager.sendMaidApply(roster.npcPlayerId, intro)}
              >{$t(
                roster.intro === null ? 'maid.apply' : 'maid.update'
              )}</button
            >
            {#if roster.intro !== null}
              <button
                type="button"
                class="btn large"
                onclick={() => {
                  networkManager.sendMaidWithdraw()
                  maidRoster.set({ ...roster, intro: null, offers: [] })
                }}>{$t('maid.withdraw')}</button
              >
            {/if}
          </div>
        {/if}
        {#if roster.offers.length > 0}
          <h3 class="section-title">{$t('maid.offers')}</h3>
          <ul class="entries">
            {#each roster.offers as offer (offer.offer_id)}
              <li>
                <p>
                  {$t('maid.offerLine', {
                    estate: offer.estate_name,
                    owner: offer.owner_name,
                    shift: $t(`maid.shift.${offer.shift}`),
                    days: offer.days,
                  })}
                </p>
                {#if !watchMode}
                  <div class="row">
                    <button
                      type="button"
                      class="btn primary"
                      onclick={() =>
                        networkManager.sendMaidOfferRespond(
                          roster.npcPlayerId,
                          offer.offer_id,
                          true
                        )}>{$t('maid.accept')}</button
                    >
                    <button
                      type="button"
                      class="btn"
                      onclick={() =>
                        networkManager.sendMaidOfferRespond(
                          roster.npcPlayerId,
                          offer.offer_id,
                          false
                        )}>{$t('maid.decline')}</button
                    >
                  </div>
                {/if}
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
              <p>
                {$t('maid.contractLine', {
                  estate: contract.estate_name,
                  maid: contract.maid_name,
                  shift: $t(`maid.shift.${contract.shift}`),
                  done: contract.shifts_done,
                  days: contract.days,
                  paid: formatGold(contract.paid),
                })}
              </p>
              {#if !watchMode}
                {#if ending === contract.contract_id}
                  <div class="row">
                    <span class="hint"
                      >{$t(
                        contract.as_owner ? 'maid.endAsk' : 'maid.quitAsk'
                      )}</span
                    >
                    <button
                      type="button"
                      class="btn danger"
                      onclick={() => {
                        ending = null
                        networkManager.sendMaidEndContract(contract.contract_id)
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
                    class="btn choose-btn"
                    onclick={() => (ending = contract.contract_id)}
                    >{$t(contract.as_owner ? 'maid.end' : 'maid.quit')}</button
                  >
                {/if}
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
{/if}

<style>
  .maid-dialog {
    width: 420px;
    max-height: calc(100vh - 32px);
    overflow-y: auto;
    line-height: 1.5;
    scrollbar-width: thin;
    scrollbar-color: rgba(113, 128, 150, 0.5) transparent;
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
  .intro {
    color: #d5e5f6;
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
  .tabs button:hover:not(.active) {
    color: #fff;
    border-color: rgba(255, 255, 255, 0.4);
  }
  .tabs button.active {
    border-color: rgba(240, 192, 64, 0.65);
    background: rgba(240, 192, 64, 0.12);
    color: #f0c040;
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
  .terms-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 8px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    color: #9fb2c3;
    font-size: 11px;
  }
  input,
  select {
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
  input:focus-visible,
  select:focus-visible {
    border-color: #f0c040;
    outline: none;
  }
  option {
    background: #0e141a;
    color: #e6edf3;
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

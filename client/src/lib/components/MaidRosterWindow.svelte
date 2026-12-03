<script lang="ts">
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { mountOverlay } from '../stores/overlayStack'
  import {
    contractEscrow,
    maidRoster,
    MAX_DAYS,
    OFFICIAL_MAX_DAYS,
    type MaidRosterEntry,
    type MaidShift,
  } from '../stores/maidStore'
  import { formatGold } from '../utils/currency'

  const roster = $derived($maidRoster)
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
    if (!roster || !pickedEntry) return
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
  <div class="maid-backdrop">
    <div class="maid-dialog" role="dialog" aria-labelledby="maid-title">
      <h2 id="maid-title">{$t('maid.title')}</h2>
      <div class="tabs" role="tablist">
        <button
          role="tab"
          class:active={tab === 'hire'}
          aria-selected={tab === 'hire'}
          onclick={() => (tab = 'hire')}>{$t('maid.tabHire')}</button
        >
        <button
          role="tab"
          class:active={tab === 'work'}
          aria-selected={tab === 'work'}
          onclick={() => (tab = 'work')}>{$t('maid.tabWork')}</button
        >
      </div>

      {#if tab === 'hire'}
        <p class="hint">{$t('maid.hireIntro')}</p>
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
                  <strong>{entry.name}</strong>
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
                {:else if roster.ownsEstate}
                  <button
                    class="small"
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
            <label>
              {$t('maid.shiftLabel')}
              <select bind:value={shift}>
                <option value="Day">{$t('maid.shift.Day')}</option>
                <option value="Night">{$t('maid.shift.Night')}</option>
              </select>
            </label>
            <label>
              {$t('maid.daysLabel', { max: maxDays })}
              <input type="number" min="1" max={maxDays} bind:value={days} />
            </label>
            <p class="meta">
              {$t(cost.fee ? 'maid.costWithFee' : 'maid.cost', {
                escrow: formatGold(cost.escrow),
                fee: formatGold(cost.fee),
              })}
            </p>
            <button onclick={hire}
              >{$t(
                pickedEntry.official ? 'maid.hireNow' : 'maid.sendOffer'
              )}</button
            >
          </div>
        {/if}
      {:else}
        <p class="hint">{$t('maid.workIntro')}</p>
        <label class="intro-field">
          {$t('maid.introLabel')}
          <input maxlength="80" bind:value={intro} />
        </label>
        <div class="row">
          <button
            onclick={() =>
              networkManager.sendMaidApply(roster.npcPlayerId, intro)}
            >{$t(roster.intro === null ? 'maid.apply' : 'maid.update')}</button
          >
          {#if roster.intro !== null}
            <button
              class="secondary"
              onclick={() => {
                networkManager.sendMaidWithdraw()
                maidRoster.set({ ...roster, intro: null, offers: [] })
              }}>{$t('maid.withdraw')}</button
            >
          {/if}
        </div>
        {#if roster.offers.length > 0}
          <h3>{$t('maid.offers')}</h3>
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
                <div class="row">
                  <button
                    class="small"
                    onclick={() =>
                      networkManager.sendMaidOfferRespond(
                        roster.npcPlayerId,
                        offer.offer_id,
                        true
                      )}>{$t('maid.accept')}</button
                  >
                  <button
                    class="small secondary"
                    onclick={() =>
                      networkManager.sendMaidOfferRespond(
                        roster.npcPlayerId,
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
        <h3>{$t('maid.contracts')}</h3>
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
              {#if ending === contract.contract_id}
                <div class="row">
                  <span class="hint"
                    >{$t(
                      contract.as_owner ? 'maid.endAsk' : 'maid.quitAsk'
                    )}</span
                  >
                  <button
                    class="small danger"
                    onclick={() => {
                      ending = null
                      networkManager.sendMaidEndContract(contract.contract_id)
                    }}>{$t('maid.yes')}</button
                  >
                  <button
                    class="small secondary"
                    onclick={() => (ending = null)}>{$t('maid.no')}</button
                  >
                </div>
              {:else}
                <button
                  class="small secondary"
                  onclick={() => (ending = contract.contract_id)}
                  >{$t(contract.as_owner ? 'maid.end' : 'maid.quit')}</button
                >
              {/if}
            </li>
          {/each}
        </ul>
      {/if}

      <div class="actions">
        <button class="secondary" onclick={close}>{$t('common.close')}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .maid-backdrop {
    position: absolute;
    inset: 0;
    z-index: 45;
    display: grid;
    place-items: center;
    padding: 16px;
    box-sizing: border-box;
    background: rgba(8, 5, 4, 0.58);
    backdrop-filter: blur(2px);
  }
  .maid-dialog {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: min(460px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow-y: auto;
    box-sizing: border-box;
    padding: 22px;
    border: 1px solid rgba(200, 184, 138, 0.7);
    border-radius: 12px;
    background: #18160f;
    color: #f3e8d2;
    box-shadow: 0 22px 55px rgba(0, 0, 0, 0.55);
    font:
      12px/1.5 'Noto Sans KR',
      sans-serif;
  }
  h2 {
    margin: 0;
    color: #fff4df;
    font-size: 18px;
  }
  h3 {
    margin: 6px 0 0;
    color: #fff4df;
    font-size: 14px;
  }
  p {
    margin: 0;
  }
  .hint {
    color: #a99f8c;
  }
  .meta {
    color: #a99f8c;
  }
  .intro {
    color: #dbc98f;
  }
  .tabs {
    display: flex;
    gap: 6px;
  }
  .tabs button {
    flex: 1;
    background: #2b251f;
    border-color: #675b4e;
  }
  .tabs button.active {
    background: #6b5a2e;
    border-color: #c8b88a;
  }
  .entries {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 36vh;
    overflow-y: auto;
  }
  .entries li {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px;
    border: 1px solid #3b342b;
    border-radius: 7px;
  }
  .entries li.picked {
    border-color: #c8b88a;
  }
  .who {
    display: flex;
    align-items: baseline;
    gap: 6px;
    flex-wrap: wrap;
  }
  .badge {
    padding: 0 6px;
    border-radius: 4px;
    background: #4a3f22;
    color: #ffe3a3;
  }
  .terms,
  .intro-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    color: #dbc98f;
  }
  input,
  select {
    padding: 6px 8px;
    border: 1px solid #675b4e;
    border-radius: 6px;
    background: #2b251f;
    color: #f3e8d2;
    font: inherit;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
  }
  button {
    padding: 8px 12px;
    border: 1px solid #c8b88a;
    border-radius: 7px;
    background: #6b5a2e;
    color: #fff4df;
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
  button.small {
    padding: 4px 10px;
    align-self: flex-start;
  }
  button.secondary {
    border-color: #675b4e;
    background: #2b251f;
  }
  button.danger {
    border-color: rgba(240, 160, 140, 0.55);
    background: rgba(240, 160, 140, 0.15);
    color: #f0b8a8;
  }
</style>

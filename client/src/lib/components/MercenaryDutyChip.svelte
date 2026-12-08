<script lang="ts">
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { maidDuty } from '../stores/maidStore'
  import { mercenaryDuty, type MercenaryStance } from '../stores/mercenaryStore'
  import { watchDuty } from '../stores/watchDutyStore'

  const STANCES: MercenaryStance[] = ['guard', 'aggressive', 'follow']

  let confirming = $state(false)
  let now = $state(Date.now())

  const active = $derived($mercenaryDuty !== null)

  $effect(() => {
    if (!active) return
    now = Date.now()
    const timer = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(timer)
  })

  function timeLeft(secs: number, receivedAt: number) {
    const elapsed = Math.max(0, now - receivedAt)
    const s = Math.max(0, secs - Math.floor(elapsed / 1000))
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
  }

  const stackOffset = $derived(($watchDuty ? 1 : 0) + ($maidDuty ? 1 : 0))
</script>

{#if $mercenaryDuty}
  {@const duty = $mercenaryDuty}
  <div
    class="merc-duty"
    class:out-of-range={!duty.in_range}
    style:top={`${84 + stackOffset * 62}px`}
  >
    <div class="merc-row">
      <span>
        {$t(
          duty.as_employer
            ? 'mercenary.chipEmployer'
            : 'mercenary.chipMercenary',
          {
            name: duty.partner_name,
            escorted: duty.escorted_ticks,
            total: duty.total_ticks,
            time: timeLeft(duty.secs_left, duty.receivedAt),
          }
        )}
      </span>
      <span class="range" class:ok={duty.in_range}>
        {duty.in_range ? $t('mercenary.inRange') : $t('mercenary.outOfRange')}
      </span>
      {#if duty.as_employer && duty.official}
        <div class="stances">
          {#each STANCES as stance (stance)}
            <button
              class:active={duty.stance === stance}
              onclick={() =>
                networkManager.sendMercenarySetStance(duty.contract_id, stance)}
              >{$t(`mercenary.stance.${stance}`)}</button
            >
          {/each}
        </div>
      {/if}
      {#if confirming}
        <span class="hint">
          {duty.as_employer ? $t('mercenary.endAsk') : $t('mercenary.quitAsk')}
        </span>
        <button
          class="quit"
          onclick={() => {
            confirming = false
            networkManager.sendMercenaryEndContract(duty.contract_id)
          }}>{$t('maid.yes')}</button
        >
        <button onclick={() => (confirming = false)}>{$t('maid.no')}</button>
      {:else}
        <button class="quit" onclick={() => (confirming = true)}>
          {duty.as_employer ? $t('maid.end') : $t('maid.quit')}
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .merc-duty {
    position: fixed;
    z-index: 45;
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    width: max-content;
    max-width: calc(100vw - 24px);
    box-sizing: border-box;
    padding: 7px 14px;
    border-radius: 10px;
    border: 1px solid rgba(126, 200, 255, 0.55);
    background: rgba(6, 10, 14, 0.88);
    color: #e6edf3;
    font-family: 'Noto Sans KR', sans-serif;
    font-size: 13px;
    pointer-events: auto;
  }
  .merc-duty.out-of-range {
    border-color: rgba(240, 168, 117, 0.7);
  }
  .merc-row {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .range {
    font-size: 11px;
    color: #f0a875;
  }
  .range.ok {
    color: #7ee3a8;
  }
  .stances {
    display: flex;
    gap: 4px;
  }
  .hint {
    color: #ffe3a3;
  }
  button {
    cursor: pointer;
    background: rgba(126, 200, 255, 0.1);
    border: 1px solid rgba(126, 200, 255, 0.45);
    border-radius: 4px;
    padding: 3px 8px;
    font-family: inherit;
    font-size: 12px;
    color: #cfe8ff;
  }
  button.active {
    border-color: #f0c040;
    background: rgba(240, 192, 64, 0.18);
    color: #ffe07a;
  }
  button.quit {
    border-color: rgba(240, 160, 140, 0.55);
    background: rgba(240, 160, 140, 0.1);
    color: #f0b8a8;
  }
</style>

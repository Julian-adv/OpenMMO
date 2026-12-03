<script lang="ts">
  import { onDestroy } from 'svelte'
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { maidDuty } from '../stores/maidStore'

  let confirming = $state(false)
  let now = $state(Date.now())
  const timer = setInterval(() => (now = Date.now()), 1000)
  onDestroy(() => clearInterval(timer))

  function left(secs: number, receivedAt: number) {
    const s = Math.max(0, secs - Math.floor((now - receivedAt) / 1000))
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
  }
</script>

{#if $maidDuty}
  {@const duty = $maidDuty}
  <div class="maid-duty" class:marked={duty.served < duty.guests}>
    <span>
      {$t('maid.chip', {
        estate: duty.estate_name,
        served: duty.served,
        guests: duty.guests,
      })}
    </span>
    {#if !duty.clocked_in}
      <span class="hint">{$t('maid.chipGoToEstate')}</span>
    {/if}
    {#each duty.waiting as guest (guest.player_id)}
      <span class="hint"
        >{$t('maid.chipGuest', {
          name: guest.name,
          time: left(guest.secs_left, duty.receivedAt),
        })}</span
      >
    {/each}
    {#if confirming}
      <span class="hint">{$t('maid.quitAsk')}</span>
      <button
        class="quit"
        onclick={() => {
          confirming = false
          networkManager.sendMaidEndContract(duty.contract_id)
        }}>{$t('maid.yes')}</button
      >
      <button onclick={() => (confirming = false)}>{$t('maid.no')}</button>
    {:else}
      <button class="quit" onclick={() => (confirming = true)}
        >{$t('maid.quit')}</button
      >
    {/if}
  </div>
{/if}

<style>
  .maid-duty {
    position: fixed;
    z-index: 45;
    top: 120px;
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    width: max-content;
    max-width: calc(100vw - 24px);
    box-sizing: border-box;
    padding: 6px 12px;
    border-radius: 10px;
    border: 1px solid rgba(214, 170, 210, 0.5);
    background: rgba(6, 10, 14, 0.88);
    color: #e6edf3;
    font-family: 'Noto Sans KR', sans-serif;
    font-size: 13px;
    pointer-events: auto;
  }
  .maid-duty.marked {
    border-color: rgba(255, 196, 92, 0.6);
  }
  .hint {
    color: #ffe3a3;
  }
  button {
    cursor: pointer;
    background: rgba(214, 170, 210, 0.1);
    border: 1px solid rgba(214, 170, 210, 0.5);
    border-radius: 4px;
    padding: 4px 8px;
    font-family: inherit;
    font-size: inherit;
    color: #ecd2ea;
  }
  button.quit {
    border-color: rgba(240, 160, 140, 0.55);
    background: rgba(240, 160, 140, 0.1);
    color: #f0b8a8;
  }
</style>

<script lang="ts">
  import { t, type MessageKey } from '../i18n'
  import { networkManager } from '../network/socket'
  import { inventoryStore } from '../stores/inventoryStore'
  import {
    maidDuty,
    maidSoupCount,
    MAID_RETURN_SCROLL,
    type MaidDuty,
  } from '../stores/maidStore'
  import { watchDuty } from '../stores/watchDutyStore'

  let confirming = $state(false)
  let now = $state(Date.now())

  $effect(() => {
    const duty = $maidDuty
    if (!duty?.on_shift || duty.waiting.length === 0) return
    now = Date.now()
    const timer = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(timer)
  })

  const hasSoup = $derived(
    Boolean(
      $maidDuty?.on_shift && $maidDuty.waiting.length > 0 && $maidSoupCount > 0
    )
  )
  const returnScroll = $derived(
    $maidDuty && !$maidDuty.on_estate
      ? ($inventoryStore.bag.find(
          (item) => item.item_def_id === MAID_RETURN_SCROLL && item.quantity > 0
        ) ?? null)
      : null
  )

  function left(secs: number, receivedAt: number) {
    const s = Math.max(0, secs - Math.floor((now - receivedAt) / 1000))
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
  }

  function guideKey(
    duty: MaidDuty,
    carryingSoup: boolean,
    hasScroll: boolean
  ): MessageKey {
    if (duty.uniform === 'need_return') {
      if (!duty.on_estate) {
        return hasScroll
          ? 'maid.guide.useScrollToReturnUniform'
          : 'maid.guide.returnUniformFromAway'
      }
      return 'maid.guide.returnUniform'
    }
    if (!duty.on_shift) {
      if (duty.on_estate) return 'maid.guide.waitShift'
      return hasScroll
        ? 'maid.guide.useScrollBeforeShift'
        : 'maid.guide.goBeforeShift'
    }
    if (!duty.on_estate) {
      if (!duty.clocked_in) {
        return hasScroll
          ? 'maid.guide.useScrollToClockIn'
          : 'maid.guide.goToClockIn'
      }
      return hasScroll
        ? 'maid.guide.useScrollToReturn'
        : 'maid.guide.returnToEstate'
    }
    if (duty.uniform === 'need_draw') return 'maid.guide.drawUniform'
    if (duty.uniform === 'need_wear') return 'maid.guide.wearUniform'
    if (duty.waiting.length > 0) {
      return carryingSoup ? 'maid.guide.serveSoup' : 'maid.guide.takeSoup'
    }
    return 'maid.guide.waitGuest'
  }
</script>

{#if $maidDuty}
  {@const duty = $maidDuty}
  {@const shiftLabel = $t(`maid.shift.${duty.shift}`)}
  {@const guide = guideKey(duty, hasSoup, returnScroll !== null)}
  <div
    class="maid-duty"
    class:below-watch={!!$watchDuty}
    class:marked={duty.uniform === 'need_return' ||
      duty.uniform === 'need_draw' ||
      duty.uniform === 'need_wear' ||
      (duty.on_shift && (duty.served < duty.guests || duty.waiting.length > 0))}
  >
    <div class="maid-row">
      <span>
        {#if duty.on_shift}
          {$t('maid.chip', {
            estate: duty.estate_name,
            served: duty.served,
            guests: duty.guests,
          })}
        {:else}
          {$t('maid.chipWaiting', {
            estate: duty.estate_name,
            shift: shiftLabel,
          })}
        {/if}
      </span>
      {#each duty.waiting as guest (guest.player_id)}
        <span class="hint"
          >{$t('maid.chipGuest', {
            name: guest.name,
            time: left(guest.secs_left, duty.receivedAt),
          })}</span
        >
      {/each}
      {#if !duty.on_estate && returnScroll}
        <button
          onclick={() => networkManager.sendUseItem(returnScroll.instance_id)}
          >{$t('maid.useScroll')}</button
        >
      {/if}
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
    <span class="guide"
      >{$t(guide, { estate: duty.estate_name, shift: shiftLabel })}</span
    >
  </div>
{/if}

<style>
  .maid-duty {
    position: fixed;
    z-index: 45;
    top: 84px;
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
    border: 1px solid rgba(214, 170, 210, 0.5);
    background: rgba(6, 10, 14, 0.88);
    color: #e6edf3;
    font-family: 'Noto Sans KR', sans-serif;
    font-size: 13px;
    pointer-events: auto;
  }
  .maid-duty.below-watch {
    top: 146px;
  }
  .maid-row {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 10px;
  }
  .maid-duty.marked {
    border-color: rgba(255, 196, 92, 0.6);
  }
  .hint {
    color: #ffe3a3;
  }
  .guide {
    font-size: 11.5px;
    line-height: 1.35;
    color: #ffe3a3;
    text-align: center;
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

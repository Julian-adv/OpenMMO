<script lang="ts">
  import './hudDialog.css'
  import { locale, t } from '../i18n'
  import { npcDisplayName } from '../i18n/npcs'
  import { networkManager } from '../network/socket'
  import { mountOverlay } from '../stores/overlayStack'
  import { watchOffer } from '../stores/watchDutyStore'
  import { watchMode } from '../stores/watchStore'
  import { closeOnLeaveNpc } from '../utils/closeOnLeave'
  import { formatGold } from '../utils/currency'

  const TERMS = ['rollCall', 'share', 'gear', 'work', 'return'] as const

  const offer = $derived($watchOffer)
  const npcId = $derived(offer?.npcPlayerId)
  const close = () => watchOffer.set(null)

  $effect(() => {
    if (offer) return mountOverlay('watchOffer', close)
  })

  $effect(() => closeOnLeaveNpc(npcId, close))

  function accept() {
    if (watchMode || !offer) return
    networkManager.sendWatchShiftAccept(offer.npcPlayerId, offer.sergeant)
    close()
  }

  const clock = (minute: number) =>
    `${String(Math.floor(minute / 60)).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}`
</script>

{#if offer}
  <div class="hud-dialog-layer">
    <div
      class="hud-dialog watch-offer"
      role="dialog"
      aria-labelledby="watch-offer-title"
    >
      <div class="panel-header">
        <h2 class="panel-title" id="watch-offer-title">
          {$t('watch.offer.title')}
        </h2>
        <button
          type="button"
          class="close-btn"
          onclick={close}
          title={$t('common.close')}
          aria-label={$t('common.close')}>&times;</button
        >
      </div>
      <p class="intro">
        {$t('watch.offer.intro', {
          sergeant: npcDisplayName(offer.sergeant, $locale),
          departs: clock(offer.departsMinute),
          wage: formatGold(offer.wage),
        })}
      </p>
      <ul>
        {#each TERMS as term (term)}
          <li>{$t(`watch.offer.${term}`)}</li>
        {/each}
      </ul>
      <p class="ask">{$t('watch.offer.ask')}</p>
      <div class="actions">
        <button type="button" class="btn large" onclick={close}
          >{$t(watchMode ? 'common.close' : 'watch.offer.no')}</button
        >
        {#if !watchMode}
          <button type="button" class="btn primary large" onclick={accept}
            >{$t('watch.offer.yes')}</button
          >
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .watch-offer {
    width: min(440px, calc(100vw - 32px));
    padding: 14px;
    gap: 10px;
    line-height: 1.55;
  }
  .intro {
    color: #9fb2c3;
  }
  .ask {
    color: #e6edf3;
    font-weight: 600;
  }
  ul {
    margin: 0;
    padding-left: 18px;
  }
  li {
    padding: 2px 0;
  }
  .actions {
    gap: 8px;
    margin-top: 4px;
  }
</style>

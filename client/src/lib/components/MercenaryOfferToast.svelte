<script lang="ts">
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import {
    pendingMercenaryOffers,
    MERCENARY_OFFER_TTL_MS,
  } from '../stores/mercenaryStore'
  import { formatGold } from '../utils/currency'
  import QueuedConsentToast from './QueuedConsentToast.svelte'
</script>

<QueuedConsentToast
  queue={pendingMercenaryOffers}
  ttlMs={MERCENARY_OFFER_TTL_MS}
  label={$t('mercenary.offerToastTitle')}
  top="28%"
  accent="#f0c040"
  acceptLabel={$t('maid.accept')}
  declineLabel={$t('maid.decline')}
  respond={(offer, accept) =>
    networkManager.sendMercenaryOfferRespond(offer.offer_id, accept)}
>
  {#snippet children(offer)}
    {$t('mercenary.offerToastMessage', {
      employer: offer.employer_name,
      level: offer.employer_level,
      wage: formatGold(offer.hourly_rate),
    })}
  {/snippet}
</QueuedConsentToast>

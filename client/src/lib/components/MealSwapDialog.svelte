<script lang="ts">
  import './hudDialog.css'
  import { locale, t } from '../i18n'
  import { debuffPresentation } from '../data/debuffPresentation'
  import { mealManager } from '../managers/mealManager'
  import { networkManager } from '../network/socket'
  import { mountOverlay } from '../stores/overlayStack'

  const confirmation = mealManager.confirmation
  const plate = $derived(
    $confirmation && mealManager.meals.get($confirmation.mealId)
  )
  const close = () => confirmation.set(null)

  function open(dialog: HTMLDialogElement) {
    dialog.showModal()
    return mountOverlay('mealSwap', close)
  }

  function eat() {
    if (plate && !plate.eaten) networkManager.sendEatMeal(plate.id)
    close()
  }
</script>

{#if $confirmation && plate && !plate.eaten}
  <dialog
    class="hud-dialog"
    {@attach open}
    aria-labelledby="meal-warning"
    oncancel={close}
    onkeydown={(event) => event.stopPropagation()}
  >
    <p id="meal-warning">
      {$t('meal.replace', {
        item: plate.item_def_id,
        buff: debuffPresentation($confirmation.buffId, $locale).label,
      })}
    </p>
    <div class="actions">
      <button class="btn large" onclick={close}>{$t('common.cancel')}</button>
      <button class="btn large primary" onclick={eat}>{$t('meal.eat')}</button>
    </div>
  </dialog>
{/if}

<style>
  dialog.hud-dialog {
    width: min(360px, calc(100vw - 32px));
    padding: 18px;
    gap: 16px;
    font-size: 14px;
    line-height: 1.6;
    word-break: keep-all;
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 35%);
  }
  .actions {
    gap: 8px;
  }
</style>

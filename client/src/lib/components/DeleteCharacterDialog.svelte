<script lang="ts">
  import { t } from '../i18n'
  import {
    INSTANT_DELETION_MAX_LEVEL,
    SHORT_DELETION_MAX_LEVEL,
    deletionWait,
  } from '../utils/characterDeletion'

  interface Props {
    name: string
    level: number
    onDelete: (
      confirmName: string
    ) => Promise<{ ok: boolean; message?: string }>
    onCancel: () => void
  }

  let { name, level, onDelete, onCancel }: Props = $props()

  let typedName = $state('')
  let errorMessage = $state('')
  let isDeleting = $state(false)
  const wait = $derived(deletionWait(level))
  const matches = $derived(typedName.trim() === name)

  async function submit(event: Event) {
    event.preventDefault()
    if (isDeleting) return
    if (!matches) {
      errorMessage = $t('characterDelete.nameMismatch')
      return
    }

    isDeleting = true
    errorMessage = ''
    const result = await onDelete(typedName.trim())
    isDeleting = false

    if (!result.ok) {
      errorMessage = result.message ?? $t('characterSelect.deleteFailed')
    }
  }
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key === 'Escape' && !isDeleting) onCancel()
  }}
/>

<div class="backdrop">
  <form class="dialog" onsubmit={submit}>
    <h2>{$t('characterDelete.title', { name })}</h2>
    <p class="wait" class:instant={wait === 'instant'}>
      {#if wait === 'instant'}
        {$t('characterDelete.waitInstant', { max: INSTANT_DELETION_MAX_LEVEL })}
      {:else if wait === 'hour'}
        {$t('characterDelete.waitHour', {
          min: INSTANT_DELETION_MAX_LEVEL + 1,
          max: SHORT_DELETION_MAX_LEVEL,
        })}
      {:else}
        {$t('characterDelete.waitDay', { min: SHORT_DELETION_MAX_LEVEL + 1 })}
      {/if}
    </p>
    <p>{$t('characterSelect.lastCharacterDeletionNotice')}</p>
    <label for="delete-character-name">
      {$t('characterDelete.prompt', { name })}
    </label>
    <!-- svelte-ignore a11y_autofocus -->
    <input
      id="delete-character-name"
      type="text"
      bind:value={typedName}
      maxlength="24"
      placeholder={name}
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      disabled={isDeleting}
      autofocus
    />
    {#if errorMessage}
      <div class="error-message">{errorMessage}</div>
    {/if}
    <div class="actions">
      <button
        type="button"
        class="secondary"
        onclick={onCancel}
        disabled={isDeleting}
      >
        {$t('common.cancel')}
      </button>
      <button type="submit" class="danger" disabled={isDeleting || !matches}>
        {isDeleting
          ? $t('characterSelect.deleting')
          : $t('characterSelect.delete')}
      </button>
    </div>
  </form>
</div>

<style>
  .backdrop {
    font-family: 'Noto Sans KR', sans-serif;
    position: fixed;
    inset: 0;
    z-index: 20;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(6, 10, 16, 0.7);
    color: #edf2f7;
  }

  .dialog {
    width: min(380px, calc(100vw - 32px));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    border: 1px solid #61738a;
    border-radius: 10px;
    background: #16202c;
  }

  h2 {
    margin: 0;
    font-size: 18px;
    overflow-wrap: anywhere;
  }

  p,
  label {
    margin: 0;
    font-size: 13px;
    color: #9fb0c6;
  }

  .wait {
    color: #edf2f7;
  }

  .wait.instant {
    color: #ffbf9f;
  }

  label {
    overflow-wrap: anywhere;
  }

  input {
    font-family: inherit;
    box-sizing: border-box;
    height: 36px;
    padding: 0 10px;
    border: 1px solid #61738a;
    border-radius: 7px;
    background: #0f1720;
    color: #edf2f7;
    font-size: 14px;
  }

  .error-message {
    font-size: 13px;
    color: #ff8686;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .actions button {
    box-sizing: border-box;
    height: 36px;
    border-radius: 7px;
    padding: 0 16px;
    font-size: 14px;
    cursor: pointer;
  }

  .actions button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .danger {
    border: 1px solid #b04040;
    background: #3a1a1a;
    color: #ffa0a0;
    font-weight: 600;
  }

  .secondary {
    border: 1px solid #61738a;
    background: #1c2736;
    color: #dbe6f2;
  }
</style>

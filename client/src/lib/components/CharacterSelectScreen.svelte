<script lang="ts">
  import { watchWaiting } from '../stores/watchStore'
  import { onMount } from 'svelte'
  import type { AccountCharacter } from '../network/socket'
  import { t } from '../i18n'
  import type { CharacterSlotLayout } from '../utils/characterSelectLayout'
  import CharacterSlotLabel from './CharacterSlotLabel.svelte'
  import CharacterSummary from './CharacterSummary.svelte'
  import DeleteCharacterDialog from './DeleteCharacterDialog.svelte'

  interface Props {
    accountName: string
    characters: AccountCharacter[]
    selectedCharacterId: number | null
    slotLayout: CharacterSlotLayout[]
    onSlotClick: (slotIndex: number) => void
    onStartGame: (
      characterId: number
    ) => Promise<{ ok: boolean; message?: string; renameRequired?: boolean }>
    onDeleteCharacter: (
      characterId: number,
      cancel?: boolean,
      confirmName?: string
    ) => Promise<{ ok: boolean; message?: string }>
    onLogout: () => void
    playing: string | null
    onWatch: () => Promise<{ ok: boolean; message?: string }>
  }

  let {
    accountName,
    characters,
    selectedCharacterId,
    slotLayout,
    onSlotClick,
    onStartGame,
    onDeleteCharacter,
    onLogout,
    playing,
    onWatch,
  }: Props = $props()

  let isStarting = $state(false)
  let isDeleting = $state(false)
  let isWatching = $state(false)
  let deleteDialogCharacterId = $state<number | null>(null)
  let errorMessage = $state('')
  let now = $state(Date.now())
  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(timer)
  })
  let selectedCharacter = $derived(
    characters.find((character) => character.id === selectedCharacterId)
  )
  let deleteDialogCharacter = $derived(
    characters.find((character) => character.id === deleteDialogCharacterId)
  )
  let viewportWidth = $state(0)
  let viewportHeight = $state(0)
  let cardsHeight = $state(0)
  let detailsHeight = $state(0)
  const compact = $derived(viewportWidth <= 600 || viewportHeight <= 700)

  function isBusy() {
    return isStarting || isDeleting || isWatching
  }

  async function handleWatch() {
    if (isBusy()) return
    isWatching = true
    errorMessage = ''
    const result = await onWatch()
    isWatching = false
    if (!result.ok) errorMessage = result.message ?? ''
  }

  async function handleStart(characterId?: number) {
    const id = characterId ?? selectedCharacterId
    if (!id || isBusy() || characters.find((c) => c.id === id)?.deletion_due_at)
      return

    isStarting = true
    errorMessage = ''
    const result = await onStartGame(id)
    isStarting = false

    if (!result.ok && !result.renameRequired) {
      errorMessage = result.message ?? $t('characterSelect.enterFailed')
    }
  }

  async function handleDelete() {
    if (!selectedCharacterId || isBusy()) return

    const character = characters.find((c) => c.id === selectedCharacterId)
    if (!character) return

    errorMessage = ''
    if (!character.deletion_due_at) {
      deleteDialogCharacterId = character.id
      return
    }
    isDeleting = true
    const result = await onDeleteCharacter(selectedCharacterId, true)
    isDeleting = false

    if (!result.ok) {
      errorMessage = result.message ?? $t('characterSelect.deleteFailed')
    }
  }

  async function confirmDelete(characterId: number, confirmName: string) {
    const result = await onDeleteCharacter(characterId, false, confirmName)
    if (result.ok) deleteDialogCharacterId = null
    return result
  }
</script>

<!-- The shared Canvas renders the 3D scene. -->
<div
  class="character-select-overlay"
  bind:clientWidth={viewportWidth}
  bind:clientHeight={viewportHeight}
  style:--details-height={`${selectedCharacter ? detailsHeight : 0}px`}
>
  <div class="top-bar">
    <h1 class="title">{$t('characterSelect.title')}</h1>
    <p class="account-name">{$t('characterSelect.account')}: {accountName}</p>
  </div>

  <div class="character-slots" bind:clientHeight={cardsHeight}>
    {#each slotLayout as layout, index (index)}
      {@const character = characters[index]}
      <CharacterSlotLabel
        {character}
        {layout}
        {compact}
        availableHeight={cardsHeight}
        selected={character?.id === selectedCharacterId}
        disabled={isBusy()}
        onclick={() => onSlotClick(index)}
        ondblclick={() => character && handleStart(character.id)}
      />
    {/each}
  </div>

  {#if selectedCharacter}
    <div
      class="mobile-character-info"
      class:deletion-pending={Boolean(selectedCharacter.deletion_due_at)}
      bind:clientHeight={detailsHeight}
    >
      <CharacterSummary character={selectedCharacter} />
    </div>
  {/if}

  {#if selectedCharacter?.deletion_due_at}
    {@const remainingMinutes = Math.max(
      0,
      Math.ceil((selectedCharacter.deletion_due_at * 1000 - now) / 60000)
    )}
    <p class="deletion-notice" role="status">
      {selectedCharacter.deletion_due_at * 1000 <= now
        ? $t('characterSelect.deletionFinalizing')
        : $t('characterSelect.deletionPending', {
            hours: Math.floor(remainingMinutes / 60),
            minutes: remainingMinutes % 60,
          })}
      <br />
      {$t('characterSelect.lastCharacterDeletionNotice')}
    </p>
  {/if}

  {#if playing}
    <div class="playing-notice" role="status">
      <span>
        {isWatching && $watchWaiting
          ? $t('login.watchWaiting')
          : $t('characterSelect.playing', { name: playing })}
      </span>
      <button
        type="button"
        class="primary"
        onclick={handleWatch}
        disabled={isBusy()}
      >
        {isWatching ? $t('login.connecting') : $t('characterSelect.watch')}
      </button>
    </div>
  {/if}

  <div class="bottom-row">
    <button
      type="button"
      class="secondary"
      onclick={onLogout}
      disabled={isBusy()}
    >
      {$t('characterSelect.back')}
    </button>
    <button
      type="button"
      class="primary"
      onclick={() => handleStart()}
      disabled={!selectedCharacterId ||
        Boolean(selectedCharacter?.deletion_due_at) ||
        isBusy()}
    >
      {isStarting
        ? $t('characterSelect.starting')
        : $t('characterSelect.start')}
    </button>
    <button
      type="button"
      class="danger"
      onclick={handleDelete}
      disabled={!selectedCharacterId ||
        isBusy() ||
        Boolean(
          selectedCharacter?.deletion_due_at &&
          selectedCharacter.deletion_due_at * 1000 <= now
        )}
    >
      {isDeleting
        ? $t('characterSelect.deleting')
        : selectedCharacter?.deletion_due_at
          ? $t('characterSelect.cancelDeletion')
          : $t('characterSelect.delete')}
    </button>
    {#if errorMessage}
      <div class="error-message">{errorMessage}</div>
    {/if}
  </div>
</div>

{#if deleteDialogCharacter}
  {@const character = deleteDialogCharacter}
  <DeleteCharacterDialog
    name={character.name}
    level={character.level}
    onDelete={(confirmName) => confirmDelete(character.id, confirmName)}
    onCancel={() => (deleteDialogCharacterId = null)}
  />
{/if}

<style>
  .playing-notice {
    position: absolute;
    left: 50%;
    top: 96px;
    z-index: 5;
    transform: translateX(-50%);
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 14px;
    border: 1px solid #63b3ed;
    border-radius: 8px;
    background: rgba(10, 20, 35, 0.85);
    color: #bee3f8;
    font-size: 14px;
    white-space: nowrap;
  }

  .deletion-notice {
    position: fixed;
    bottom: max(60px, calc(env(safe-area-inset-bottom) + 54px));
    left: 16px;
    right: 16px;
    text-align: center;
    color: #ffbf9f;
    text-shadow: 0 1px 4px #000;
  }

  .character-select-overlay {
    font-family: 'Noto Sans KR', sans-serif;
    position: fixed;
    inset: 0;
    box-sizing: border-box;
    width: 100%;
    max-width: 100vw;
    height: 100vh;
    height: 100dvh;
    overflow: hidden;
    z-index: 1;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    pointer-events: none;
    color: #edf2f7;
    /* The shared Canvas supplies the background. */
  }

  .top-bar {
    text-align: center;
    padding: max(24px, calc(env(safe-area-inset-top) + 12px)) 16px 0;
  }

  .title {
    margin: 0;
    font-size: 28px;
    text-shadow: 0 2px 8px rgba(0, 0, 0, 0.6);
  }

  .account-name {
    margin: 6px 0 0;
    color: #9fb0c6;
    font-size: 13px;
    text-shadow: 0 1px 4px rgba(0, 0, 0, 0.5);
  }

  .character-slots {
    position: absolute;
    inset: 0 0 64px;
    pointer-events: none;
  }

  .mobile-character-info {
    display: none;
  }

  .mobile-character-info.deletion-pending {
    overflow: hidden;
  }

  .mobile-character-info.deletion-pending::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(
      to bottom right,
      transparent calc(50% - 6px),
      #d63d49 calc(50% - 6px),
      #d63d49 calc(50% + 6px),
      transparent calc(50% + 6px)
    );
    pointer-events: none;
  }

  .bottom-row {
    position: fixed;
    bottom: max(16px, calc(env(safe-area-inset-bottom) + 10px));
    left: 16px;
    right: 60px;
    display: flex;
    justify-content: space-between;
    align-items: center;
    pointer-events: auto;
  }

  .bottom-row button {
    box-sizing: border-box;
    height: 36px;
    border-radius: 7px;
    padding: 0 16px;
    font-size: 14px;
    line-height: 1.2;
    cursor: pointer;
  }

  .bottom-row button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .primary {
    border: none;
    background: #2c7be5;
    color: white;
    font-weight: 600;
  }

  .secondary {
    border: 1px solid #61738a;
    background: #1c2736;
    color: #dbe6f2;
  }

  .danger {
    border: 1px solid #b04040;
    background: #3a1a1a;
    color: #ffa0a0;
  }

  .error-message {
    position: absolute;
    bottom: 100%;
    left: 50%;
    transform: translateX(-50%);
    margin-bottom: 10px;
    border: 1px solid #f28b8b;
    border-radius: 7px;
    padding: 10px 12px;
    background: rgba(175, 45, 45, 0.2);
    color: #ffd2d2;
    font-size: 13px;
    width: max-content;
    max-width: min(400px, calc(100vw - 32px));
    text-align: center;
    white-space: pre-line;
  }

  @media (max-width: 600px), (max-height: 700px) {
    .top-bar {
      padding-top: max(14px, calc(env(safe-area-inset-top) + 8px));
    }

    .title {
      font-size: 22px;
    }

    .account-name {
      margin-top: 3px;
      font-size: 12px;
    }

    .bottom-row {
      bottom: max(16px, calc(env(safe-area-inset-bottom) + 10px));
      left: 10px;
      right: 60px;
      gap: 8px;
    }

    .bottom-row button {
      height: 36px;
      padding: 0 12px;
      font-size: 13px;
    }

    .character-slots {
      bottom: calc(80px + var(--details-height));
    }

    .mobile-character-info {
      position: fixed;
      left: 60px;
      right: 60px;
      bottom: max(64px, calc(env(safe-area-inset-bottom) + 58px));
      box-sizing: border-box;
      display: grid;
      gap: 8px;
      padding: 10px 12px;
      border: 1px solid rgba(124, 201, 255, 0.7);
      border-radius: 8px;
      background: rgba(16, 25, 38, 0.88);
      box-shadow: 0 6px 18px rgba(0, 0, 0, 0.35);
      pointer-events: auto;
      backdrop-filter: blur(4px);
    }
  }
</style>

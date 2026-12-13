<script lang="ts">
  import './hudDialog.css'
  import { onMount, untrack } from 'svelte'
  import { t } from '../i18n'
  import {
    PET_KINDS,
    petHungerKey,
    type ShelterState,
  } from '../network/networkTypes'
  import { networkManager } from '../network/socket'
  import { petShelter, heartBurstMs } from '../stores/interactionWindows'
  import { mountOverlay } from '../stores/overlayStack'

  let { shelter }: { shelter: ShelterState } = $props()
  let selected = $state(
    untrack(() =>
      shelter.fed_kind
        ? PET_KINDS.indexOf(shelter.fed_kind)
        : Math.max(0, shelter.affinity.indexOf(100))
    )
  )
  let naming = $state(false)
  let name = $state('')
  let submittedName = $state('')
  let confirming = $state(false)
  let dialog: HTMLDialogElement
  const pet = $derived(shelter.pet)
  const kind = $derived(pet?.kind ?? PET_KINDS[selected])
  const ready = $derived(shelter.affinity[selected] === 100)
  const close = () => petShelter.set(null)
  $effect(() => {
    if (submittedName && pet?.name === submittedName) close()
  })
  function act(command: string) {
    networkManager.sendChatMessage('/pet ' + command)
  }
  onMount(() => {
    const unregister = mountOverlay('petShelter', close)
    const show = () => {
      dialog.showModal()
      dialog.focus()
    }
    const timer = shelter.fed_kind ? setTimeout(show, heartBurstMs) : undefined
    if (!shelter.fed_kind) show()
    return () => {
      clearTimeout(timer)
      dialog.close()
      unregister()
    }
  })
</script>

<dialog
  class="hud-dialog"
  bind:this={dialog}
  aria-label={$t('pet.title')}
  oncancel={close}
  onkeydown={(e) => e.stopPropagation()}
  onpointerdown={(e) => e.stopPropagation()}
  onclick={(e) => e.stopPropagation()}
  ondblclick={(e) => e.stopPropagation()}
>
  <header class="panel-header">
    <h2 class="panel-title">{$t('pet.title')}</h2>
    <button class="close-btn" aria-label={$t('pet.close')} onclick={close}
      >×</button
    >
  </header>
  {#if !pet}
    {#if !shelter.fed_kind && !naming}
      <div class="choices">
        {#each PET_KINDS as animal, i (animal)}
          <button
            class="btn animal"
            class:primary={selected === i}
            aria-pressed={selected === i}
            onclick={() => {
              selected = i
              name = ''
            }}
          >
            <img src="/items/objects/pet_{animal}.png" alt="" />
            {$t(`pet.${animal}`)}<br /><span class="heart">♥</span>
            {shelter.affinity[i]}%
          </button>
        {/each}
      </div>
      <p>{$t(`pet.${kind}Story`)}</p>
    {:else}
      <div class="portrait">
        <img src="/items/objects/pet_{kind}.png" alt="" />
        <strong>{$t(`pet.${kind}`)}</strong>
      </div>
    {/if}
    {#if !ready}
      <p class="hint">{$t('pet.hint')}</p>
    {:else if !naming}
      <p>{$t('pet.offer')}</p>
      <p class="hint">{$t('pet.care')}</p>
      <div class="choices">
        <button class="btn large primary" onclick={() => (naming = true)}
          >{$t('pet.adopt')}</button
        >
        <button class="btn large" onclick={close}>{$t('pet.cancel')}</button>
      </div>
    {:else}
      <p>{$t('pet.ready')}</p>
    {/if}
  {:else}
    <div class="portrait">
      <img src="/items/objects/pet_{kind}.png" alt={$t(`pet.${kind}`)} />
      <div>
        <strong>{pet.name}</strong>
        <p class:warning={pet.satiety === 0}>
          {$t(petHungerKey(pet) ?? 'pet.content')}
        </p>
        <p>
          {$t(shelter.boarded ? 'pet.waiting' : 'pet.welcome', {
            name: pet.name,
          })}
        </p>
      </div>
    </div>
    <p class="hint">{$t('pet.care')}</p>
    <button
      class="btn large primary"
      onclick={() => act(shelter.boarded ? 'collect' : 'board')}
      >{$t(shelter.boarded ? 'pet.collect' : 'pet.board')}</button
    >
  {/if}
  {#if pet || naming}
    <form
      onsubmit={(e) => {
        e.preventDefault()
        submittedName = name.trim()
        act((pet ? 'rename ' : 'adopt ' + kind + ' ') + submittedName)
        confirming = false
      }}
    >
      <input
        bind:value={name}
        required
        maxlength="12"
        pattern="[A-Za-z가-힣ㄱ-ㅣぁ-ゖァ-ヺー一-鿿][A-Za-z0-9_가-힣ㄱ-ㅣぁ-ゖァ-ヺー一-鿿]*"
        placeholder={$t('pet.name')}
        aria-label={$t('pet.name')}
      />
      <button
        class="btn large primary"
        disabled={!name.trim() || name.trim() === pet?.name}
        >{$t(pet ? 'pet.rename' : 'pet.adopt')}</button
      >
    </form>
  {/if}
  {#if pet}
    <footer>
      {#if confirming}
        <p class="error">{$t('pet.confirm', { name: pet.name })}</p>
        <div class="choices">
          <button class="btn large" onclick={() => (confirming = false)}
            >{$t('pet.cancel')}</button
          >
          <button
            class="btn large release"
            onclick={() => {
              act('release ' + pet.name)
              confirming = false
              name = ''
            }}>{$t('pet.release')}</button
          >
        </div>
      {:else}
        <button class="btn large release" onclick={() => (confirming = true)}
          >{$t('pet.release')}</button
        >
      {/if}
    </footer>
  {/if}
</dialog>

<style>
  dialog {
    width: 360px;
    max-height: 90dvh;
    overflow: auto;
    overscroll-behavior: contain;
    overflow-wrap: anywhere;
    word-break: keep-all;
  }
  dialog:not([open]) {
    display: none;
  }
  dialog::backdrop {
    background: rgba(6, 10, 14, 0.35);
  }
  form,
  .choices,
  .portrait {
    display: flex;
    gap: 6px;
  }
  .choices button,
  input {
    flex: 1;
    min-width: 0;
  }
  .choices .btn {
    padding: 6px;
    white-space: normal;
  }
  .animal[aria-pressed='true'] {
    background: rgba(240, 192, 64, 0.1);
  }
  .warning {
    color: #ff7369;
  }
  .heart {
    color: #ff8594;
  }
  .animal:hover {
    background: rgba(255, 255, 255, 0.08);
  }
  img {
    display: block;
    width: 64px;
    max-width: 100%;
    height: 64px;
    object-fit: contain;
    margin: auto;
  }
  .portrait {
    justify-content: center;
    align-items: center;
    gap: 10px;
  }
  .portrait img {
    margin: 0;
    flex: none;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.25);
  }
  strong {
    font-size: 14px;
  }
  input {
    padding: 4px 6px;
    border: 1px solid rgba(255, 255, 255, 0.2);
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.35);
    color: inherit;
    font: inherit;
  }
  dialog:focus {
    outline: none;
  }
  :is(input, button):focus-visible {
    outline: 2px solid #f0c040;
    outline-offset: 1px;
  }
  footer {
    display: grid;
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid rgba(255, 255, 255, 0.15);
  }
  footer .btn.release {
    color: #f0a08c;
    border-color: rgba(240, 160, 140, 0.4);
  }
  footer > .release {
    justify-self: end;
  }
</style>

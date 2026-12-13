<script lang="ts">
  import { onMount } from 'svelte'
  import { t } from '../i18n'
  import { PET_KINDS, type ShelterState } from '../network/networkTypes'
  import { networkManager } from '../network/socket'
  import { petShelter } from '../stores/interactionWindows'
  import { mountOverlay } from '../stores/overlayStack'

  let { shelter }: { shelter: ShelterState } = $props()
  let selected = $state(0)
  let name = $state('')
  let submittedName = $state('')
  let confirming = $state(false)
  let dialog: HTMLDialogElement
  const pet = $derived(shelter.pet)
  const kind = $derived(pet?.kind ?? PET_KINDS[selected])
  const ready = $derived(shelter.fed[selected] && shelter.petted[selected])
  const close = () => petShelter.set(null)
  $effect(() => {
    if (submittedName && pet?.name === submittedName) close()
  })
  function act(command: string) {
    networkManager.sendChatMessage('/pet ' + command)
  }
  onMount(() => {
    const unregister = mountOverlay('petShelter', close)
    dialog.showModal()
    return () => {
      dialog.close()
      unregister()
    }
  })
</script>

<dialog
  bind:this={dialog}
  aria-label={$t('pet.title')}
  oncancel={close}
  onkeydown={(e) => e.stopPropagation()}
  onpointerdown={(e) => e.stopPropagation()}
  onclick={(e) => e.stopPropagation()}
  ondblclick={(e) => e.stopPropagation()}
>
  <header>
    <h2>{$t('pet.title')}</h2>
    <button aria-label={$t('pet.close')} onclick={close}>×</button>
  </header>
  {#if !pet}
    <div class="choices">
      {#each PET_KINDS as animal, i (animal)}
        <button
          aria-pressed={selected === i}
          onclick={() => {
            selected = i
            name = ''
          }}
        >
          <img src="/items/objects/pet_{animal}.png" alt="" />
          {$t(`pet.${animal}`)}
        </button>
      {/each}
    </div>
    <p>{$t(`pet.${kind}Story`)}</p>
    <div class="choices">
      <button
        disabled={shelter.fed[selected]}
        onclick={() => act('feed ' + kind)}
        >{shelter.fed[selected] ? '✓ ' : ''}{$t('pet.feed')}</button
      >
      <button
        disabled={shelter.petted[selected]}
        onclick={() => act('pet ' + kind)}
        >{shelter.petted[selected] ? '✓ ' : ''}{$t('pet.pat')}</button
      >
    </div>
    <p>{ready ? $t('pet.ready') : $t('pet.hint')}</p>
  {:else}
    <div class="portrait">
      <img src="/items/objects/pet_{kind}.png" alt={$t(`pet.${kind}`)} /><strong
        >{pet.name}</strong
      >
    </div>
    <p>
      {$t(shelter.boarded ? 'pet.waiting' : 'pet.welcome', { name: pet.name })}
    </p>
    <button
      class="main"
      onclick={() => act(shelter.boarded ? 'collect' : 'board')}
      >{$t(shelter.boarded ? 'pet.collect' : 'pet.board')}</button
    >
  {/if}
  {#if pet || ready}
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
      <button disabled={!name.trim() || name.trim() === pet?.name}
        >{$t(pet ? 'pet.rename' : 'pet.adopt')}</button
      >
    </form>
  {/if}
  {#if pet}
    {#if confirming}
      <p>{$t('pet.confirm', { name: pet.name })}</p>
      <div class="choices">
        <button onclick={() => (confirming = false)}>{$t('pet.cancel')}</button>
        <button
          class="release"
          onclick={() => {
            act('release ' + pet.name)
            confirming = false
            name = ''
          }}>{$t('pet.release')}</button
        >
      </div>
    {:else}
      <button class="release" onclick={() => (confirming = true)}
        >{$t('pet.release')}</button
      >
    {/if}
  {/if}
</dialog>

<style>
  dialog {
    box-sizing: border-box;
    width: min(420px, 94vw);
    max-height: 90dvh;
    overflow: auto;
    border: 1px solid #ae8852;
    border-radius: 12px;
    padding: 20px;
    background: linear-gradient(145deg, #302820, #1b1816);
    color: #f2e8d4;
    box-shadow: 0 15px 60px #0009;
    pointer-events: auto;
  }
  dialog::backdrop {
    background: #09070469;
  }
  header,
  form,
  .choices,
  .portrait {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
  }
  header {
    justify-content: space-between;
  }
  h2,
  strong {
    font-size: 1.2rem;
    color: #ffe0a3;
    margin: 0;
  }
  p {
    line-height: 1.6;
    font-size: 0.94rem;
  }
  img {
    display: block;
    height: 84px;
    max-width: 100%;
    object-fit: contain;
    margin: auto;
  }
  .portrait {
    justify-content: center;
  }
  .portrait img {
    margin: 0;
  }
  button,
  input {
    font: inherit;
    padding: 9px;
    border-radius: 6px;
    border: 1px solid #856b47;
    background: #483924;
    color: inherit;
    cursor: pointer;
  }
  input {
    background: #15110e;
    min-width: 0;
    cursor: text;
  }
  button:hover:not(:disabled),
  button[aria-pressed='true'] {
    border-color: #ffd694;
    background: #71532f;
  }
  button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .choices button,
  input {
    flex: 1;
  }
  .main {
    width: 100%;
    margin-bottom: 16px;
  }
  .release {
    background: transparent;
    color: #eaa997;
    border-color: transparent;
  }
  header button {
    background: none;
    border: 0;
    font-size: 1.4rem;
    padding: 0 6px;
  }
</style>

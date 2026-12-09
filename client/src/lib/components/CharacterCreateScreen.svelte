<script lang="ts">
  import { untrack } from 'svelte'
  import {
    FACE_OPTIONS,
    FEMALE_FACE_OPTIONS,
    FEMALE_HAIR_OPTIONS,
  } from '../utils/characterAppearanceThumbnails'
  import {
    DEFAULT_HAIR_COLOR,
    FEMALE_HAIR_COLORS,
    femaleHairFor,
  } from '../utils/appearanceColors'
  import AppearanceFields from './AppearanceFields.svelte'
  import type {
    AccountCharacter,
    CharacterClass,
    CharacterAppearance,
    CharacterRollResult,
    Gender,
    RollCharacterStatsResult,
  } from '../network/socket'
  import { t } from '../i18n'
  import {
    getAvailableGenders,
    getCharacterModelPath,
    isModularModel,
  } from '../utils/modelPaths'

  const MAX_CHARACTER_SLOTS = 3
  const CHARACTER_CLASSES = [
    'knight',
    'barbarian',
    'rogue',
    'caveman',
    'valkyrie',
    'ranger',
    'priest',
    'bard',
  ] as const satisfies readonly CharacterClass[]

  interface Props {
    accountName: string
    characters: AccountCharacter[]
    isAuthenticated?: boolean
    selectedClass: CharacterClass
    selectedGender: Gender
    appearance: CharacterAppearance
    onAppearanceChange: (appearance: CharacterAppearance) => void
    facePreview?: boolean
    onFacePreviewChange?: (zoomed: boolean) => void
    onClassChange: (cls: CharacterClass) => void
    onGenderChange: (gender: Gender) => void
    onRollCharacterStats: (
      cls: CharacterClass,
      gender: Gender
    ) => Promise<RollCharacterStatsResult>
    onCreateCharacter: (
      characterName: string,
      characterClass: CharacterClass,
      gender: Gender,
      appearance: CharacterAppearance
    ) => Promise<{
      ok: boolean
      message?: string
      character?: AccountCharacter
    }>
    onCharacterCreated: (characterId: number) => void
    onCancel: () => void
  }

  let {
    accountName,
    characters,
    isAuthenticated = true,
    selectedClass,
    selectedGender,
    appearance,
    onAppearanceChange,
    facePreview = false,
    onFacePreviewChange,
    onClassChange,
    onGenderChange,
    onRollCharacterStats,
    onCreateCharacter,
    onCharacterCreated,
    onCancel,
  }: Props = $props()

  let availableGenders = $derived(getAvailableGenders(selectedClass))
  let canCustomize = $derived(
    isModularModel(getCharacterModelPath(selectedClass, selectedGender))
  )
  let createCharacterName = $state('')
  let rolledStats = $state<CharacterRollResult | null>(null)
  let isCreating = $state(false)
  let isRolling = $state(false)
  let errorMessage = $state('')
  let wasDisconnected = false
  let hadRolledBeforeDisconnect = false

  $effect(() => {
    const authenticated = isAuthenticated
    untrack(() => {
      if (!authenticated) {
        wasDisconnected = true
        if (rolledStats !== null) {
          rolledStats = null
          hadRolledBeforeDisconnect = true
        }
        errorMessage = $t('characterCreate.reconnecting')
        return
      }
      if (!wasDisconnected) return
      wasDisconnected = false
      if (hadRolledBeforeDisconnect) {
        hadRolledBeforeDisconnect = false
        errorMessage = $t('characterCreate.rerollAfterReconnect')
      } else {
        errorMessage = ''
      }
    })
  })

  function isBusy() {
    return isCreating || isRolling
  }

  function atSlotLimit() {
    return characters.length >= MAX_CHARACTER_SLOTS
  }

  // Hair styles differ by gender; untouched female hair follows the class default.
  function fitAppearance(
    cls: CharacterClass,
    gender: Gender,
    previous = selectedClass
  ) {
    const female = FEMALE_HAIR_OPTIONS.some(
      (option) => option.value === appearance.hair
    )
    const previousHair = femaleHairFor(previous)
    const untouched =
      appearance.hair === previousHair &&
      appearance.hair_color === FEMALE_HAIR_COLORS[previousHair]
    const options = gender === 'female' ? FEMALE_FACE_OPTIONS : FACE_OPTIONS
    const face = options.some((option) => option.value === appearance.face)
      ? appearance.face
      : 'default'
    if (gender === 'female' && (!female || untouched)) {
      const hair = femaleHairFor(cls)
      onAppearanceChange({
        ...appearance,
        face,
        hair,
        hair_color: FEMALE_HAIR_COLORS[hair],
      })
    } else if (gender === 'male' && female) {
      onAppearanceChange({
        ...appearance,
        face,
        hair: 'crop',
        hair_color: DEFAULT_HAIR_COLOR,
      })
    } else if (face !== appearance.face) {
      onAppearanceChange({ ...appearance, face })
    }
  }

  function selectClass(cls: CharacterClass) {
    const previous = selectedClass
    onClassChange(cls)
    const genders = getAvailableGenders(cls)
    const gender = genders.includes(selectedGender)
      ? selectedGender
      : genders[0]
    if (gender !== selectedGender) onGenderChange(gender)
    fitAppearance(cls, gender, previous)
    rolledStats = null
  }

  function selectGender(g: Gender) {
    onGenderChange(g)
    fitAppearance(selectedClass, g)
    rolledStats = null
  }

  async function handleRoll() {
    if (isBusy() || !isAuthenticated) return
    if (atSlotLimit()) {
      errorMessage = $t('characterCreate.slotLimit', {
        max: MAX_CHARACTER_SLOTS,
      })
      return
    }

    isRolling = true
    errorMessage = ''
    const result = await onRollCharacterStats(selectedClass, selectedGender)
    isRolling = false

    if (!result.ok) {
      errorMessage = isAuthenticated
        ? result.message
        : $t('characterCreate.reconnecting')
      return
    }

    if (!isAuthenticated) {
      hadRolledBeforeDisconnect = true
      errorMessage = $t('characterCreate.reconnecting')
      return
    }

    rolledStats = { attributes: result.attributes, maxHp: result.maxHp }
  }

  async function submitCreateCharacter(event: Event) {
    event.preventDefault()
    if (isBusy() || !isAuthenticated) return

    if (atSlotLimit()) {
      errorMessage = $t('characterCreate.slotLimit', {
        max: MAX_CHARACTER_SLOTS,
      })
      return
    }

    const characterName = createCharacterName.trim()
    if (!characterName) {
      errorMessage = $t('characterCreate.nameRequired')
      return
    }
    if (!rolledStats) {
      errorMessage = $t('characterCreate.rollRequired')
      return
    }

    isCreating = true
    errorMessage = ''
    const result = await onCreateCharacter(
      characterName,
      selectedClass,
      selectedGender,
      canCustomize ? appearance : { face: 'default', hair: 'crop' }
    )
    isCreating = false

    if (!result.ok) {
      if (result.message === 'Roll attributes first') {
        rolledStats = null
        errorMessage = $t('characterCreate.rerollAfterReconnect')
        return
      }
      errorMessage = isAuthenticated
        ? (result.message ?? $t('characterCreate.createFailed'))
        : $t('characterCreate.reconnecting')
      return
    }

    if (!result.character) {
      errorMessage = $t('characterCreate.missingCharacterData')
      return
    }

    createCharacterName = ''
    rolledStats = null
    onCharacterCreated(result.character.id)
  }
</script>

<div class="character-create-overlay">
  <div class="top-bar">
    <h1 class="title">{$t('characterCreate.title')}</h1>
    <p class="account-name">{$t('characterSelect.account')}: {accountName}</p>
  </div>

  <form class="create-form" onsubmit={submitCreateCharacter}>
    <div class="class-column">
      <span class="field-label">{$t('characterCreate.class')}</span>
      {#each CHARACTER_CLASSES as cls (cls)}
        <button
          type="button"
          class="class-btn"
          class:class-selected={selectedClass === cls}
          disabled={isBusy()}
          onclick={() => selectClass(cls)}
        >
          {$t(
            cls === 'caveman' && selectedGender === 'female'
              ? 'class.cavewoman'
              : `class.${cls}`
          )}
        </button>
      {/each}
    </div>

    {#if canCustomize}
      <section class="appearance-panel" aria-labelledby="appearance-title">
        <h2 id="appearance-title" class="appearance-title">
          {$t('characterCreate.appearance')}
        </h2>
        <AppearanceFields
          gender={selectedGender}
          {appearance}
          disabled={isBusy()}
          onChange={onAppearanceChange}
          onEyeColorPicked={() => onFacePreviewChange?.(true)}
        />
        <button
          type="button"
          class="secondary face-preview-btn"
          aria-pressed={facePreview}
          onclick={() => onFacePreviewChange?.(!facePreview)}
        >
          {$t(
            facePreview
              ? 'characterCreate.fullBody'
              : 'characterCreate.zoomFace'
          )}
        </button>
      </section>
    {/if}

    <div class="bottom-bar">
      {#if errorMessage}
        <div class="error-message">{errorMessage}</div>
      {/if}

      <div class="bottom-row">
        <div class="gender-field">
          <span class="field-label">{$t('characterCreate.gender')}</span>
          <div class="gender-buttons">
            <button
              type="button"
              class="class-btn"
              class:class-selected={selectedGender === 'male'}
              disabled={isBusy() || !availableGenders.includes('male')}
              onclick={() => selectGender('male')}
            >
              {$t('characterCreate.male')}
            </button>
            <button
              type="button"
              class="class-btn"
              class:class-selected={selectedGender === 'female'}
              disabled={isBusy() || !availableGenders.includes('female')}
              onclick={() => selectGender('female')}
            >
              {$t('characterCreate.female')}
            </button>
          </div>
        </div>

        <label class="name-field" for="characterName">
          <span class="field-label">{$t('characterCreate.name')}</span>
          <input
            id="characterName"
            type="text"
            bind:value={createCharacterName}
            maxlength={24}
            placeholder={$t('characterCreate.namePlaceholder')}
            disabled={isBusy()}
          />
        </label>

        <div
          class="rolled-attributes"
          role="button"
          tabindex="0"
          onclick={handleRoll}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') handleRoll()
          }}
        >
          {#if rolledStats}
            <div class="attr">
              {$t('stat.str')}
              {rolledStats.attributes.str}
            </div>
            <div class="attr">
              {$t('stat.dex')}
              {rolledStats.attributes.dex}
            </div>
            <div class="attr">
              {$t('stat.con')}
              {rolledStats.attributes.con}
            </div>
            <div class="attr">
              {$t('stat.int')}
              {rolledStats.attributes.int}
            </div>
            <div class="attr">
              {$t('stat.wis')}
              {rolledStats.attributes.wis}
            </div>
            <div class="attr">
              {$t('stat.cha')}
              {rolledStats.attributes.cha}
            </div>
            <div class="attr">{$t('stat.hp')} {rolledStats.maxHp}</div>
          {:else}
            <div class="roll-hint">
              {$t('characterCreate.rollHint')}
            </div>
          {/if}
        </div>

        <div class="create-actions">
          <button
            type="button"
            class="secondary"
            disabled={isBusy() || !isAuthenticated}
            onclick={handleRoll}
          >
            {isRolling
              ? $t('characterCreate.rolling')
              : $t('characterCreate.roll')}
          </button>
          <button
            type="submit"
            class="primary"
            disabled={isBusy() ||
              !isAuthenticated ||
              !rolledStats ||
              atSlotLimit()}
          >
            {isCreating
              ? $t('characterCreate.creating')
              : $t('characterCreate.create')}
          </button>
          <button
            type="button"
            class="secondary"
            disabled={isBusy()}
            onclick={onCancel}
          >
            {$t('common.cancel')}
          </button>
        </div>
      </div>
    </div>
  </form>
</div>

<style>
  .character-create-overlay {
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
    color: #edf2f7;
    pointer-events: none;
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

  .create-form {
    position: fixed;
    left: 16px;
    bottom: max(16px, calc(env(safe-area-inset-bottom) + 10px));
    max-width: calc(100vw - 72px);
    max-height: calc(100dvh - 92px);
    display: flex;
    align-items: flex-end;
    gap: 10px;
    pointer-events: auto;
  }

  .field-label {
    font-size: 13px;
    color: #b8c6d9;
  }

  .class-column {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 120px;
  }

  .bottom-bar {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .bottom-row {
    display: flex;
    align-items: end;
    gap: 10px;
  }

  .appearance-panel {
    position: fixed;
    top: 50%;
    right: max(16px, calc(env(safe-area-inset-right) + 10px));
    max-height: calc(100dvh - 104px - env(safe-area-inset-top));
    box-sizing: border-box;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 10px;
    border: 1px solid #45556b;
    border-radius: 8px;
    background: rgba(16, 24, 35, 0.9);
    transform: translateY(-50%);
  }

  .appearance-title {
    margin: 0;
    font-size: 16px;
    color: #edf2f7;
  }

  .face-preview-btn {
    border-radius: 7px;
    padding: 7px 10px;
    font-size: 13px;
    cursor: pointer;
  }

  .gender-field {
    display: grid;
    gap: 6px;
    min-width: 160px;
  }

  .gender-buttons {
    display: flex;
    gap: 6px;
  }

  .gender-buttons .class-btn {
    height: 34px;
    padding: 6px 12px;
  }

  .class-btn {
    flex: 1;
    border: 1px solid #526276;
    border-radius: 7px;
    padding: 10px 12px;
    background: #111923;
    color: #9fb0c6;
    font-size: 14px;
    cursor: pointer;
    transition:
      background 120ms ease,
      color 120ms ease,
      border-color 120ms ease;
  }

  .class-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .class-btn.class-selected {
    border-color: #2c7be5;
    background: #162a44;
    color: #edf2f7;
    font-weight: 600;
  }

  .name-field {
    flex: 1;
    display: grid;
    gap: 6px;
  }

  .name-field input {
    border: 1px solid #526276;
    border-radius: 7px;
    height: 34px;
    padding: 6px 12px;
    background: #111923;
    color: #f7fafc;
    font-size: 14px;
    box-sizing: border-box;
  }

  .rolled-attributes {
    width: 220px;
    border: 1px solid #45556b;
    border-radius: 8px;
    background: rgba(16, 24, 35, 0.9);
    padding: 10px;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
    height: 90px;
    align-items: center;
    cursor: pointer;
  }

  .attr {
    font-size: 13px;
    font-weight: 600;
    color: #e4ecf5;
    text-align: center;
  }

  .roll-hint {
    grid-column: 1 / -1;
    font-size: 12px;
    color: #9fb0c6;
    text-align: center;
  }

  .create-actions {
    display: flex;
    align-items: end;
    gap: 10px;
    margin-left: auto;
  }

  .create-actions button {
    flex: 1 0 auto;
    border-radius: 7px;
    height: 34px;
    padding: 6px 12px;
    font-size: 14px;
    line-height: 1.2;
    white-space: nowrap;
    cursor: pointer;
  }

  .create-actions button:disabled {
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

  .error-message {
    border: 1px solid #f28b8b;
    border-radius: 7px;
    padding: 10px 12px;
    background: rgba(175, 45, 45, 0.2);
    color: #ffd2d2;
    font-size: 13px;
    text-align: center;
  }

  @media (max-width: 1100px) {
    .bottom-row {
      flex-direction: column;
    }

    .create-actions {
      margin-left: 0;
    }
  }

  @media (max-width: 600px), (max-height: 700px) {
    .appearance-panel {
      right: max(10px, calc(env(safe-area-inset-right) + 8px));
    }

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

    .create-form {
      left: 10px;
      bottom: max(10px, calc(env(safe-area-inset-bottom) + 8px));
      max-width: calc(100vw - 62px);
      max-height: calc(100dvh - 68px);
      gap: 8px;
    }

    .field-label {
      font-size: 12px;
    }

    .class-column {
      gap: 4px;
      min-width: 104px;
    }

    .class-btn {
      padding: 7px 9px;
      font-size: 13px;
      line-height: 1.15;
    }

    .bottom-bar {
      gap: 8px;
    }

    .bottom-row {
      gap: 8px;
    }

    .gender-field {
      gap: 4px;
      min-width: 134px;
    }

    .gender-buttons {
      gap: 5px;
    }

    .gender-buttons .class-btn,
    .name-field input,
    .create-actions button {
      height: 30px;
    }

    .name-field {
      gap: 4px;
    }

    .name-field input {
      padding: 5px 9px;
      font-size: 13px;
    }

    .rolled-attributes {
      width: 180px;
      height: 72px;
      padding: 8px;
      gap: 4px;
    }

    .attr {
      font-size: 12px;
    }

    .roll-hint {
      font-size: 11px;
    }

    .create-actions {
      gap: 6px;
    }

    .create-actions button {
      padding: 5px 9px;
      font-size: 13px;
    }
  }

  @media (max-height: 560px) {
    .top-bar {
      padding-top: max(8px, env(safe-area-inset-top));
    }

    .title {
      font-size: 18px;
    }

    .account-name {
      display: none;
    }

    .class-column {
      gap: 3px;
    }

    .class-btn {
      padding-top: 6px;
      padding-bottom: 6px;
    }
  }

  @media (max-width: 600px) {
    .appearance-panel {
      max-height: max(96px, calc(100dvh - 520px));
    }
  }
</style>

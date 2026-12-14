<script lang="ts">
  import { t, languagePreference, languages } from '../i18n'
  import type { Writable } from 'svelte/store'
  import {
    bgmVolume,
    bgmMuted,
    battleMusicEnabled,
  } from '../managers/bgmManager'
  import { sfxVolume, sfxMuted } from '../managers/sfxManager'
  import {
    graphicsQuality,
    reloadNeeded,
    setQualityManual,
    type QualityLevel,
  } from '../stores/graphicsSettings'
  import VolumeControl from './VolumeControl.svelte'
  import { minimapEnabled } from '../stores/minimapStore'
  import { alwaysRun, keyboardMovementMode } from '../stores/movementSettings'
  import {
    DEFAULT_PICKUP_KEY,
    isPickupKeyCode,
    pickupKeyCode,
    pickupKeyLabel,
  } from '../stores/pickupSettings'
  import {
    characterNameplatesVisible,
    conflictsWithUnmodifiedKey,
    DEFAULT_NAMEPLATE_SHORTCUT,
    isModifierKeyCode,
    nameplateShortcut,
    nameplateShortcutLabel,
    shortcutFromEvent,
  } from '../stores/nameplateSettings'
  import { lightningEnabled } from '../stores/effectSettings'
  import ToggleSwitch from './ToggleSwitch.svelte'
  import { friendOnlineNoticeEnabled } from '../stores/friendStore'
  import { mountOverlay } from '../stores/overlayStack'
  import { resetPanelLayout } from '../stores/panelLayout'

  interface Props {
    onClose: () => void
  }

  let { onClose }: Props = $props()

  $effect(() => mountOverlay('settings', onClose))

  const qualityOptions: QualityLevel[] = ['high', 'medium', 'low']

  type ShortcutId = 'pickup' | 'nameplate'
  type CaptureResult = 'ignore' | 'error' | 'applied'
  interface ShortcutRowConfig {
    key: ShortcutId
    id: string
    label: string
    displayValue: string
    isDefault: boolean
    hint: string
    errorText: string
    onCapture: (event: KeyboardEvent) => CaptureResult
    onReset: () => void
  }

  let editingShortcut = $state<ShortcutId | null>(null)
  let errorShortcut = $state<ShortcutId | null>(null)

  function handleShortcutKeydown(
    key: ShortcutId,
    event: KeyboardEvent,
    onCapture: (event: KeyboardEvent) => CaptureResult
  ) {
    if (event.key === 'Tab') return
    event.preventDefault()
    event.stopPropagation()
    const input = event.currentTarget as HTMLInputElement
    if (event.key === 'Escape') {
      input.blur()
      return
    }
    if (event.repeat) return
    const result = onCapture(event)
    if (result === 'ignore') return
    if (result === 'error') {
      errorShortcut = key
      return
    }
    errorShortcut = null
    input.blur()
  }

  function capturePickupKey(event: KeyboardEvent): CaptureResult {
    if (
      event.ctrlKey ||
      event.altKey ||
      event.metaKey ||
      event.shiftKey ||
      !isPickupKeyCode(event.code) ||
      conflictsWithUnmodifiedKey($nameplateShortcut, event.code)
    ) {
      return 'error'
    }
    pickupKeyCode.set(event.code)
    return 'applied'
  }

  function captureNameplateKey(event: KeyboardEvent): CaptureResult {
    if (isModifierKeyCode(event.code)) return 'ignore'
    const shortcut = shortcutFromEvent(event)
    if (!shortcut || conflictsWithUnmodifiedKey(shortcut, $pickupKeyCode)) {
      return 'error'
    }
    nameplateShortcut.set(shortcut)
    return 'applied'
  }

  function resetPickupKey() {
    if (conflictsWithUnmodifiedKey($nameplateShortcut, DEFAULT_PICKUP_KEY)) {
      errorShortcut = 'pickup'
      return
    }
    errorShortcut = null
    pickupKeyCode.set(DEFAULT_PICKUP_KEY)
  }

  function resetNameplateKey() {
    errorShortcut = null
    nameplateShortcut.set(DEFAULT_NAMEPLATE_SHORTCUT)
  }
</script>

{#snippet toggleRow(
  label: string,
  checked: Writable<boolean>,
  hint?: string,
  hintId?: string
)}
  <div class="setting-row" class:has-hint={!!hint}>
    <span class="setting-label">{label}</span>
    <ToggleSwitch {checked} {label} describedBy={hint ? hintId : undefined} />
    {#if hint}
      <span class="setting-tooltip" id={hintId} role="tooltip">{hint}</span>
    {/if}
  </div>
{/snippet}

{#snippet shortcutRow(row: ShortcutRowConfig)}
  {@const hintId = `${row.id}-hint`}
  {@const hasError = errorShortcut === row.key}
  <div class="setting-row has-hint" class:has-error={hasError}>
    <label class="setting-label" for={row.id}>{row.label}</label>
    <div class="shortcut-controls">
      <input
        id={row.id}
        class="shortcut-input"
        type="text"
        readonly
        aria-describedby={hintId}
        value={editingShortcut === row.key
          ? $t('settings.pickupPressKey')
          : row.displayValue}
        onfocus={() => {
          editingShortcut = row.key
          errorShortcut = null
        }}
        onblur={() => {
          if (editingShortcut === row.key) editingShortcut = null
          if (errorShortcut === row.key) errorShortcut = null
        }}
        onkeydown={(event) =>
          handleShortcutKeydown(row.key, event, row.onCapture)}
      />
      <button class="action-btn" disabled={row.isDefault} onclick={row.onReset}
        >{$t('common.reset')}</button
      >
    </div>
    <span class="setting-tooltip" id={hintId} role="tooltip">{row.hint}</span>
  </div>
  {#if hasError}
    <p class="shortcut-error" role="alert">{row.errorText}</p>
  {/if}
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="overlay" onclick={onClose}>
  <div class="panel" onclick={(e) => e.stopPropagation()}>
    <div class="header">
      <h2>{$t('settings.title')}</h2>
      <button
        class="close-btn"
        aria-label={$t('common.close')}
        onclick={onClose}>&times;</button
      >
    </div>

    <div class="setting-row">
      <label class="setting-label" for="game-language"
        >{$t('settings.language')}</label
      >
      <select id="game-language" bind:value={$languagePreference}>
        <option value="auto">{$t('settings.languageAuto')}</option>
        {#each languages as language (language.value)}
          <option value={language.value}>{language.label}</option>
        {/each}
      </select>
    </div>
    {@render toggleRow($t('settings.minimap'), minimapEnabled)}
    {@render toggleRow(
      $t('settings.characterNameplates'),
      characterNameplatesVisible,
      $t('settings.characterNameplatesHint'),
      'settings-nameplates-hint'
    )}
    {@render toggleRow(
      $t('settings.alwaysRun'),
      alwaysRun,
      $alwaysRun ? $t('settings.shiftWalk') : $t('settings.shiftRun'),
      'settings-run-hint'
    )}
    <div class="setting-row has-hint">
      <span class="setting-label">{$t('settings.movement')}</span>
      <div
        class="quality-row"
        role="group"
        aria-label={$t('settings.movementMode')}
      >
        <button
          class="quality-btn"
          class:active={$keyboardMovementMode === 'world'}
          aria-pressed={$keyboardMovementMode === 'world'}
          aria-describedby="settings-movement-hint"
          onclick={() => keyboardMovementMode.set('world')}
          >{$t('settings.fixed')}</button
        >
        <button
          class="quality-btn"
          class:active={$keyboardMovementMode === 'character'}
          aria-pressed={$keyboardMovementMode === 'character'}
          aria-describedby="settings-movement-hint"
          onclick={() => keyboardMovementMode.set('character')}
          >{$t('settings.relative')}</button
        >
      </div>
      <span class="setting-tooltip" id="settings-movement-hint" role="tooltip">
        {$t('settings.movementKeys')}<br />
        {$keyboardMovementMode === 'world'
          ? $t('settings.worldHint')
          : $t('settings.relativeHint')}
      </span>
    </div>
    {@render toggleRow($t('settings.friendNotice'), friendOnlineNoticeEnabled)}
    {@render toggleRow(
      $t('settings.lightning'),
      lightningEnabled,
      $t('settings.lightningHint'),
      'settings-lightning-hint'
    )}

    <div class="setting-row">
      <span class="setting-label">{$t('settings.graphics')}</span>
      <div class="quality-row">
        {#each qualityOptions as opt (opt)}
          <button
            class="quality-btn"
            class:active={$graphicsQuality === opt}
            onclick={() => setQualityManual(opt)}
          >
            {$t(`settings.${opt}`)}
          </button>
        {/each}
      </div>
    </div>
    {#if $reloadNeeded}
      <div class="reload-notice">
        <span>{$t('settings.restartHint')}</span>
        <button class="action-btn" onclick={() => location.reload()}
          >{$t('settings.restart')}</button
        >
      </div>
    {/if}

    <div class="setting-row has-hint">
      <span class="setting-label">{$t('settings.layout')}</span>
      <button
        class="action-btn"
        aria-describedby="settings-layout-hint"
        onclick={resetPanelLayout}>{$t('common.reset')}</button
      >
      <span class="setting-tooltip" id="settings-layout-hint" role="tooltip"
        >{$t('settings.layoutHint')}</span
      >
    </div>

    <div class="divider"></div>
    <h3 class="section-title">{$t('settings.shortcuts')}</h3>

    {@render shortcutRow({
      key: 'pickup',
      id: 'pickup-key',
      label: $t('settings.pickupNearby'),
      displayValue: pickupKeyLabel($pickupKeyCode),
      isDefault: $pickupKeyCode === DEFAULT_PICKUP_KEY,
      hint: $t('settings.pickupChangeHint'),
      errorText: $t('settings.pickupKeyUnavailable'),
      onCapture: capturePickupKey,
      onReset: resetPickupKey,
    })}
    {@render shortcutRow({
      key: 'nameplate',
      id: 'nameplate-key',
      label: $t('settings.nameplateShortcut'),
      displayValue: nameplateShortcutLabel($nameplateShortcut),
      isDefault: $nameplateShortcut === DEFAULT_NAMEPLATE_SHORTCUT,
      hint: $t('settings.nameplateShortcutHint'),
      errorText: $t('settings.nameplateShortcutUnavailable'),
      onCapture: captureNameplateKey,
      onReset: resetNameplateKey,
    })}

    <div class="divider"></div>

    <div class="volume-row">
      <VolumeControl
        id="bgm-volume"
        label={$t('settings.bgm')}
        volume={bgmVolume}
        muted={bgmMuted}
        shortcut="Ctrl+M"
      />
    </div>
    {@render toggleRow(
      $t('settings.battleMusic'),
      battleMusicEnabled,
      $t('settings.battleMusicHint'),
      'settings-battle-music-hint'
    )}

    <div class="volume-row sfx-row">
      <VolumeControl
        id="sfx-volume"
        label={$t('settings.sfx')}
        volume={sfxVolume}
        muted={sfxMuted}
      />
    </div>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 10000;
    background: rgba(0, 0, 0, 0.5);
    display: flex;
    justify-content: center;
    align-items: center;
  }

  .panel {
    background: #1a202c;
    border: 1px solid #4a5568;
    border-radius: 10px;
    padding: 24px;
    width: min(420px, calc(100vw - 32px));
    box-sizing: border-box;
    max-height: calc(100dvh - 32px);
    overflow-y: auto;
    box-shadow: 0 8px 32px rgba(0, 0, 0, 0.6);
  }

  .header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 20px;
  }

  h2 {
    margin: 0;
    color: #edf2f7;
    font-size: 18px;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  }

  .close-btn {
    background: none;
    border: none;
    color: #a0aec0;
    font-size: 24px;
    cursor: pointer;
    padding: 0 4px;
    line-height: 1;
  }

  .close-btn:hover {
    color: #fff;
  }

  .setting-row {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 30px;
  }

  .setting-row + .setting-row,
  .reload-notice + .setting-row,
  .shortcut-error + .setting-row,
  .volume-row + .setting-row {
    margin-top: 12px;
  }

  .section-title {
    margin: 0 0 12px;
    color: #cbd5e0;
    font-size: 13px;
    font-weight: 600;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  }

  .volume-row {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .shortcut-controls {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .shortcut-input {
    width: 112px;
    min-width: 0;
    box-sizing: border-box;
    padding: 5px 6px;
    background: #2d3748;
    color: #edf2f7;
    border: 1px solid #4a5568;
    border-radius: 4px;
    font-size: 12px;
    text-align: center;
    cursor: pointer;
  }

  .shortcut-input:focus {
    outline: 2px solid #bee3f8;
    outline-offset: 1px;
  }

  .shortcut-error {
    margin: 6px 0 0;
    font-size: 12px;
    color: #f6ad55;
  }

  .shortcut-controls .action-btn:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .sfx-row {
    margin-top: 16px;
  }

  .divider {
    height: 1px;
    background: #2d3748;
    margin: 16px 0;
  }

  .setting-label {
    color: #a0aec0;
    font-size: 13px;
    font-weight: 500;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  }

  .has-hint .setting-label {
    cursor: help;
    text-decoration: underline dotted #718096;
    text-underline-offset: 4px;
  }

  .setting-tooltip {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    z-index: 1;
    padding: 8px 10px;
    border: 1px solid #4a5568;
    border-radius: 6px;
    background: #111827;
    color: #edf2f7;
    font:
      12px/1.5 'Noto Sans KR',
      sans-serif;
    overflow-wrap: anywhere;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.35);
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
  }

  .has-hint:not(.has-error):hover .setting-tooltip,
  .has-hint:not(.has-error):focus-within .setting-tooltip {
    opacity: 1;
    visibility: visible;
  }

  .quality-row {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
    gap: 0;
    border-radius: 6px;
    overflow: hidden;
    border: 1px solid #4a5568;
  }

  select {
    min-width: 0;
    max-width: 65%;
    padding: 6px;
    background: #2d3748;
    color: #edf2f7;
    border: 1px solid #4a5568;
    border-radius: 4px;
    font: inherit;
    font-family: 'Noto Sans KR', sans-serif;
    font-size: 13px;
  }

  .quality-btn {
    padding: 5px 12px;
    background: #2d3748;
    color: #a0aec0;
    border: none;
    border-radius: 0;
    font-size: 13px;
    font-weight: 500;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
    cursor: pointer;
    transition:
      background 150ms ease,
      color 150ms ease;
  }

  .quality-btn:not(:last-child) {
    border-right: 1px solid #4a5568;
  }

  .quality-btn:focus:not(:focus-visible) {
    outline: none;
  }

  .quality-btn:focus-visible {
    outline: 2px solid #bee3f8;
    outline-offset: -2px;
  }

  .quality-btn:hover {
    background: #374151;
    color: #edf2f7;
  }

  .quality-btn.active {
    background: #4299e1;
    color: #fff;
  }

  .reload-notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 4px;
    padding: 6px 10px;
    background: #2d3748;
    border: 1px solid #4a5568;
    border-radius: 6px;
    font-size: 12px;
    color: #ecc94b;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
  }

  .action-btn {
    background: #4a5568;
    color: #edf2f7;
    border: none;
    border-radius: 4px;
    padding: 3px 10px;
    font-size: 12px;
    font-family:
      -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
    cursor: pointer;
    transition: background 150ms ease;
    flex-shrink: 0;
  }

  .action-btn:hover {
    background: #718096;
  }
</style>

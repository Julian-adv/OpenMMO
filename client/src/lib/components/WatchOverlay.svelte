<script lang="ts">
  import { onMount } from 'svelte'
  import { t } from '../i18n'
  import { networkManager } from '../network/socket'
  import { gameStore } from '../stores/gameStore'
  import { closeTopOverlay } from '../stores/overlayStack'
  import { isGameKey, togglePanelHotkey } from '../utils/panelHotkeys'
  import {
    dispatchWatchCanvasClick,
    watchMarker,
    watchWaiting,
  } from '../stores/watchStore'
  import { cameraYaw } from '../utils/camera-view'

  const CAMERA_SYNC_MS = 1000

  const POINTER = [
    'pointerdown',
    'mousedown',
    'click',
    'dblclick',
    'contextmenu',
  ]

  // The socket already refuses to send for the player. This keeps the scene
  // from acting out clicks and game hotkeys locally; panel clicks, the
  // panel hotkeys, Escape and the browser's own keys still work.
  function swallowPointer(event: Event) {
    if (!(event.target instanceof HTMLCanvasElement)) return
    if (
      event.type === 'pointerdown' &&
      event instanceof PointerEvent &&
      event.button === 1
    ) {
      return
    }
    event.stopPropagation()
    event.preventDefault()
    if (
      event.type === 'pointerdown' &&
      event instanceof PointerEvent &&
      event.button === 0 &&
      !$watchWaiting
    ) {
      dispatchWatchCanvasClick(event)
    }
  }

  function swallowKey(event: KeyboardEvent) {
    event.stopPropagation()
    if (togglePanelHotkey(event)) return
    if (
      event.key === 'Escape' &&
      isGameKey(event) &&
      closeTopOverlay() === 'closed'
    )
      event.preventDefault()
  }

  onMount(() => {
    let waiting = false
    let currentYaw = 0
    let lastSentYaw: number | null = null
    let lastSentAt = -Infinity
    let trailingTimer: ReturnType<typeof setTimeout> | null = null

    const clearTrailing = () => {
      if (trailingTimer !== null) {
        clearTimeout(trailingTimer)
        trailingTimer = null
      }
    }

    const syncCameraYaw = (yaw: number) => {
      if (waiting || !Number.isFinite(yaw)) return
      if (
        lastSentYaw !== null &&
        Math.abs(
          Math.atan2(Math.sin(yaw - lastSentYaw), Math.cos(yaw - lastSentYaw))
        ) < 1e-3
      )
        return
      const now = performance.now()
      const wait = CAMERA_SYNC_MS - (now - lastSentAt)
      if (wait <= 0) {
        clearTrailing()
        if (networkManager.sendWatchCamera(yaw)) {
          lastSentAt = now
          lastSentYaw = yaw
        }
      } else if (trailingTimer === null) {
        trailingTimer = setTimeout(() => {
          trailingTimer = null
          syncCameraYaw(currentYaw)
        }, wait)
      }
    }

    const unsubWaiting = watchWaiting.subscribe((isWaiting) => {
      waiting = isWaiting
      if (isWaiting) {
        clearTrailing()
        lastSentYaw = null
      }
    })
    const unsubYaw = cameraYaw.subscribe((yaw) => {
      currentYaw = yaw
      syncCameraYaw(yaw)
    })
    const unsubJoin = networkManager.joinSuccess.on(() => {
      lastSentYaw = null
      syncCameraYaw(currentYaw)
    })

    for (const type of POINTER)
      window.addEventListener(type, swallowPointer, true)
    window.addEventListener('keydown', swallowKey, true)
    return () => {
      clearTrailing()
      unsubYaw()
      unsubWaiting()
      unsubJoin()
      for (const type of POINTER)
        window.removeEventListener(type, swallowPointer, true)
      window.removeEventListener('keydown', swallowKey, true)
    }
  })
</script>

<div class="watch-banner">
  <span class="label">{$t('watch.banner')}</span>
  {#if $gameStore.currentPlayer}
    <span class="name">{$gameStore.currentPlayer.name}</span>
  {/if}
  {#if $watchWaiting}
    <div class="waiting">{$t('watch.waiting')}</div>
  {:else if $watchMarker}
    <div class="marker-coords">
      ⌖ ({$watchMarker.x.toFixed(1)}, {$watchMarker.z.toFixed(
        1
      )}){$watchMarker.floorLevel !== 0 ? ` · F${$watchMarker.floorLevel}` : ''}
    </div>
  {/if}
</div>

<style>
  .watch-banner {
    position: fixed;
    top: 10px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 1000;
    padding: 6px 14px;
    border: 1px solid #63b3ed;
    border-radius: 6px;
    background: rgba(10, 20, 35, 0.8);
    color: #bee3f8;
    font-size: 13px;
    text-align: center;
    pointer-events: none;
  }

  .label {
    font-weight: 600;
    margin-right: 6px;
  }

  .waiting {
    margin-top: 4px;
    color: #ecc94b;
  }

  .marker-coords {
    margin-top: 3px;
    font-size: 11px;
    color: #7dd3fc;
    font-variant-numeric: tabular-nums;
  }
</style>

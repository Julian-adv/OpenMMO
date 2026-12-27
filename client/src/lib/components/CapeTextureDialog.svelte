<script lang="ts">
  import { t, type MessageKey } from '../i18n'
  import { capeTexturePreview } from '../stores/capeTextureStore'
  import { mountOverlay } from '../stores/overlayStack'
  import { PRINT_ASPECT } from '../effects/cape-rig'
  import { getCapeUploadToken, uploadCapeTexture } from '../utils/networkUtils'

  interface Props {
    onConfirm: (textureHash: string) => void
    onCancel: () => void
    title?: string
    intro?: string
    confirmLabel?: string
  }

  let { onConfirm, onCancel, title, intro, confirmLabel }: Props = $props()

  const MAX_HEIGHT = 512

  let fileInput = $state<HTMLInputElement | null>(null)
  let chosen = $state<{ blob: Blob; url: string } | null>(null)
  let busy = $state(false)
  let error = $state<{ key: MessageKey } | { reason: string } | null>(null)

  $effect(() => mountOverlay('capeTexture', onCancel))

  $effect(() => {
    const url = chosen?.url ?? null
    capeTexturePreview.set(url)
    return () => {
      capeTexturePreview.set(null)
      if (url) URL.revokeObjectURL(url)
    }
  })

  // Centre and crop to the cape's aspect ratio without upscaling.
  async function toCapePng(file: File): Promise<Blob> {
    const bitmap = await createImageBitmap(file)
    const height = Math.min(MAX_HEIGHT, bitmap.height)
    const width = Math.round(height * PRINT_ASPECT)
    const w = Math.round((bitmap.width * height) / bitmap.height)

    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const ctx = canvas.getContext('2d')
    if (!ctx) throw new Error('no canvas')
    ctx.drawImage(bitmap, (width - w) / 2, 0, w, height)
    bitmap.close()

    const blob = await new Promise<Blob | null>((resolve) =>
      canvas.toBlob(resolve, 'image/png')
    )
    if (!blob) throw new Error('could not encode the picture')
    return blob
  }

  async function pick(e: Event) {
    const input = e.currentTarget as HTMLInputElement
    const file = input.files?.[0]
    // Allow picking the same file again after a failed read.
    input.value = ''
    if (!file) return
    error = null
    try {
      const blob = await toCapePng(file)
      chosen = { blob, url: URL.createObjectURL(blob) }
    } catch {
      error = { key: 'cape.print.unreadable' }
    }
  }

  async function upload() {
    const token = getCapeUploadToken()
    if (!chosen || !token || busy) return
    busy = true
    error = null
    const result = await uploadCapeTexture(chosen.blob)
    busy = false
    if ('hash' in result) onConfirm(result.hash)
    else if (result.refused === null) error = { key: 'cape.print.sendFailed' }
    else if (result.refused) error = { reason: result.refused }
    else error = { key: 'cape.print.refused' }
  }
</script>

<div
  class="print-dialog"
  role="dialog"
  aria-label={title ?? $t('cape.print.title')}
  tabindex="-1"
>
  <h2>{title ?? $t('cape.print.title')}</h2>
  <p>{intro ?? $t('cape.print.intro')}</p>

  <input
    bind:this={fileInput}
    type="file"
    accept="image/*"
    class="hidden-input"
    onchange={pick}
  />

  <button class="picker" onclick={() => fileInput?.click()}>
    {$t(chosen ? 'cape.print.chooseAnother' : 'cape.print.choose')}
  </button>

  {#if chosen}
    <img class="preview" src={chosen.url} alt={$t('cape.print.preview')} />
  {/if}

  {#if error}
    <p class="error">{'key' in error ? $t(error.key) : error.reason}</p>
  {/if}

  <div class="print-actions">
    <button class="primary" disabled={!chosen || busy} onclick={upload}>
      {busy
        ? $t('cape.print.busy')
        : (confirmLabel ?? $t('cape.print.confirm'))}
    </button>
    <button class="secondary" onclick={onCancel}>{$t('common.cancel')}</button>
  </div>
</div>

<style>
  /* Keep the character visible during preview. */
  .print-dialog {
    position: fixed;
    left: 16px;
    top: 45%;
    transform: translateY(-50%);
    z-index: 40;
    width: min(300px, calc(100vw - 32px));
    padding: 20px;
    border-radius: 12px;
    border: 1px solid rgba(255, 255, 255, 0.25);
    background: rgba(16, 16, 16, 0.92);
    backdrop-filter: blur(4px);
    color: #f4f4f4;
    text-align: center;
  }

  .print-dialog h2 {
    margin: 0 0 8px 0;
    font-size: 20px;
  }

  .print-dialog p {
    margin: 0 0 14px 0;
    color: #d4d4d4;
    font-size: 13px;
  }

  .hidden-input {
    display: none;
  }

  .picker {
    width: 100%;
    padding: 8px 12px;
    margin-bottom: 12px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.25);
    background: rgba(255, 255, 255, 0.08);
    color: #f4f4f4;
    cursor: pointer;
  }

  .preview {
    width: 128px;
    height: 128px;
    object-fit: contain;
    margin-bottom: 12px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.2);
    /* Checkerboard for transparency. */
    background-image:
      linear-gradient(45deg, #444 25%, transparent 25%),
      linear-gradient(-45deg, #444 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, #444 75%),
      linear-gradient(-45deg, transparent 75%, #444 75%);
    background-size: 16px 16px;
    background-position:
      0 0,
      0 8px,
      8px -8px,
      -8px 0;
  }

  .error {
    margin: 0 0 12px 0;
    color: #f0a0a0;
    font-size: 12px;
  }

  .print-actions {
    display: flex;
    gap: 10px;
    justify-content: center;
  }

  .print-actions button {
    flex: 1;
    padding: 8px 12px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.25);
    cursor: pointer;
  }

  .primary {
    background: #3c6e3c;
    color: #fff;
  }

  .primary:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .secondary {
    background: rgba(255, 255, 255, 0.08);
    color: #f4f4f4;
  }
</style>

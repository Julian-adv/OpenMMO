export const SWAPCHAIN_SHRINK_DELAY_MS = 1500

export interface VisibilitySuspendTarget {
  hasInitialized(): boolean
  getPixelRatio(): number
  setSize(width: number, height: number, updateStyle?: boolean): void
}

export interface VisibilitySuspendOptions {
  renderer: VisibilitySuspendTarget
  getViewportSize: () => { width: number; height: number }
  canShrink: () => boolean
  onHide?: () => void
  onShow?: () => void
  onRestore: () => void
  delayMs?: number
}

export interface VisibilitySuspendController {
  isShrunk(): boolean
  dispose(): void
}

/** Pauses rendering while hidden, shrinks the swapchain after a delay, and restores on focus. */
export function createVisibilitySuspend(
  options: VisibilitySuspendOptions
): VisibilitySuspendController {
  const delayMs = options.delayMs ?? SWAPCHAIN_SHRINK_DELAY_MS
  let timer: ReturnType<typeof setTimeout> | undefined
  let shrunk = false

  const clearTimer = () => {
    if (timer !== undefined) {
      clearTimeout(timer)
      timer = undefined
    }
  }

  const restoreSize = () => {
    if (!shrunk) return
    shrunk = false
    const { width, height } = options.getViewportSize()
    if (width > 0 && height > 0) {
      options.renderer.setSize(width, height, false)
    }
  }

  const shrinkNow = () => {
    timer = undefined
    if (
      shrunk ||
      typeof document === 'undefined' ||
      !document.hidden ||
      !options.renderer.hasInitialized() ||
      !options.canShrink()
    )
      return
    const minCss = Math.max(
      1,
      Math.ceil(1 / Math.max(0.25, options.renderer.getPixelRatio() || 1))
    )
    options.renderer.setSize(minCss, minCss, false)
    shrunk = true
  }

  const onVisibilityChange = () => {
    if (typeof document === 'undefined') return
    if (document.hidden) {
      options.onHide?.()
      if (shrunk || timer !== undefined) return
      timer = setTimeout(shrinkNow, delayMs)
    } else {
      clearTimer()
      const wasShrunk = shrunk
      restoreSize()
      options.onShow?.()
      if (wasShrunk) options.onRestore()
    }
  }

  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', onVisibilityChange)
    if (document.hidden) onVisibilityChange()
  }

  return {
    isShrunk: () => shrunk,
    dispose() {
      clearTimer()
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', onVisibilityChange)
      }
      restoreSize()
      options.onShow?.()
    },
  }
}

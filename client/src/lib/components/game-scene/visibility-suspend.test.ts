import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  createVisibilitySuspend,
  type VisibilitySuspendTarget,
} from './visibility-suspend'

function makeFakeDocument() {
  const listeners = new Set<() => void>()
  const doc = {
    hidden: false,
    addEventListener(type: string, fn: () => void) {
      if (type === 'visibilitychange') listeners.add(fn)
    },
    removeEventListener(type: string, fn: () => void) {
      if (type === 'visibilitychange') listeners.delete(fn)
    },
    setHidden(hidden: boolean) {
      doc.hidden = hidden
      for (const fn of [...listeners]) fn()
    },
    listenerCount: () => listeners.size,
  }
  return doc
}

describe('createVisibilitySuspend', () => {
  let fakeDoc: ReturnType<typeof makeFakeDocument>

  beforeEach(() => {
    vi.useFakeTimers()
    fakeDoc = makeFakeDocument()
    vi.stubGlobal('document', fakeDoc)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.useRealTimers()
  })

  it('shrinks swapchain after delay when hidden and restores latest viewport on visible', () => {
    let viewport = { width: 1920, height: 1080 }
    const setSize = vi.fn()
    const onHide = vi.fn()
    const onShow = vi.fn()
    const onRestore = vi.fn()
    const renderer: VisibilitySuspendTarget = {
      hasInitialized: () => true,
      getPixelRatio: () => 2,
      setSize,
    }

    const ctrl = createVisibilitySuspend({
      renderer,
      getViewportSize: () => viewport,
      canShrink: () => true,
      onHide,
      onShow,
      onRestore,
      delayMs: 1500,
    })

    fakeDoc.setHidden(true)
    expect(onHide).toHaveBeenCalledTimes(1)
    vi.advanceTimersByTime(1499)
    expect(setSize).not.toHaveBeenCalled()
    expect(ctrl.isShrunk()).toBe(false)

    vi.advanceTimersByTime(1)
    expect(setSize).toHaveBeenCalledWith(1, 1, false)
    expect(ctrl.isShrunk()).toBe(true)

    viewport = { width: 1280, height: 720 }
    fakeDoc.setHidden(false)
    expect(setSize).toHaveBeenLastCalledWith(1280, 720, false)
    expect(ctrl.isShrunk()).toBe(false)
    expect(onShow).toHaveBeenCalledTimes(1)
    expect(onRestore).toHaveBeenCalledTimes(1)

    ctrl.dispose()
    expect(fakeDoc.listenerCount()).toBe(0)
  })

  it('keeps at least 1 physical pixel at fractional DPR like mobile 0.75', () => {
    const setSize = vi.fn()
    const ctrl = createVisibilitySuspend({
      renderer: {
        hasInitialized: () => true,
        getPixelRatio: () => 0.75,
        setSize,
      },
      getViewportSize: () => ({ width: 800, height: 600 }),
      canShrink: () => true,
      onRestore: vi.fn(),
      delayMs: 100,
    })

    fakeDoc.setHidden(true)
    vi.advanceTimersByTime(100)
    expect(setSize).toHaveBeenCalledWith(2, 2, false)
    ctrl.dispose()
    expect(setSize).toHaveBeenLastCalledWith(800, 600, false)
  })

  it('cancels shrink on quick focus return and respects canShrink/hasInitialized', () => {
    let initialized = false
    let canShrink = false
    const setSize = vi.fn()
    const onRestore = vi.fn()
    const ctrl = createVisibilitySuspend({
      renderer: {
        hasInitialized: () => initialized,
        getPixelRatio: () => 1,
        setSize,
      },
      getViewportSize: () => ({ width: 1000, height: 500 }),
      canShrink: () => canShrink,
      onRestore,
      delayMs: 1000,
    })

    // Quick hide + show before delay elapses.
    initialized = true
    canShrink = true
    fakeDoc.setHidden(true)
    vi.advanceTimersByTime(500)
    fakeDoc.setHidden(false)
    vi.advanceTimersByTime(1000)
    expect(setSize).not.toHaveBeenCalled()
    expect(onRestore).not.toHaveBeenCalled()

    // Blocked while compiling.
    canShrink = false
    fakeDoc.setHidden(true)
    vi.advanceTimersByTime(1500)
    expect(setSize).not.toHaveBeenCalled()

    ctrl.dispose()
  })
})

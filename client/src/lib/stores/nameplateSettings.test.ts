import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { get } from 'svelte/store'

describe('character nameplate preferences', () => {
  const storage = new Map<string, string>()
  const visibleKey = 'onlinerpg_characterNameplates'
  const shortcutKey = 'onlinerpg_nameplateShortcut'

  beforeEach(() => {
    vi.resetModules()
    storage.clear()
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => storage.get(key) ?? null,
      setItem: (key: string, value: string) => storage.set(key, value),
    })
  })

  afterEach(() => vi.unstubAllGlobals())

  it('defaults to visible with Ctrl+V', async () => {
    const {
      characterNameplatesVisible,
      nameplateShortcut,
      nameplateShortcutLabel,
    } = await import('./nameplateSettings')
    expect(get(characterNameplatesVisible)).toBe(true)
    expect(get(nameplateShortcut)).toBe('Ctrl+KeyV')
    expect(nameplateShortcutLabel(get(nameplateShortcut))).toBe('Ctrl+V')
  })

  it('toggles visibility on and off', async () => {
    const { characterNameplatesVisible, toggleCharacterNameplates } =
      await import('./nameplateSettings')

    expect(toggleCharacterNameplates()).toBe(false)
    expect(get(characterNameplatesVisible)).toBe(false)

    expect(toggleCharacterNameplates()).toBe(true)
    expect(get(characterNameplatesVisible)).toBe(true)
  })

  it('persists visibility, rebinding, and reset across reloads', async () => {
    const {
      characterNameplatesVisible,
      nameplateShortcut,
      DEFAULT_NAMEPLATE_SHORTCUT,
    } = await import('./nameplateSettings')
    characterNameplatesVisible.set(false)
    nameplateShortcut.set('Shift+KeyV')

    vi.resetModules()
    const reloaded = await import('./nameplateSettings')
    expect(get(reloaded.characterNameplatesVisible)).toBe(false)
    expect(get(reloaded.nameplateShortcut)).toBe('Shift+KeyV')
    expect(reloaded.nameplateShortcutLabel('Shift+KeyV')).toBe('Shift+V')

    reloaded.nameplateShortcut.set(DEFAULT_NAMEPLATE_SHORTCUT)
    vi.resetModules()
    expect(get((await import('./nameplateSettings')).nameplateShortcut)).toBe(
      'Ctrl+KeyV'
    )
    expect(storage.get(visibleKey)).toBe('false')
  })

  it.each(['Ctrl+KeyV', 'Alt+KeyN', 'Shift+KeyV', 'KeyV', 'Ctrl+Shift+KeyB'])(
    'accepts valid shortcut %s',
    async (binding) => {
      storage.set(shortcutKey, binding)
      const { nameplateShortcut, isValidNameplateShortcut } =
        await import('./nameplateSettings')
      expect(isValidNameplateShortcut(binding)).toBe(true)
      expect(get(nameplateShortcut)).toBe(binding)
    }
  )

  it.each([
    'invalid',
    'KeyW',
    'KeyM',
    'Shift+KeyW',
    'Shift+KeyM',
    'Ctrl+KeyM',
    'Ctrl+KeyD',
    'Ctrl+KeyC',
    'Ctrl+KeyW',
    'Ctrl+KeyR',
    'Shift+Ctrl+KeyV',
    'Meta+KeyV',
    'Ctrl+Digit1',
    'Escape',
  ])('rejects reserved or invalid shortcut %s', async (binding) => {
    storage.set(shortcutKey, binding)
    const { nameplateShortcut, isValidNameplateShortcut } =
      await import('./nameplateSettings')
    expect(isValidNameplateShortcut(binding)).toBe(false)
    expect(get(nameplateShortcut)).toBe('Ctrl+KeyV')
  })

  it('parses and matches keyboard events', async () => {
    const { shortcutFromEvent, matchesNameplateShortcut, isModifierKeyCode } =
      await import('./nameplateSettings')

    expect(isModifierKeyCode('ControlLeft')).toBe(true)
    expect(isModifierKeyCode('KeyV')).toBe(false)

    const ctrlV = {
      code: 'KeyV',
      ctrlKey: true,
      altKey: false,
      shiftKey: false,
      metaKey: false,
    }
    expect(shortcutFromEvent(ctrlV)).toBe('Ctrl+KeyV')
    expect(matchesNameplateShortcut(ctrlV, 'Ctrl+KeyV')).toBe(true)
    expect(
      matchesNameplateShortcut({ ...ctrlV, shiftKey: true }, 'Ctrl+KeyV')
    ).toBe(false)
    expect(shortcutFromEvent({ ...ctrlV, metaKey: true })).toBeNull()
    expect(shortcutFromEvent({ ...ctrlV, code: 'ControlLeft' })).toBeNull()
  })

  it('detects unmodified and Shift conflicts for pickup and panel hotkeys', async () => {
    const { conflictsWithUnmodifiedKey, nameplateShortcut, panelHotkeyActive } =
      await import('./nameplateSettings')
    const { pickupKeyCode } = await import('./pickupSettings')

    expect(conflictsWithUnmodifiedKey('Comma', 'Comma')).toBe(true)
    expect(conflictsWithUnmodifiedKey('Shift+Comma', 'Comma')).toBe(true)
    expect(conflictsWithUnmodifiedKey('Ctrl+Comma', 'Comma')).toBe(false)

    const partyActive = panelHotkeyActive('KeyP')
    expect(get(partyActive)).toBe(true)
    nameplateShortcut.set('Shift+KeyP')
    expect(get(partyActive)).toBe(false)
    nameplateShortcut.set('Ctrl+KeyP')
    expect(get(partyActive)).toBe(true)
    pickupKeyCode.set('KeyP')
    expect(get(partyActive)).toBe(false)
  })
})

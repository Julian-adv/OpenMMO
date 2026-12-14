import { derived, get, type Readable } from 'svelte/store'
import { persistedBoolean, persistedString } from './persisted'
import {
  isPickupKeyCode,
  pickupKeyCode,
  pickupKeyLabel,
  type PickupKeyCode,
} from './pickupSettings'

const MODIFIER_CODES = new Set([
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'ShiftLeft',
  'ShiftRight',
  'MetaLeft',
  'MetaRight',
])

const RESERVED_SHORTCUTS = new Set([
  'Ctrl+KeyM',
  'Ctrl+KeyD',
  'Ctrl+KeyC',
  'Ctrl+KeyW',
  'Ctrl+KeyT',
  'Ctrl+KeyN',
  'Ctrl+KeyR',
  'Ctrl+KeyL',
])

export type ShortcutKeyEvent = Pick<
  KeyboardEvent,
  'code' | 'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey'
>

export const DEFAULT_NAMEPLATE_SHORTCUT = 'Ctrl+KeyV'

function keyLabel(code: string): string | null {
  if (isPickupKeyCode(code)) return pickupKeyLabel(code)
  return /^Key[A-Z]$/.test(code) ? code[3] : null
}

export function isModifierKeyCode(code: string): boolean {
  return MODIFIER_CODES.has(code)
}

function buildShortcut(
  ctrl: boolean,
  alt: boolean,
  shift: boolean,
  code: string
): string {
  return (
    (ctrl ? 'Ctrl+' : '') + (alt ? 'Alt+' : '') + (shift ? 'Shift+' : '') + code
  )
}

export function isValidNameplateShortcut(value: string): value is string {
  const parts = value.split('+')
  const code = parts.pop()
  if (!code || keyLabel(code) === null) return false

  let ctrl = false
  let alt = false
  let shift = false
  for (const mod of parts) {
    if (mod === 'Ctrl' && !ctrl) ctrl = true
    else if (mod === 'Alt' && !alt) alt = true
    else if (mod === 'Shift' && !shift) shift = true
    else return false
  }

  const canonical = buildShortcut(ctrl, alt, shift, code)
  if (canonical !== value) return false
  if (RESERVED_SHORTCUTS.has(canonical)) return false
  if (!ctrl && !alt && !isPickupKeyCode(code)) return false
  return true
}

export function shortcutFromEvent(event: ShortcutKeyEvent): string | null {
  if (event.metaKey || isModifierKeyCode(event.code)) return null
  const candidate = buildShortcut(
    event.ctrlKey,
    event.altKey,
    event.shiftKey,
    event.code
  )
  return isValidNameplateShortcut(candidate) ? candidate : null
}

export function matchesNameplateShortcut(
  event: ShortcutKeyEvent,
  binding: string
): boolean {
  if (event.metaKey) return false
  let i = 0
  const hasCtrl = binding.startsWith('Ctrl+', i)
  if (hasCtrl !== event.ctrlKey) return false
  if (hasCtrl) i += 5
  const hasAlt = binding.startsWith('Alt+', i)
  if (hasAlt !== event.altKey) return false
  if (hasAlt) i += 4
  const hasShift = binding.startsWith('Shift+', i)
  if (hasShift !== event.shiftKey) return false
  if (hasShift) i += 6
  return (
    binding.length - i === event.code.length &&
    binding.startsWith(event.code, i)
  )
}

export function conflictsWithUnmodifiedKey(
  shortcut: string,
  code: string
): boolean {
  return shortcut === code || shortcut === `Shift+${code}`
}

export function nameplateShortcutLabel(binding: string): string {
  const parts = binding.split('+')
  const code = parts.pop()
  const label = code ? keyLabel(code) : null
  if (!label) return binding
  return [...parts, label].join('+')
}

export const characterNameplatesVisible = persistedBoolean(
  'onlinerpg_characterNameplates',
  true
)

export function toggleCharacterNameplates(): boolean {
  const next = !get(characterNameplatesVisible)
  characterNameplatesVisible.set(next)
  return next
}

export const nameplateShortcut = persistedString<string>(
  'onlinerpg_nameplateShortcut',
  DEFAULT_NAMEPLATE_SHORTCUT,
  isValidNameplateShortcut
)

export function panelHotkeyActive(code: PickupKeyCode): Readable<boolean> {
  return derived(
    [pickupKeyCode, nameplateShortcut],
    ([pickup, nameplate]) =>
      pickup !== code && !conflictsWithUnmodifiedKey(nameplate, code)
  )
}

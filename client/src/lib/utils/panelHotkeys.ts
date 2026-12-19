import { get, type Writable } from 'svelte/store'
import {
  characterPanelVisible,
  inventoryVisible,
  worldMapVisible,
} from '../stores/debugStore'
import { emotePanelVisible } from '../stores/emoteStore'
import { familyHotkeyActive, familyPanelVisible } from '../stores/familyStore'
import { friendPanelVisible } from '../stores/friendStore'
import { partyHotkeyActive, partyPanelVisible } from '../stores/partyStore'
import { isTypingTarget } from './dom'

const PANELS: Record<string, Writable<boolean>> = {
  m: worldMapVisible,
  i: inventoryVisible,
  c: characterPanelVisible,
  f: friendPanelVisible,
  g: emotePanelVisible,
}

export function isGameKey(event: KeyboardEvent): boolean {
  return (
    !event.ctrlKey &&
    !event.altKey &&
    !event.metaKey &&
    !isTypingTarget(document.activeElement)
  )
}

function panelFor(event: KeyboardEvent): Writable<boolean> | undefined {
  if (event.code === 'KeyH' && get(familyHotkeyActive))
    return familyPanelVisible
  if (event.code === 'KeyP' && get(partyHotkeyActive)) return partyPanelVisible
  return PANELS[event.key.toLowerCase()]
}

/** Toggles the panel a hotkey opens; false when the key opens none. */
export function togglePanelHotkey(event: KeyboardEvent): boolean {
  const panel = isGameKey(event) ? panelFor(event) : undefined
  if (!panel) return false
  event.preventDefault()
  panel.update((visible) => !visible)
  return true
}

import { persistedBoolean } from './persisted'

export const alwaysRun = persistedBoolean('onlinerpg_alwaysRun', true)

// Cache the preference for per-frame reads.
let alwaysRunNow = false
alwaysRun.subscribe((v) => (alwaysRunNow = v))

// Shift inverts the preference.
export function sprintRequested(shiftHeld: boolean): boolean {
  return alwaysRunNow ? !shiftHeld : shiftHeld
}

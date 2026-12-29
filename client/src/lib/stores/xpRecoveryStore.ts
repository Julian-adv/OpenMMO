import { derived, writable } from 'svelte/store'
import { deadlineClock } from './deadlineClock'

export interface XpRecovery {
  amount: number
  active: boolean
  until: number
}

export const SOUP_EAT_WINDOW_MS = 10 * 60 * 1000
export const xpRecovery = writable<XpRecovery | null>(null)

export function setXpRecovery(
  soupXp: number,
  soupSecsLeft: number,
  buffXpLeft: number,
  buffSecsLeft: number
) {
  const active = buffSecsLeft > 0
  const seconds = active ? buffSecsLeft : soupSecsLeft
  const until = seconds > 0 ? Date.now() + seconds * 1000 : 0
  xpRecovery.set(
    soupXp > 0 || active
      ? { amount: active ? buffXpLeft : soupXp, active, until }
      : null
  )
}

export function resetXpRecoveryStore() {
  xpRecovery.set(null)
}

const clock = deadlineClock(
  xpRecovery,
  (recovery) => recovery?.until ?? 0,
  1000
)

export const recoveryMsLeft = derived([xpRecovery, clock], ([recovery, now]) =>
  Math.max(0, (recovery?.until ?? 0) - now)
)

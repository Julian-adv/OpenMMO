import { derived, readable, writable, type Readable } from 'svelte/store'

/** What the maid's soup would win back for the last death and when it must
 *  be eaten by, and the running soup buff (doc/INN_RECOVERY.md). `null` when
 *  there is neither. `soupUntil` is 0 while still dead. */
export interface XpRecovery {
  soupXp: number
  soupUntil: number
  buffXpLeft: number
  buffSecsLeft: number
}

/** The soup's time after waking, shown before the clock starts. */
export const SOUP_EAT_WINDOW_MS = 10 * 60 * 1000

export const xpRecovery = writable<XpRecovery | null>(null)

export function setXpRecovery(
  soupXp: number,
  soupSecsLeft: number,
  buffXpLeft: number,
  buffSecsLeft: number
) {
  const soupUntil = soupSecsLeft > 0 ? Date.now() + soupSecsLeft * 1000 : 0
  xpRecovery.set(
    soupXp > 0 || buffSecsLeft > 0
      ? { soupXp, soupUntil, buffXpLeft, buffSecsLeft }
      : null
  )
}

export function resetXpRecoveryStore() {
  xpRecovery.set(null)
}

const secondTicks = readable(Date.now(), (set) => {
  const timer = setInterval(() => set(Date.now()), 1000)
  return () => clearInterval(timer)
})

/** Milliseconds left to eat the soup, ticking while there are any. */
export const soupMsLeft: Readable<number> = derived(
  xpRecovery,
  (recovery, set) => {
    const until = recovery?.soupUntil ?? 0
    if (until <= Date.now()) {
      set(0)
      return
    }
    return secondTicks.subscribe((now) => set(Math.max(0, until - now)))
  },
  0
)

import { writable } from 'svelte/store'

/** What the inn maid's soup would win back for the last death, and the
 *  running soup buff (doc/INN_RECOVERY.md). `null` when there is neither. */
export interface XpRecovery {
  soupXp: number
  buffXpLeft: number
  buffSecsLeft: number
}

export const xpRecovery = writable<XpRecovery | null>(null)

export function setXpRecovery(
  soupXp: number,
  buffXpLeft: number,
  buffSecsLeft: number
) {
  xpRecovery.set(
    soupXp > 0 || buffSecsLeft > 0 ? { soupXp, buffXpLeft, buffSecsLeft } : null
  )
}

export function resetXpRecoveryStore() {
  xpRecovery.set(null)
}

import { derived, type Readable } from 'svelte/store'

/** `Date.now()` that ticks only until the store's deadline. */
export function deadlineClock<T>(
  store: Readable<T>,
  deadline: (value: T) => number,
  intervalMs = 100
): Readable<number> {
  return derived(
    store,
    (value, set) => {
      const until = deadline(value)
      const start = Date.now()
      set(start)
      if (until <= start) return
      const timer = setInterval(() => {
        const now = Date.now()
        set(now)
        if (until <= now) clearInterval(timer)
      }, intervalMs)
      return () => clearInterval(timer)
    },
    Date.now()
  )
}

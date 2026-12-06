import { get, writable, type Writable } from 'svelte/store'

const watchLink =
  typeof location !== 'undefined' &&
  new URLSearchParams(location.search).has('watch')

/// The page watches its account's character instead of playing it: from a
/// `?watch` link, or chosen at character select until sign-out.
export let watchMode = watchLink

export function setWatchMode(on: boolean) {
  watchMode = on || watchLink
  if (!on) clearWatchMarker()
}
/// Watching, and the account has no character in the world right now.
export const watchWaiting = writable(false)
/// The watched character, drawn as any other player would see it. The page's
/// own player takes `WATCHER_SELF_ID`, so no self-only path claims it.
export const watchedPlayerId = writable<number | null>(null)
export const WATCHER_SELF_ID = -1
export const WATCH_MARKER_TTL_MS = 120_000

export interface WatchMarker {
  x: number
  y: number
  z: number
  floorLevel: number
}

export const watchMarker = writable<WatchMarker | null>(null)

let markerTimer: ReturnType<typeof setTimeout> | null = null
let watchClickHandler: ((event: MouseEvent) => void) | null = null

export function clearWatchMarker() {
  if (markerTimer !== null) {
    clearTimeout(markerTimer)
    markerTimer = null
  }
  watchMarker.set(null)
}

export function setWatchMarker(
  x: number,
  y: number,
  z: number,
  floorLevel: number
) {
  if (markerTimer !== null) clearTimeout(markerTimer)
  watchMarker.set({ x, y, z, floorLevel })
  markerTimer = setTimeout(() => {
    markerTimer = null
    watchMarker.set(null)
  }, WATCH_MARKER_TTL_MS)
}

export function registerWatchClickHandler(
  handler: (event: MouseEvent) => void
): () => void {
  watchClickHandler = handler
  return () => {
    if (watchClickHandler === handler) watchClickHandler = null
  }
}

export function dispatchWatchCanvasClick(event: MouseEvent) {
  watchClickHandler?.(event)
}

const autoPanels = new Set<Writable<boolean>>()

export function openWatchAutoPanel(panel: Writable<boolean>) {
  if (watchMode && !get(panel)) autoPanels.add(panel)
  panel.set(true)
}

export function closeWatchAutoPanel(panel: Writable<boolean>) {
  if (!watchMode || !autoPanels.delete(panel)) return
  panel.set(false)
}

export function closeAllWatchAutoPanels() {
  for (const panel of autoPanels) panel.set(false)
  autoPanels.clear()
}

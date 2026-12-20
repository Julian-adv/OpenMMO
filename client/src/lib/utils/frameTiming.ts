/** Fixed simulation step. Every in-game scene mutation runs on this cadence,
 *  so rendering faster only re-presents identical state. */
export const TARGET_FPS = 60

export const FRAME_TIME_MS = 1000 / TARGET_FPS

// Allow early vsync, but only catch up whole steps after a late frame.
export function simulationSteps(elapsedMs: number) {
  if (elapsedMs < FRAME_TIME_MS * 0.75) return 0
  return Math.max(1, Math.floor((elapsedMs + 0.5) / FRAME_TIME_MS))
}

/** Slack for the render gate, as a fraction of the render interval (1ms at
 *  60fps). Wider and proportional because a dropped render never comes back. */
export const RENDER_TOLERANCE_RATIO = 0.06

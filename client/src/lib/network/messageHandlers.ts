import { activitiesHandlers } from './handlers/activities'
import { combatHandlers, reportAttackRejected } from './handlers/combat'
import type {
  HandlerContext,
  HandlerMap,
  MessageEvents,
} from './handlers/context'
import { economyHandlers } from './handlers/economy'
import { estateDungeonHandlers } from './handlers/estateDungeon'
import { playerHandlers } from './handlers/player'
import {
  resetTerrainDownloads,
  sessionWorldHandlers,
  setResyncCallback,
  terrainSnapshotKeys,
} from './handlers/sessionWorld'
import { socialHandlers } from './handlers/social'

export type { MessageEvents }
export { reportAttackRejected, resetTerrainDownloads, terrainSnapshotKeys }

function mergeHandlers(...maps: HandlerMap[]): HandlerMap {
  const merged: HandlerMap = Object.create(null)
  for (const map of maps) {
    for (const [name, handler] of Object.entries(map)) {
      if (name in merged) {
        throw new Error(`Duplicate server message handler: ${name}`)
      }
      merged[name] = handler
    }
  }
  return merged
}

const handlers = mergeHandlers(
  sessionWorldHandlers,
  playerHandlers,
  combatHandlers,
  socialHandlers,
  economyHandlers,
  estateDungeonHandlers,
  activitiesHandlers
)

function firstOwnKey(obj: Record<string, unknown>): string | undefined {
  for (const key in obj) {
    if (Object.hasOwn(obj, key)) return key
  }
  return undefined
}

function dispatchWithContext(
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  raw: any,
  ctx: HandlerContext
) {
  const isBare = typeof raw === 'string'
  const type = isBare ? raw : firstOwnKey(raw)
  if (!type) return
  const handler = handlers[type]
  if (!handler) return
  handler(isBare ? undefined : raw[type], ctx)
}

export function handleServerMessage(
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  raw: any,
  events: MessageEvents,
  disconnect: () => void,
  resync: () => void
) {
  setResyncCallback(resync)
  const isBare = typeof raw === 'string'
  const type = isBare ? raw : firstOwnKey(raw)
  if (!type) return
  const handler = handlers[type]
  if (!handler) return

  const data = isBare ? undefined : raw[type]
  if (handler.length < 2) {
    handler(data, undefined as unknown as HandlerContext)
    return
  }

  const ctx: HandlerContext = {
    events,
    disconnect,
    dispatch: (msg) => dispatchWithContext(msg, ctx),
  }
  handler(data, ctx)
}

import { get } from 'svelte/store'
import { remotePlayerManager } from '../managers/remotePlayerManager'
import { estateChests } from '../stores/estateStorageStore'
import { gameStore } from '../stores/gameStore'
import { unwrapWorldXNear } from '../terrain/world-wrap'

export interface WorldXZ {
  x: number
  z: number
}

function currentPlayerXZ(): WorldXZ | null {
  const pos = get(gameStore).currentPlayer?.position
  return pos ? { x: pos.x, z: pos.z } : null
}

export function closeOnLeave(
  anchor: () => WorldXZ | null,
  maxDistance: number,
  onLeave: () => void
): () => void {
  const maxSq = maxDistance * maxDistance
  const timer = setInterval(() => {
    const me = get(gameStore).currentPlayer
    const target = anchor()
    if (!me || !target) {
      onLeave()
      return
    }
    const dx = unwrapWorldXNear(me.position.x, target.x) - me.position.x
    const dz = target.z - me.position.z
    if (dx * dx + dz * dz > maxSq) onLeave()
  }, 300)
  return () => clearInterval(timer)
}

export function closeOnLeaveNpc(
  npcId: number | undefined,
  onLeave: () => void,
  maxDistance = 5.5
): (() => void) | undefined {
  if (npcId === undefined || npcId < 0) return
  return closeOnLeave(
    () => remotePlayerManager.players.get(npcId)?.position ?? null,
    maxDistance,
    onLeave
  )
}

export function closeOnLeaveChest(
  chestId: number | undefined,
  onLeave: () => void,
  maxDistance = 4.5
): (() => void) | undefined {
  if (chestId === undefined || chestId < 0) return
  return closeOnLeave(
    () => get(estateChests).get(chestId)?.position ?? null,
    maxDistance,
    onLeave
  )
}

export function closeOnLeaveOrigin(
  maxDistance: number,
  onLeave: () => void
): (() => void) | undefined {
  const origin = currentPlayerXZ()
  if (!origin) return
  return closeOnLeave(() => origin, maxDistance, onLeave)
}

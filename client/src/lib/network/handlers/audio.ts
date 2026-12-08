import { playBattleHymn, stopBattleHymn } from '../../managers/sfxManager'
import { stopMusicPerformance } from '../../managers/musicPerformance'
import { holdLiveInstrumentQuiet } from '../../managers/bgmManager'
import { emoteRequest, MUSIC_EMOTE_ANIM } from '../../stores/emoteStore'
import { closeInstrumentPanel } from '../../stores/instrumentStore'
import {
  instrumentDistanceGain,
  playInstrumentNote,
  stopInstrumentPerformer,
} from '../../managers/instrumentAudio'
import { shortestWrappedDeltaX } from '../../terrain/world-wrap'
import { battle_hymn_stats } from '../../wasm/onlinerpg_shared'
import { getGameState, isSelfPlayer, localFloorLevel } from './context'

const instrumentNoteTimers = new Map<
  number,
  Set<ReturnType<typeof globalThis.setTimeout>>
>()

function clearInstrumentNoteTimers(playerId: number) {
  const timers = instrumentNoteTimers.get(playerId)
  if (!timers) return
  for (const timer of timers) globalThis.clearTimeout(timer)
  instrumentNoteTimers.delete(playerId)
}

function stopBattleHymnTune(playerId: number) {
  if (stopBattleHymn(playerId)) holdLiveInstrumentQuiet(0)
}

export function stopPlayerInstrument(playerId: number, closePanel = true) {
  clearInstrumentNoteTimers(playerId)
  stopInstrumentPerformer(playerId)
  stopBattleHymnTune(playerId)
  if (closePanel && isSelfPlayer(playerId)) closeInstrumentPanel()
}

export function listenerGain(
  position: { x: number; y: number; z: number },
  floorLevel: number
): number {
  const listener = getGameState().currentPlayer
  if (!listener || floorLevel !== localFloorLevel()) return 0
  const dx = shortestWrappedDeltaX(listener.position.x, position.x)
  const dz = position.z - listener.position.z
  return instrumentDistanceGain(Math.hypot(dx, dz))
}

export function playRemoteInstrumentNotes(
  playerId: number,
  position: { x: number; y: number; z: number },
  floorLevel: number,
  events: { note: number; offset_ms: number }[]
) {
  if (isSelfPlayer(playerId) || !position || !Array.isArray(events)) return

  const playWithGain = (note: number, gain: number) => {
    if (gain <= 0) return
    holdLiveInstrumentQuiet()
    playInstrumentNote(note, playerId, gain)
  }

  let immediateGain: number | undefined
  let timers: Set<ReturnType<typeof globalThis.setTimeout>> | undefined

  for (const event of events) {
    if (!Number.isInteger(event.note) || !Number.isFinite(event.offset_ms)) {
      continue
    }
    const delay = Math.max(0, Math.min(1000, event.offset_ms))
    if (delay === 0) {
      immediateGain ??= listenerGain(position, floorLevel)
      playWithGain(event.note, immediateGain)
      continue
    }
    if (!timers) {
      timers = instrumentNoteTimers.get(playerId)
      if (!timers) {
        timers = new Set()
        instrumentNoteTimers.set(playerId, timers)
      }
    }
    const activeTimers = timers
    const timer = globalThis.setTimeout(() => {
      activeTimers.delete(timer)
      if (activeTimers.size === 0) instrumentNoteTimers.delete(playerId)
      playWithGain(event.note, listenerGain(position, floorLevel))
    }, delay)
    activeTimers.add(timer)
  }
}

export function playBattleHymnTune(
  playerId: number,
  position: { x: number; y: number; z: number },
  floorLevel: number,
  tune: number
) {
  stopPlayerInstrument(playerId)
  stopMusicPerformance(playerId)
  if (isSelfPlayer(playerId)) emoteRequest.set(MUSIC_EMOTE_ANIM)
  const gain = listenerGain(position, floorLevel)
  if (gain > 0 && playBattleHymn(playerId, tune, gain))
    holdLiveInstrumentQuiet(
      (battle_hymn_stats() as { cast_ms: number }).cast_ms
    )
}

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { remotePlayerManager } from './remotePlayerManager'

vi.mock('../wasm/onlinerpg_shared', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  passability_storey_ground_y: () => NaN,
}))

const ID = 1

describe('remotePlayerManager attack sequencing', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    remotePlayerManager.reset()
    remotePlayerManager.attackAnimationDuration = 1.0
    remotePlayerManager.initPlayer(ID, { x: 0, y: 0, z: 0 }, 0)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('applies face-only target rotation when starting an attack from idle', () => {
    remotePlayerManager.setTargetPosition(ID, { x: 0, y: 0, z: 0 }, Math.PI / 2)
    remotePlayerManager.handleAttack(ID)

    const p = remotePlayerManager.players.get(ID)!
    expect(p.state).toBe('attack')
    expect(p.rotation).toBeCloseTo(Math.PI / 2)
    expect(p.attackCounter).toBe(1)
  })

  it('plays back-to-back stationary attacks sequentially with each swing rotation', () => {
    const started: string[] = []

    remotePlayerManager.setTargetPosition(ID, { x: 0, y: 0, z: 0 }, 0.5)
    remotePlayerManager.handleAttack(ID, () => started.push('a'))

    remotePlayerManager.setTargetPosition(ID, { x: 0, y: 0, z: 0 }, 1.5)
    remotePlayerManager.handleAttack(ID, () => started.push('b'))

    remotePlayerManager.setTargetPosition(ID, { x: 0, y: 0, z: 0 }, 2.5)
    remotePlayerManager.handleAttack(ID, () => started.push('c'))

    expect(started).toEqual(['a'])
    expect(remotePlayerManager.players.get(ID)).toMatchObject({
      state: 'attack',
      rotation: 0.5,
      attackCounter: 1,
    })

    vi.advanceTimersByTime(1000)
    remotePlayerManager.update(16)
    expect(started).toEqual(['a', 'b'])
    expect(remotePlayerManager.players.get(ID)).toMatchObject({
      state: 'attack',
      rotation: 1.5,
      attackCounter: 2,
    })

    vi.advanceTimersByTime(1000)
    remotePlayerManager.update(16)
    expect(started).toEqual(['a', 'b', 'c'])
    expect(remotePlayerManager.players.get(ID)).toMatchObject({
      state: 'attack',
      rotation: 2.5,
      attackCounter: 3,
    })

    vi.advanceTimersByTime(1000)
    remotePlayerManager.update(16)
    expect(remotePlayerManager.players.get(ID)!.state).toBe('idle')
  })

  it('waits for walk arrival before playing queued attacks in order', () => {
    const started: string[] = []

    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 0 }, 0.4)
    remotePlayerManager.handleAttack(ID, () => started.push('first'))
    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 0 }, 2.1)
    remotePlayerManager.handleAttack(ID, () => started.push('second'))

    // Still at (0, 0, 0) — attack must wait until arrival.
    expect(started).toEqual([])

    for (let i = 0; i < 120; i++) {
      vi.advanceTimersByTime(16)
      remotePlayerManager.update(16)
      if (started.length > 0) break
    }

    expect(started).toEqual(['first'])
    expect(remotePlayerManager.players.get(ID)!.position.x).toBeCloseTo(2)
    expect(remotePlayerManager.players.get(ID)!.rotation).toBeCloseTo(0.4)
    expect(remotePlayerManager.players.get(ID)!.attackCounter).toBe(1)

    vi.advanceTimersByTime(1000)
    remotePlayerManager.update(16)
    expect(started).toEqual(['first', 'second'])
    expect(remotePlayerManager.players.get(ID)!.rotation).toBeCloseTo(2.1)
    expect(remotePlayerManager.players.get(ID)!.attackCounter).toBe(2)
  })

  it('plays each swing at its own waypoint when moving between multiple props', () => {
    const hits: Array<{ label: string; x: number; z: number; rot: number }> = []
    const record = (label: string) => () => {
      const p = remotePlayerManager.players.get(ID)!
      hits.push({
        label,
        x: p.position.x,
        z: p.position.z,
        rot: p.rotation,
      })
    }

    // Walk to spot A (2, 0) and swing, then before arriving the server moves to
    // corner B (2, 4) for two swings, then back to wall middle C (2, 1) for a fourth.
    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 0 }, 0.3)
    remotePlayerManager.handleAttack(ID, record('A'))

    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 4 }, 1.1)
    remotePlayerManager.handleAttack(ID, record('B1'))
    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 4 }, 1.9)
    remotePlayerManager.handleAttack(ID, record('B2'))

    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 1 }, 2.7)
    remotePlayerManager.handleAttack(ID, record('C'))

    for (let i = 0; i < 600; i++) {
      vi.advanceTimersByTime(16)
      remotePlayerManager.update(16)
      if (
        hits.length === 4 &&
        remotePlayerManager.players.get(ID)!.state === 'idle'
      ) {
        break
      }
    }

    expect(hits.map((h) => h.label)).toEqual(['A', 'B1', 'B2', 'C'])
    expect(hits[0]).toMatchObject({ x: 2, z: 0, rot: 0.3 })
    expect(hits[1]).toMatchObject({ x: 2, z: 4, rot: 1.1 })
    expect(hits[2]).toMatchObject({ x: 2, z: 4, rot: 1.9 })
    expect(hits[3]).toMatchObject({ x: 2, z: 1, rot: 2.7 })
  })

  it('increments attackCounter on same-frame trail attack handoff and updates rotation on teleport', () => {
    remotePlayerManager.handleAttack(ID)
    expect(remotePlayerManager.players.get(ID)!.attackCounter).toBe(1)

    // Tiny reposition during swing reaches the waypoint on the exact same frame the swing expires.
    remotePlayerManager.setTargetPosition(ID, { x: 0.05, y: 0, z: 0 }, 1.2)
    remotePlayerManager.handleAttack(ID)

    vi.advanceTimersByTime(1000)
    remotePlayerManager.update(16)
    expect(remotePlayerManager.players.get(ID)).toMatchObject({
      state: 'attack',
      attackCounter: 2,
      rotation: 1.2,
    })

    // Teleport updates targetRotations so an immediate swing keeps the teleport facing.
    remotePlayerManager.teleportPlayer(ID, { x: 10, y: 0, z: 10 }, 2.4)
    remotePlayerManager.handleAttack(ID)
    expect(remotePlayerManager.players.get(ID)!.rotation).toBeCloseTo(2.4)
  })

  it('keeps sprinting through a face-only rotation update before attack arrival', () => {
    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 0 }, 0.4, true)
    remotePlayerManager.update(16)
    expect(remotePlayerManager.players.get(ID)!.movementMode).toBe('run')

    // Face-only PlayerMoved before attacking carries sprinting=false at the same position.
    remotePlayerManager.setTargetPosition(ID, { x: 2, y: 0, z: 0 }, 2.1, false)
    remotePlayerManager.handleAttack(ID)

    const modes: Array<string | undefined> = []
    for (let i = 0; i < 120; i++) {
      vi.advanceTimersByTime(16)
      remotePlayerManager.update(16)
      const p = remotePlayerManager.players.get(ID)!
      if (p.state === 'moving') modes.push(p.movementMode)
      if (p.state === 'attack') break
    }

    expect(modes.length).toBeGreaterThan(0)
    expect(modes.every((m) => m === 'run')).toBe(true)
    expect(remotePlayerManager.players.get(ID)).toMatchObject({
      state: 'attack',
      rotation: 2.1,
    })
    expect(remotePlayerManager.isSprinting(ID)).toBe(false)
  })

  it('clears sprint on authoritative pose snap and death', () => {
    remotePlayerManager.setTargetPosition(ID, { x: 4, y: 0, z: 0 }, 0, true)
    expect(remotePlayerManager.isSprinting(ID)).toBe(true)

    remotePlayerManager.setAuthoritativePose(ID, { x: 4, y: 0, z: 0 }, 0)
    expect(remotePlayerManager.isSprinting(ID)).toBe(false)

    remotePlayerManager.setTargetPosition(ID, { x: 8, y: 0, z: 0 }, 0, true)
    expect(remotePlayerManager.isSprinting(ID)).toBe(true)

    remotePlayerManager.handleDead(ID)
    expect(remotePlayerManager.isSprinting(ID)).toBe(false)
  })
})

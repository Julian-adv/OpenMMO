import { describe, expect, it, vi } from 'vitest'

vi.mock('../wasm/onlinerpg_shared', () => ({
  doe_turn: vi.fn(),
  monster_body_engage_point: vi.fn(),
  passability_remove_monster_body: vi.fn(),
  passability_set_monster_body: vi.fn(() => false),
}))
vi.mock('./sfxManager', () => ({
  getMaterialHitSoundUrl: vi.fn(),
  getMaterialMissSoundUrl: vi.fn(),
  playBowSound: vi.fn(),
  playMonsterDeathSound: vi.fn(),
  playSwordHitSound: vi.fn(),
  playSwordMissSound: vi.fn(),
}))

const { monsterManager } = await import('./monsterManager')
const { doe_turn } = await import('../wasm/onlinerpg_shared')

function spawn(id: string, type: string, state: 'idle' | 'dead' = 'idle') {
  monsterManager.spawnWithId({
    id,
    monster_type: type,
    position: { x: 0, y: 0, z: 0 },
    rotation: 0,
    state,
    health: state === 'dead' ? 0 : 100,
    max_health: 100,
    floor_level: 0,
  })
  return monsterManager.monsters.get(id)!
}

function landHit(id: string) {
  const monster = monsterManager.monsters.get(id)!
  ;(
    monsterManager as unknown as {
      applyMonsterPose: (m: typeof monster, u: { state: 'hit' }) => void
    }
  ).applyMonsterPose(monster, { state: 'hit' })
  return monster.state
}

it.each(['walk', 'run'] as const)(
  'doe %s follows a circular turn and spends the rest of the step going straight',
  (state) => {
    const radius = state === 'run' ? 1.55 : 0.46
    const speed = state === 'run' ? 5.2 : 1.1
    const id = 'doe_turn_' + state
    const start = spawn(id, 'doe')
    const target = { x: radius + 5, y: 0, z: radius }
    const turn = new Float32Array([radius, Math.PI / 2])
    vi.mocked(doe_turn).mockReturnValue(turn)
    monsterManager.updateMonsterFromNetwork(
      id,
      start.position,
      0,
      state,
      target
    )
    expect(doe_turn).toHaveBeenLastCalledWith(
      target.x,
      target.z,
      0,
      state === 'run'
    )
    const time = (Math.PI * radius) / (2 * speed)
    monsterManager.update(500 * time)
    const halfway = monsterManager.monsters.get(id)!
    expect(halfway.rotation).toBeCloseTo(Math.PI / 4)
    expect(halfway.position.x).toBeCloseTo(radius * (1 - Math.SQRT1_2))
    expect(halfway.position.z).toBeCloseTo(radius * Math.SQRT1_2)
    monsterManager.updateMonsterFromNetwork(
      id,
      halfway.position,
      halfway.rotation,
      state,
      target
    )
    monsterManager.update(500 * time + 100)
    const out = monsterManager.monsters.get(id)!
    expect(out.rotation).toBeCloseTo(Math.PI / 2)
    expect(out.position.x).toBeCloseTo(radius + 0.1 * speed)
    expect(out.position.z).toBeCloseTo(radius)
    expect(out.doeArc).toBeUndefined()
    monsterManager.remove(id)
    vi.mocked(doe_turn).mockReset()
  }
)

describe('monster re-entry', () => {
  it('replaces a moving monster awaiting removal with its corpse', () => {
    const id = 'returning_serpent'
    const monster = spawn(id, 'garden_serpent')
    monster.state = 'run'
    monster.targetPosition = { x: 3, y: 0, z: 0 }
    monster.impactDelay = 200

    const corpse = spawn(id, monster.type, 'dead')
    expect(monsterManager.isGone(id)).toBe(true)
    expect(corpse.health).toBe(0)
    expect(corpse.targetPosition).toBeUndefined()
    expect(corpse.impactDelay).toBeUndefined()
    expect(spawn(id, monster.type)).toBe(corpse)
  })

  it('preserves a pending death and its dropped weapon', () => {
    const id = 'dying_hobgoblin'
    const monster = spawn(id, 'hobgoblin')
    monster.impactDelay = 200
    monsterManager.handleMonsterDead(id, 'small_sword')

    expect(monsterManager.isGone(id)).toBe(true)
    expect(spawn(id, monster.type, 'dead')).toMatchObject({
      isDeadPending: true,
      droppedWeaponItemDefId: 'small_sword',
    })
  })
})

describe('pending death handling', () => {
  it('marks a monster dead immediately when the tab is hidden', () => {
    const id = 'hidden_tab_serpent'
    const monster = spawn(id, 'garden_serpent')
    monster.impactDelay = 540
    vi.stubGlobal('document', { hidden: true })
    try {
      monsterManager.handleMonsterDead(id)
      const updated = monsterManager.monsters.get(id)!
      expect(updated.state).toBe('dead')
      expect(updated.isDeadPending).toBe(false)
      expect(updated.impactDelay).toBe(0)
      expect(monsterManager.isGone(id)).toBe(true)
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('finalizes a pending death on wall-clock expiry even with a small frame delta', () => {
    vi.useFakeTimers()
    try {
      vi.setSystemTime(new Date('2026-12-14T00:00:00Z'))
      const id = 'throttled_tab_excavator'
      const monster = spawn(id, 'garden_excavator')
      monster.impactDelay = 540
      monsterManager.handleMonsterDead(id)
      expect(monsterManager.monsters.get(id)!.state).not.toBe('dead')
      expect(monsterManager.monsters.get(id)!.isDeadPending).toBe(true)

      vi.advanceTimersByTime(3000)
      monsterManager.update(16)
      const updated = monsterManager.monsters.get(id)!
      expect(updated.state).toBe('dead')
      expect(updated.isDeadPending).toBe(false)
      expect(updated.impactDelay).toBe(0)
    } finally {
      vi.useRealTimers()
    }
  })
})

describe('hit flinch', () => {
  it('flinches an ordinary monster but not a raid boss', () => {
    spawn('kobold_1', 'kobold')
    spawn('terraclash_1', 'terraclash')
    expect(landHit('kobold_1')).toBe('hit')
    expect(landHit('terraclash_1')).toBe('idle')
  })

  it('leaves the killing blow to deathPlaysHit', () => {
    const boss = spawn('terraclash_2', 'terraclash')
    boss.isDeadPending = true
    expect(landHit('terraclash_2')).toBe('hit')
  })
})

describe('watch mode damage numbers', () => {
  it('shows monster damage text for the watched player including weakness hits', async () => {
    const { watchedPlayerId } = await import('../stores/watchStore')
    watchedPlayerId.set(77)
    try {
      spawn('skel_watch', 'skeleton')
      monsterManager.handleMonsterAttacked('skel_watch', 77, true, 9, {
        effective: true,
      })
      const monster = monsterManager.monsters.get('skel_watch')!
      expect(monster.pendingDamageText).toMatchObject({
        damage: 9,
        hit: true,
        critical: false,
        effective: true,
      })

      spawn('skel_other', 'skeleton')
      monsterManager.handleMonsterAttacked('skel_other', 88, true, 9, {
        effective: true,
      })
      expect(
        monsterManager.monsters.get('skel_other')!.pendingDamageText
      ).toBeUndefined()
    } finally {
      watchedPlayerId.set(null)
    }
  })
})

describe('party melee sounds', () => {
  it('plays party hits in watch mode without adding damage numbers', async () => {
    const { watchedPlayerId } = await import('../stores/watchStore')
    const { partyRoster } = await import('../stores/partyStore')
    const { playSwordHitSound } = await import('./sfxManager')
    watchedPlayerId.set(77)
    partyRoster.set({
      leaderId: 77,
      members: [
        { id: 77, name: 'Hero', hp: 71, max_hp: 71, class: 'priest' },
        { id: 88, name: 'Willem', hp: 150, max_hp: 150, class: 'knight' },
      ],
      lootShared: false,
    })
    try {
      vi.mocked(playSwordHitSound).mockClear()
      spawn('party_hit', 'kobold')
      monsterManager.handleMonsterAttacked('party_hit', 88, true, 8)
      expect(playSwordHitSound).not.toHaveBeenCalled()
      landHit('party_hit')
      expect(playSwordHitSound).toHaveBeenCalledTimes(1)
      expect(
        monsterManager.monsters.get('party_hit')!.pendingDamageText
      ).toBeUndefined()

      partyRoster.set(null)
      spawn('other_hit', 'kobold')
      monsterManager.handleMonsterAttacked('other_hit', 88, true, 8)
      landHit('other_hit')
      expect(playSwordHitSound).toHaveBeenCalledTimes(1)
    } finally {
      partyRoster.set(null)
      watchedPlayerId.set(null)
    }
  })
})

describe('chase arrival visuals', () => {
  async function withCurrentPlayer(x: number, z: number, fn: () => void) {
    const { gameStore } = await import('../stores/gameStore')
    const THREE = await import('three')
    gameStore.update((s) => ({
      ...s,
      currentPlayer: {
        id: 42,
        name: 'Hero',
        position: new THREE.Vector3(x, 0, z),
        rotation: 0,
        level: 1,
        health: 100,
        maxHealth: 100,
        characterClass: 'knight',
        gender: 'male',
      },
    }))
    try {
      fn()
    } finally {
      gameStore.update((s) => ({ ...s, currentPlayer: null }))
    }
  }

  it('stands still facing the live player instead of running in place when reaching stopRange', async () => {
    await withCurrentPlayer(0, 0, () => {
      const m = spawn('chase_idle_face', 'orc')
      monsterManager.updateMonsterFromNetwork(
        m.id,
        { x: 1.0, y: 0, z: 0 },
        0,
        'run',
        { x: 0.2, y: 0, z: 0 },
        { player_id: 42, stop_range: 1.15 }
      )
      monsterManager.update(16)
      const updated = monsterManager.monsters.get(m.id)!
      expect(updated.standingStill).toBe(true)
      expect(updated.rotation).toBeCloseTo(-Math.PI / 2, 3)
    })
  })

  it('does not turn backwards toward a softened stationary server pose', () => {
    const m = spawn('soften_stationary', 'orc')
    m.position = { x: 6.0, y: 0, z: 0 }
    m.rotation = -Math.PI / 2
    m.state = 'run'
    monsterManager.updateMonsterFromNetwork(
      m.id,
      { x: 6.4, y: 0, z: 0 },
      -Math.PI / 2,
      'run',
      { x: 6.4, y: 0, z: 0 },
      null
    )
    monsterManager.update(16)
    const updated = monsterManager.monsters.get(m.id)!
    expect(updated.standingStill).toBe(true)
    expect(updated.rotation).toBeCloseTo(-Math.PI / 2, 3)
  })

  it('keeps combatIdleUntil when stopping from chase and clears it on walk', () => {
    const m = spawn('combat_idle_hold', 'mine_remnant')
    monsterManager.updateMonsterFromNetwork(
      m.id,
      { x: 3, y: 0, z: 0 },
      0,
      'run',
      { x: 1, y: 0, z: 0 },
      { player_id: 42, stop_range: 1.25 }
    )
    monsterManager.updateMonsterFromNetwork(
      m.id,
      { x: 2, y: 0, z: 0 },
      0,
      'idle',
      { x: 2, y: 0, z: 0 },
      null
    )
    expect(monsterManager.monsters.get(m.id)!.combatIdleUntil).toBeDefined()

    monsterManager.updateMonsterFromNetwork(
      m.id,
      { x: 2, y: 0, z: 0 },
      0,
      'walk',
      { x: 4, y: 0, z: 0 },
      null
    )
    expect(monsterManager.monsters.get(m.id)!.combatIdleUntil).toBeUndefined()
  })

  it('does not flash a sideways server waypoint rotation on chase sync arrival', async () => {
    await withCurrentPlayer(10, 0, () => {
      const m = spawn('chase_no_sideways_flash', 'orc')
      m.position = { x: 8.8, y: 0, z: 0 }
      m.rotation = Math.PI / 2
      m.state = 'run'
      monsterManager.updateMonsterFromNetwork(
        m.id,
        { x: 8.5, y: 0, z: 0 },
        Math.PI,
        'run',
        { x: 8.7, y: 0, z: -0.6 },
        { player_id: 42, stop_range: 1.3 }
      )
      const immediate = monsterManager.monsters.get(m.id)!
      expect(immediate.standingStill).toBe(true)
      expect(immediate.rotation).toBeCloseTo(Math.PI / 2, 3)
    })
  })

  it('does not turn backwards-sideways toward a softened target the client already passed', () => {
    const m = spawn('soften_passed_target', 'orc')
    m.position = { x: 10.4, y: 0, z: 0.1 }
    m.rotation = Math.PI / 2
    m.state = 'run'
    monsterManager.updateMonsterFromNetwork(
      m.id,
      { x: 10.0, y: 0, z: 0.0 },
      Math.PI / 2,
      'run',
      { x: 10.3, y: 0, z: 0.0 },
      null
    )
    monsterManager.update(16)
    const updated = monsterManager.monsters.get(m.id)!
    expect(updated.standingStill).toBe(true)
    expect(updated.rotation).toBeCloseTo(Math.PI / 2, 3)
  })
})

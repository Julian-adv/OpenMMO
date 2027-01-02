import { describe, expect, it, vi } from 'vitest'
import { WORLD_MAX_X, WORLD_MIN_X } from '../terrain/world-wrap'

vi.mock('../wasm/onlinerpg_shared', () => ({
  deer_turn: vi.fn(),
  passability_is_movement_blocked: vi.fn(() => false),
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
const { deer_turn, passability_is_movement_blocked } =
  await import('../wasm/onlinerpg_shared')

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

it('only the calling wolf howls and combat interrupts it', () => {
  const caller = spawn('howler', 'wolf')
  const other = spawn('packmate', 'wolf')
  monsterManager.handleWolfHowled(caller.id)
  expect(monsterManager.monsters.get(caller.id)?.howledAt).toBeDefined()
  expect(monsterManager.monsters.get(other.id)?.howledAt).toBeUndefined()
  monsterManager.handleMonsterAttackStarted(caller.id)
  expect(monsterManager.monsters.get(caller.id)?.howledAt).toBeUndefined()
  monsterManager.handleWolfHowled(other.id)
  landHit(other.id)
  expect(monsterManager.monsters.get(other.id)?.howledAt).toBeUndefined()
  monsterManager.remove(caller.id)
  monsterManager.remove(other.id)
})

it.each([
  ['doe', 'walk'],
  ['doe', 'run'],
  ['stag', 'walk'],
  ['stag', 'run'],
] as const)(
  '%s %s follows a circular turn and spends the rest of the step going straight',
  (kind, state) => {
    const radius = state === 'run' ? 1.55 : 0.46
    const speed = state === 'run' ? 5.2 : 1.1
    const id = kind + '_turn_' + state
    const start = spawn(id, kind)
    const target = { x: radius + 5, y: 0, z: radius }
    const turn = new Float32Array([radius, Math.PI / 2])
    vi.mocked(deer_turn).mockReturnValue(turn)
    monsterManager.updateMonsterFromNetwork(
      id,
      start.position,
      0,
      state,
      target
    )
    expect(deer_turn).toHaveBeenLastCalledWith(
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
    expect(out.deerArc).toBeUndefined()
    monsterManager.remove(id)
    vi.mocked(deer_turn).mockReset()
  }
)

it('a countering stag follows the server chase without adding a turn', () => {
  const id = 'stag_counter'
  const stag = spawn(id, 'stag')
  const target = { x: 3, y: 0, z: 0 }
  vi.mocked(deer_turn).mockClear()
  monsterManager.updateMonsterFromNetwork(id, stag.position, 0, 'run', target, {
    player_id: 1,
    stop_range: 1,
  })
  expect(deer_turn).not.toHaveBeenCalled()
  expect(monsterManager.monsters.get(id)!.deerArc).toBeUndefined()
  monsterManager.remove(id)
})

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
  it('lands a blade hit on contact and leaves a missed deer alone', () => {
    const id = 'stag_blade'
    spawn(id, 'stag')
    monsterManager.handleMonsterAttacked(id, 77, false, 0)
    monsterManager.update(monsterManager.monsters.get(id)!.impactDelay!)
    expect(monsterManager.monsters.get(id)).toMatchObject({
      state: 'idle',
      hitCounter: 0,
    })
    monsterManager.handleMonsterAttacked(id, 77, true, 2)
    monsterManager.update(monsterManager.monsters.get(id)!.impactDelay! - 1)
    expect(monsterManager.monsters.get(id)!.state).toBe('idle')
    monsterManager.update(1)
    expect(monsterManager.monsters.get(id)).toMatchObject({
      state: 'hit',
      hitCounter: 1,
    })
    monsterManager.remove(id)
  })

  it.each([
    ['doe', 5.2],
    ['boar', 4],
  ] as const)(
    'lands an arrow after flight without stopping a running %s',
    async (kind, speed) => {
      const items = await import('../data/itemDefs')
      const { remotePlayerManager } = await import('./remotePlayerManager')
      const { PLAYER_RANGED_IMPACT_DELAY_MS } =
        await import('../data/combatTiming')
      const ranged = vi.spyOn(items, 'isRangedWeapon').mockReturnValueOnce(true)
      const shooter = vi
        .spyOn(remotePlayerManager.players, 'get')
        .mockReturnValueOnce({
          position: { x: 0, y: 0, z: -6 },
        } as NonNullable<ReturnType<typeof remotePlayerManager.players.get>>)
      vi.stubGlobal('window', { setTimeout: vi.fn() })
      const id = `${kind}_arrow`
      try {
        const animal = spawn(id, kind)
        monsterManager.handleMonsterAttacked(id, 77, true, 2)
        monsterManager.update(PLAYER_RANGED_IMPACT_DELAY_MS)
        monsterManager.updateMonsterFromNetwork(id, animal.position, 0, 'run', {
          x: 0,
          y: 0,
          z: 10,
        })
        monsterManager.update(199)
        expect(monsterManager.monsters.get(id)!.hitCounter).toBe(0)
        monsterManager.update(1)
        const hit = monsterManager.monsters.get(id)!
        expect(hit).toMatchObject({ state: 'run', hitCounter: 1 })
        expect(hit.position.z).toBeCloseTo(speed * 0.2)
      } finally {
        monsterManager.remove(id)
        shooter.mockRestore()
        ranged.mockRestore()
        vi.unstubAllGlobals()
      }
    }
  )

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
  it('keeps a selected idle target in place on a range resync before the first hit', () => {
    const { id, position } = spawn('selected_idle', 'gnoll')
    const slot = { x: 0.6, y: 0, z: 0 }
    monsterManager.updateMonsterFromNetwork(
      id,
      slot,
      0,
      'idle',
      slot,
      null,
      true
    )
    monsterManager.update(500)
    const held = monsterManager.monsters.get(id)!
    expect(held.position).toEqual(position)
    expect(monsterManager.engagePosition(held, position)).toEqual(slot)
    monsterManager.remove(id)
  })

  it('holds the model through a swing and combat idle but checks reach at the server pose', () => {
    const { id, position } = spawn('short_step', 'gnoll')
    const read = () => monsterManager.monsters.get(id)!
    const slot = { x: 0.6, y: 0, z: 0 }
    monsterManager.updateMonsterFromNetwork(id, slot, 0, 'attack', slot)
    monsterManager.handleMonsterAttackStarted(id, 0, { x: 0, z: 2 })
    monsterManager.update(500)
    expect(read()).toMatchObject({
      state: 'attack',
      attackCounter: 1,
      rotation: 0,
    })
    expect(read().position).toEqual(position)
    expect(monsterManager.engagePosition(read(), position)).toEqual(slot)
    const next = { ...slot, x: 0.3 }
    monsterManager.updateMonsterFromNetwork(id, next, 0, 'idle', next)
    monsterManager.update(500)
    expect(read().position).toEqual(position)
    expect(monsterManager.engagePosition(read(), position)).toEqual(next)
    monsterManager.updateMonsterFromNetwork(id, next, 0, 'walk', {
      ...next,
      x: 4,
    })
    monsterManager.update(100)
    expect(read().position.x).toBeGreaterThan(0)
    expect(monsterManager.engagePosition(read(), position)).toEqual(
      read().position
    )
    monsterManager.remove(id)
  })

  it.each([
    { type: 'orc', step: 0.7702 },
    { type: 'orc_bruiser', step: 0.7702 },
    { type: 'orc_female', step: 0.6895 },
    { type: 'goblin', step: 0.4884 },
    { type: 'goblin_boss', step: 0.4884 * 1.4 },
    { type: 'kobold', step: 0.3846 },
  ])(
    'walks one measured $type step before the queued swing',
    ({ type, step }) => {
      const { id, position } = spawn('step_limit_' + type, type)
      const read = () => monsterManager.monsters.get(id)!
      const sync = (x: number) => {
        const slot = { x, y: 0, z: 0 }
        monsterManager.updateMonsterFromNetwork(id, slot, 0, 'attack', slot)
      }
      for (const x of [0.3, step - 0.01]) {
        sync(x)
        monsterManager.update(400)
        expect(read().position).toEqual(position)
        expect(read().syncCorrection).toBeUndefined()
      }
      sync(step + 0.01)
      monsterManager.handleMonsterAttackStarted(id)
      monsterManager.update(150)
      expect(read().position.x).toBeCloseTo(step / 2, 5)
      expect(read().syncCorrection?.stride).toMatchObject({
        gait: 'walk',
        attackCounter: 0,
      })
      sync(step + 0.01)
      monsterManager.update(151)
      expect(read().position.x).toBeCloseTo(step, 5)
      expect(read().syncCorrection).toBeUndefined()
      expect(read().attackCounter).toBe(1)
      expect(monsterManager.engagePosition(read(), position).x).toBeCloseTo(
        step + 0.01
      )
      monsterManager.remove(id)
    }
  )

  it.each([
    { distance: 0.99, steps: 0 },
    { distance: 1, steps: 1 },
    { distance: 1.5, steps: 1 },
    { distance: 2.5, steps: 2 },
  ])(
    'takes $steps whole metre steps for a $distance m combat offset',
    ({ distance, steps }) => {
      const { id, position } = spawn('whole_steps', 'troll')
      const slot = { x: distance, y: 0, z: 0 }
      const read = () => monsterManager.monsters.get(id)!
      const sync = () =>
        monsterManager.updateMonsterFromNetwork(
          id,
          { ...slot },
          0,
          'attack',
          slot
        )
      sync()
      monsterManager.handleMonsterAttackStarted(id, 0, { x: distance, z: 1 })
      for (let i = 0; i < 30; i++) {
        sync()
        expect(monsterManager.engagePosition(read(), position)).toEqual(slot)
        monsterManager.update(1000 / 60)
      }
      expect(read().syncCorrection).toBeUndefined()
      expect(read().position.x).toBeCloseTo(steps, 6)
      expect(read().rotation).toBeCloseTo(Math.atan2(distance - steps, 1))
      expect(read().attackCounter).toBe(1)
      monsterManager.remove(id)
    }
  )

  it('keeps the diagonal heading across the seam and replans for a new slot', () => {
    const m = spawn('diagonal_steps', 'troll')
    m.position.x = WORLD_MAX_X - 0.3
    const slot = { x: WORLD_MIN_X + 0.6, y: 0, z: 1.2 }
    monsterManager.updateMonsterFromNetwork(m.id, slot, 0, 'attack', slot)
    monsterManager.update(300)
    const read = () => monsterManager.monsters.get(m.id)!
    expect(read().position.x).toBeCloseTo(WORLD_MIN_X + 0.3)
    expect(read().position.z).toBeCloseTo(0.8)
    const next = { ...slot, x: WORLD_MIN_X + 0.3, z: 2.3 }
    monsterManager.updateMonsterFromNetwork(m.id, next, 0, 'attack', next)
    monsterManager.update(300)
    expect(read().position.z).toBeCloseTo(1.8)
    expect(read().serverCombatPosition).toEqual(next)
    monsterManager.remove(m.id)
  })

  it('cancels a pending correction on a nearby hit and waits for contact in place', () => {
    const { id, position } = spawn('short_hit', 'gnoll')
    const read = () => monsterManager.monsters.get(id)!
    const far = { x: 2, y: 0, z: 0 }
    const near = { x: 0.3, y: 0, z: 0 }
    monsterManager.updateMonsterFromNetwork(id, far, 0, 'run', far)
    expect(read().syncCorrection?.stride).toBeDefined()
    monsterManager.handleStruck(id, 42, 1, 540)
    monsterManager.updateMonsterFromNetwork(id, near, 0, 'hit', near)
    monsterManager.update(539)
    expect(read().syncCorrection).toBeUndefined()
    expect(read().position).toEqual(position)
    expect(read().state).not.toBe('hit')
    monsterManager.update(1)
    expect(read().state).toBe('hit')
    expect(read().position).toEqual(position)
    monsterManager.remove(id)
  })

  it('runs whole steps toward the attack slot without consuming the first swing', () => {
    const { id } = spawn('late_slot', 'gnoll')
    const slot = { x: 3, y: 0, z: 0 }
    const read = () => monsterManager.monsters.get(id)!
    const sync = () =>
      monsterManager.updateMonsterFromNetwork(id, slot, 0, 'attack', slot)
    sync()
    expect(read().position.x).toBe(0)
    monsterManager.handleMonsterAttackStarted(id, 0, { x: 3, z: 1 })
    for (let i = 0; i < 60 && read().syncCorrection; i++) {
      const before = read().position.x
      if (i === 8) sync()
      expect(read().syncCorrection?.stride).toMatchObject({
        gait: 'run',
        rotation: Math.PI / 2,
        attackCounter: 0,
      })
      monsterManager.update(1000 / 60)
      expect(read().position.x).toBeGreaterThan(before)
      expect(read().position.x - before).toBeLessThan(0.14)
    }
    expect(read().syncCorrection).toBeUndefined()
    expect(read()).toMatchObject({
      state: 'attack',
      attackCounter: 1,
    })
    const endX = 3 * 0.77475
    expect(read().position.x).toBeCloseTo(endX)
    expect(read().rotation).toBeCloseTo(Math.atan2(3 - endX, 1))
    expect(read().serverCombatPosition).toEqual(slot)
    monsterManager.remove(id)
  })

  it('walks a small idle correction across the seam and stops at the new pose', () => {
    const m = spawn('walk_correction', 'gnoll')
    m.position.x = WORLD_MAX_X - 0.3
    const end = { x: WORLD_MIN_X + 0.3, y: 0, z: 0 }
    monsterManager.updateMonsterFromNetwork(m.id, end, 0, 'idle', end)
    expect(m.syncCorrection?.stride?.gait).toBe('walk')
    monsterManager.update(100)
    expect(monsterManager.monsters.get(m.id)!.position.x).toBeCloseTo(
      WORLD_MAX_X - 0.15
    )
    monsterManager.update(350)
    const after = monsterManager.monsters.get(m.id)!
    expect(after.position.x).toBeCloseTo(end.x)
    expect(after.syncCorrection).toBeUndefined()
    monsterManager.remove(m.id)
  })

  it('takes a large running update in stride and never slides a corpse', () => {
    const m = spawn('late_runner', 'orc')
    const hint = { x: 3, y: 0, z: 0 }
    monsterManager.updateMonsterFromNetwork(m.id, hint, 0, 'run', {
      ...hint,
      x: 8,
    })
    monsterManager.update(16)
    const at = monsterManager.monsters.get(m.id)!.position.x
    expect(at).toBeGreaterThan(0)
    expect(at).toBeLessThan(0.12)
    monsterManager.handleMonsterDead(m.id)
    monsterManager.update(200)
    expect(monsterManager.monsters.get(m.id)!.position.x).toBe(at)
    monsterManager.remove(m.id)
  })

  it('finishes the approach before the delayed flinch without changing the impact time', () => {
    const m = spawn('late_flinch', 'gnoll')
    const slot = { x: 3, y: 0, z: 0 }
    monsterManager.handleStruck(m.id, 42, 1, 540)
    monsterManager.updateMonsterFromNetwork(m.id, slot, 0, 'hit', slot)
    const read = () => monsterManager.monsters.get(m.id)!
    expect(read().syncCorrection?.stride?.gait).toBe('run')
    monsterManager.update(539)
    expect(read().position.x).toBeCloseTo(3 * 0.77475)
    expect(read().state).not.toBe('hit')
    monsterManager.update(1)
    expect(read().state).toBe('hit')
    monsterManager.remove(m.id)
  })

  it('does not run through a wall or across a teleport', () => {
    const m = spawn('blocked_correction', 'orc')
    vi.mocked(passability_is_movement_blocked).mockReturnValueOnce(true)
    for (const x of [3, 30]) {
      const pose = { x, y: 0, z: 0 }
      monsterManager.updateMonsterFromNetwork(m.id, pose, 0, 'idle', pose)
      const after = monsterManager.monsters.get(m.id)!
      expect(after.syncCorrection).toBeUndefined()
      expect(after.position).toEqual(pose)
    }
    monsterManager.remove(m.id)
  })

  async function withCurrentPlayer(
    x: number,
    z: number,
    fn: (position: { x: number; z: number }) => void
  ) {
    const { gameStore } = await import('../stores/gameStore')
    const THREE = await import('three')
    const position = new THREE.Vector3(x, 0, z)
    gameStore.update((s) => ({
      ...s,
      currentPlayer: {
        id: 42,
        name: 'Hero',
        position,
        rotation: 0,
        level: 1,
        health: 100,
        maxHealth: 100,
        characterClass: 'knight',
        gender: 'male',
      },
    }))
    try {
      fn(position)
    } finally {
      gameStore.update((s) => ({ ...s, currentPlayer: null }))
    }
  }

  describe.each([
    { kind: 'boar', speed: 4, stopRange: 0.91 },
    { kind: 'wolf', speed: 3.6, stopRange: 0.97 },
    { kind: 'orc', speed: 4.5, stopRange: 1.15 },
    { kind: 'skeleton', speed: 3, stopRange: 0.91 },
  ])('$kind pursuit', ({ kind, speed, stopRange }) => {
    it.each([
      { runnerX: 3.8, waypoint: { x: 0.65, y: 0, z: 0.25 } },
      { runnerX: 3, waypoint: { x: 1, y: 0, z: 0 } },
    ])(
      'keeps chasing past $waypoint without doubling back on a late sync',
      async ({ runnerX, waypoint }) => {
        await withCurrentPlayer(runnerX, 0, (player) => {
          const { id, position } = spawn(`${kind}_pursuit`, kind)
          try {
            monsterManager.updateMonsterFromNetwork(
              id,
              position,
              Math.PI / 2,
              'run',
              waypoint,
              { player_id: 42, stop_range: stopRange }
            )
            let last = 0
            for (let frame = 1; frame <= 60; frame++) {
              player.x += 5 / 60
              monsterManager.update(1000 / 60)
              const animal = monsterManager.monsters.get(id)!
              expect(animal.rotation).toBeCloseTo(Math.PI / 2)
              expect(animal.position.z).toBeCloseTo(0)
              if (frame <= 30)
                expect(animal.position.x).toBeCloseTo((frame * speed) / 60)
              expect(animal.position.x).toBeGreaterThanOrEqual(last)
              last = animal.position.x
            }
          } finally {
            monsterManager.remove(id)
          }
        })
      }
    )

    it('absorbs alternating slot offsets along the chase without sliding sideways', async () => {
      await withCurrentPlayer(4.8, 6.4, () => {
        const { id } = spawn(`${kind}_slots`, kind)
        try {
          for (const side of [0.45, -0.45]) {
            const along = side > 0 ? 0.2 : -0.2
            const p = monsterManager.monsters.get(id)!.position
            monsterManager.updateMonsterFromNetwork(
              id,
              {
                x: p.x + along * 0.6 + side * 0.8,
                y: 0,
                z: p.z + along * 0.8 - side * 0.6,
              },
              0,
              'run',
              { x: p.x + 2.4, y: 0, z: p.z + 3.2 },
              { player_id: 42, stop_range: stopRange }
            )
            for (let i = 0; i < 30; i++) {
              monsterManager.update(1000 / 60)
              const animal = monsterManager.monsters.get(id)!
              const travel = ((speed * 0.5 + along) * (i + 1)) / 30
              expect(animal.position.x).toBeCloseTo(p.x + travel * 0.6, 5)
              expect(
                animal.position.x * 0.8 - animal.position.z * 0.6
              ).toBeCloseTo(0, 5)
              expect(animal.rotation).toBeCloseTo(Math.atan2(0.6, 0.8), 5)
            }
          }
        } finally {
          monsterManager.remove(id)
        }
      })
    })

    it('keeps the server route and correction when a wall blocks direct pursuit', async () => {
      await withCurrentPlayer(4, 0, () => {
        const { id } = spawn(`${kind}_wall`, kind)
        vi.mocked(passability_is_movement_blocked).mockReturnValue(true)
        try {
          monsterManager.updateMonsterFromNetwork(
            id,
            { x: 0, y: 0, z: 0.25 },
            0,
            'run',
            { x: 0, y: 0, z: 1.5 },
            { player_id: 42, stop_range: stopRange }
          )
          monsterManager.update(200)
          const { position } = monsterManager.monsters.get(id)!
          expect(position.x).toBe(0)
          expect(position.z).toBeCloseTo(0.25 + speed * 0.2, 5)
        } finally {
          vi.mocked(passability_is_movement_blocked).mockReturnValue(false)
          monsterManager.remove(id)
        }
      })
    })
  })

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
    await withCurrentPlayer(10, 0, (player) => {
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
      monsterManager.update(200)
      expect(monsterManager.monsters.get(m.id)!.position.x).toBe(8.8)
      player.x += 2
      monsterManager.update(100)
      const resumed = monsterManager.monsters.get(m.id)!
      expect(resumed.position.x).toBeGreaterThan(8.8)
      expect(resumed.serverCombatPosition).toBeUndefined()
      monsterManager.remove(m.id)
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

  it('keeps a stopped combat monster planted on sub-step chase or idle offsets instead of sliding', async () => {
    await withCurrentPlayer(1.5, 0, (player) => {
      const m = spawn('no_substep_slide', 'orc')
      try {
        m.state = 'run'
        monsterManager.updateMonsterFromNetwork(
          m.id,
          { x: 0.15, y: 0, z: 0 },
          Math.PI / 2,
          'idle',
          { x: 0.15, y: 0, z: 0 }
        )
        monsterManager.update(200)
        expect(monsterManager.monsters.get(m.id)!.position.x).toBe(0)
        expect(
          monsterManager.monsters.get(m.id)!.syncCorrection
        ).toBeUndefined()

        monsterManager.updateMonsterFromNetwork(
          m.id,
          { x: 0.15, y: 0, z: 0 },
          Math.PI / 2,
          'run',
          { x: 0.35, y: 0, z: 0 },
          { player_id: 42, stop_range: 1.15 }
        )
        monsterManager.update(200)
        const held = monsterManager.monsters.get(m.id)!
        expect(held.standingStill).toBe(true)
        expect(held.position.x).toBe(0)
        expect(
          monsterManager.engagePosition(held, { x: 1.5, y: 0, z: 0 }).x
        ).toBeCloseTo(0.15)

        player.x = 2.5
        monsterManager.update(100)
        expect(monsterManager.monsters.get(m.id)!.position.x).toBeGreaterThan(0)
      } finally {
        monsterManager.remove(m.id)
      }
    })
  })
})

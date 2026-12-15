import { describe, expect, it, vi } from 'vitest'

vi.mock('../wasm/onlinerpg_shared', () => ({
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

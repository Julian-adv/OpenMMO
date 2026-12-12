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
  playSwordHitSound: vi.fn(),
  playSwordMissSound: vi.fn(),
}))

const { monsterManager } = await import('./monsterManager')

function spawn(id: string, type: string) {
  monsterManager.spawnWithId({
    id,
    monster_type: type,
    position: { x: 0, y: 0, z: 0 },
    rotation: 0,
    state: 'idle',
    health: 100,
    max_health: 100,
    floor_level: 0,
  } as never)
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

import { readFileSync } from 'node:fs'
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest'
import { initSharedWasm } from '../utils/ability.fixture'
import { monsterManager } from '../managers/monsterManager'
import { sfxMuted } from '../managers/sfxManager'
import { combatHandlers } from './handlers/combat'
import type { HandlerContext } from './handlers/context'

vi.mock('./handlers/audio', () => ({ listenerGain: () => 0.5 }))

const played: TestAudio[] = []
class TestAudio {
  volume = 1
  playbackRate = 1
  constructor(readonly url: string) {}
  load() {}
  async play() {
    played.push(this)
  }
  pause() {}
}

beforeAll(initSharedWasm)
beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('Audio', TestAudio)
  vi.stubGlobal('window', { setTimeout })
  played.length = 0
})
afterEach(() => {
  monsterManager.remove('attacker')
  sfxMuted.set(false)
  vi.unstubAllGlobals()
  vi.useRealTimers()
})

function attack(type: string, hit = false, ranged = false) {
  monsterManager.spawnWithId({
    id: 'attacker',
    monster_type: type,
    position: { x: 0, y: 0, z: 0 },
    rotation: 0,
    state: 'idle',
    health: 100,
    max_health: 100,
    floor_level: 0,
  })
  combatHandlers.MonsterAttackedPlayer(
    {
      monster_id: 'attacker',
      player_id: 123,
      damage: hit ? 1 : 0,
      current_health: 10,
      roll: 2,
      hit,
      ranged,
    },
    {} as HandlerContext
  )
}

it.each(['wolf', 'fox', 'boar', 'bear', 'crocodile'])(
  'plays only the %s miss clip at impact',
  (kind) => {
    attack(kind)
    const delay = monsterManager.getMonsterAttackDamageTextDelayMs('attacker')
    vi.advanceTimersByTime(delay - 1)
    expect(played).toHaveLength(0)
    vi.advanceTimersByTime(1)
    expect(played).toHaveLength(1)
    expect(played[0].url).toBe(`/sounds/${kind}-miss.ogg`)
    expect(
      readFileSync(new URL(`../../../public${played[0].url}`, import.meta.url))
        .length
    ).toBeGreaterThan(0)
    expect(played[0].volume).toBeCloseTo(0.1)
    expect(played[0].playbackRate).toBeGreaterThanOrEqual(0.95)
    expect(played[0].playbackRate).toBeLessThanOrEqual(1.05)
  }
)

it.each([
  ['wolf', true, false, []],
  ['wolf', false, true, []],
  ['stag', false, false, []],
  ['doe', false, false, []],
  ['rabbit', false, false, []],
  ['terraclash', false, false, []],
  ['goblin', false, false, ['/sounds/sword-miss3.ogg']],
] as const)('%s hit=%s ranged=%s', (type, hit, ranged, expected) => {
  attack(type, hit, ranged)
  vi.runOnlyPendingTimers()
  expect(played.map((audio) => audio.url)).toEqual(expected)
})

it('respects mute between the windup and the miss', () => {
  attack('wolf')
  sfxMuted.set(true)
  vi.runOnlyPendingTimers()
  expect(played).toHaveLength(0)
})

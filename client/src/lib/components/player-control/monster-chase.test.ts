import { describe, expect, it } from 'vitest'
import { MonsterChase } from './monster-chase'

const from = { x: 0, y: 0, z: 0 }
const aim = { ...from, x: 8 }

function setup() {
  const chase = new MonsterChase()
  return (
    now: number,
    options: Partial<Parameters<typeof chase.plan>[0]> = {}
  ) =>
    chase.plan({
      monsterId: 'm1',
      from,
      aim,
      stopRange: 1.75,
      active: true,
      routeQuality: () => 'found',
      lineBlocked: () => false,
      now,
      ...options,
    })
}

describe('monster chase', () => {
  it('recovers a silent movement request even when the monster never moves', () => {
    const plan = setup()
    expect(plan(0)).toMatchObject({ kind: 'move', target: aim })
    expect(plan(200).kind).toBe('wait')
    expect(plan(1100)).toMatchObject({
      kind: 'move',
      target: { ...aim, x: 6.25 },
      stopRange: 1.25,
    })
  })

  it('keeps a progressing path, then retries if the player stops mid-chase', () => {
    const plan = setup()
    plan(0)
    const moved = { from: { ...from, x: 3 } }
    expect(plan(1000, moved).kind).toBe('wait')
    expect(plan(1500, moved).kind).toBe('wait')
    expect(plan(2100, moved).kind).toBe('move')
  })

  it('retargets a walking gnoll before the runner reaches its old position', () => {
    const plan = setup()
    plan(0, { aim: { ...aim, x: 9.15 } })
    const walking = { ...aim, x: 8.71, z: 1.43 }
    expect(
      plan(1000, { from: { ...from, x: 4.45 }, aim: walking })
    ).toMatchObject({ kind: 'move', target: walking, stopRange: 1.75 })
  })

  it('does not let a previous goal suppress a different monster or a moved target', () => {
    const plan = setup()
    plan(0)
    expect(plan(100, { monsterId: 'm2' }).kind).toBe('move')
    const moved = { ...aim, x: 10 }
    expect(plan(200, { monsterId: 'm2', aim: moved })).toMatchObject({
      kind: 'move',
      target: moved,
    })
  })

  it('walks into reach from a clear side when the target cell and near side are blocked', () => {
    const plan = setup()
    const result = plan(0, {
      routeQuality: (p) => (p.x === aim.x ? 'none' : 'found'),
      lineBlocked: (p) => p.z <= 0,
    })
    expect(result.kind).toBe('move')
    if (result.kind !== 'move') return
    expect(result.target.z).toBeGreaterThan(0)
    expect(Math.hypot(result.target.x - aim.x, result.target.z)).toBeCloseTo(
      1.75
    )
  })

  it('keeps rapid clicks from restarting a search or spending all retries', () => {
    const plan = setup()
    plan(0)
    for (let now = 10; now < 350; now += 10)
      expect(plan(now, { active: false }).kind).toBe('wait')
    expect(plan(350, { active: false }).kind).toBe('move')
  })

  it('tries different approaches after blocked stops, then allows a fresh click', () => {
    const plan = setup()
    const stopped = { active: false }
    const goals = new Set<string>()
    for (let i = 0; i < 4; i++) {
      const result = plan(i * 1000, stopped)
      expect(result.kind).toBe('move')
      if (result.kind === 'move') goals.add(JSON.stringify(result.target))
    }
    expect(goals.size).toBe(4)
    expect(plan(4000, stopped).kind).toBe('blocked')
    expect(plan(5000, stopped)).toMatchObject({ kind: 'move', target: aim })
  })
})

import { describe, expect, it, vi } from 'vitest'
import { WORLD_MAX_X, WORLD_MIN_X } from '../terrain/world-wrap'
import { CombatController, type MonsterInfo } from './combatController'

vi.mock('./bgmManager', () => ({
  startBattleMusic: vi.fn(),
  stopBattleMusic: vi.fn(),
}))

describe('CombatController', () => {
  it('faces the visible monster when its server position is just inside reach', () => {
    const controller = new CombatController()
    controller.beginCombat('m1', true)
    const position = { x: 0, y: 0, z: 2.2 }
    const serverCombatPosition = { x: 0.3, y: 0, z: 1.9 }
    const result = controller.update(
      16,
      { x: 0, y: 0, z: 0 },
      { state: 'attack', position, serverCombatPosition },
      serverCombatPosition,
      false,
      1500,
      'attack',
      false,
      2
    )
    expect(result).toEqual({ action: 'attacking', rotation: 0 })
  })

  it('uses a hovered ability target without starting an attack or chase', () => {
    const controller = new CombatController()
    const target = controller.getAbilityTarget('hovered', () => ({
      state: 'idle',
      health: 10,
    }))
    expect(target).toBe('hovered')
    expect(controller.targetMonsterId).toBeNull()
    expect(controller.attackCounter).toBe(0)
    for (const distance of [2, 20]) {
      expect(
        controller.update(
          1500,
          { x: 0, y: 0, z: 0 },
          { state: 'idle' },
          { x: distance, y: 0, z: 0 },
          false,
          1500,
          'idle',
          false,
          10
        )
      ).toEqual({ action: 'none' })
    }
  })

  it('uses the hovered target ahead of the selected target without changing combat', () => {
    const controller = new CombatController()
    controller.beginCombat('selected', true)
    expect(
      controller.getAbilityTarget('hovered', () => ({ state: 'idle' }))
    ).toBe('hovered')
    expect(controller.targetMonsterId).toBe('selected')
    expect(controller.attackCounter).toBe(0)
    expect(controller.getAbilityTarget(null, () => ({ state: 'idle' }))).toBe(
      'selected'
    )
  })

  it.each<MonsterInfo | undefined>([
    undefined,
    { state: 'dead' },
    { state: 'hit', isDeadPending: true },
    { state: 'idle', health: 0 },
  ])('ignores unavailable or dying ability targets: %j', (invalid) => {
    const controller = new CombatController()
    controller.beginCombat('selected', true)
    expect(
      controller.getAbilityTarget('hovered', (id) =>
        id === 'selected' ? invalid : { state: 'idle', health: 10 }
      )
    ).toBe('hovered')
    expect(controller.getAbilityTarget('hovered', () => invalid)).toBeNull()
    expect(
      controller.getAbilityTarget('hovered', (id) =>
        id === 'hovered' ? invalid : { state: 'idle', health: 10 }
      )
    ).toBe('selected')
    controller.cancelCombat()
    expect(
      controller.getAbilityTarget(null, () => ({ state: 'idle' }))
    ).toBeNull()
  })

  it('re-approaches instead of starting a new attack cycle after the target flees out of range', () => {
    const controller = new CombatController()
    controller.beginCombat('m1', true)

    const result = controller.update(
      1500,
      { x: 0, y: 0, z: 0 },
      { state: 'run' },
      { x: 3.5, y: 0, z: 0 },
      false,
      1500,
      'attack',
      false,
      2
    )

    expect(result).toEqual({
      action: 'chasing',
      newTarget: { x: 3.5, y: 0, z: 0 },
    })
    expect(controller.isInCombat).toBe(true)
  })

  it('re-approaches when the target is outside player reach but still near monster reach', () => {
    const controller = new CombatController()
    controller.beginCombat('m1', true)

    const result = controller.update(
      1500,
      { x: 0, y: 0, z: 0 },
      { state: 'attack' },
      { x: 2.5, y: 0, z: 0 },
      false,
      1500,
      'attack',
      false,
      2
    )

    expect(result).toEqual({
      action: 'chasing',
      newTarget: { x: 2.5, y: 0, z: 0 },
    })
    expect(controller.isInCombat).toBe(true)
  })

  it('plays a confirmed server attack when the target is still in range', () => {
    const controller = new CombatController()
    controller.beginCombat('m1', true)
    controller.attackConfirmed('m1')

    const result = controller.update(
      1500,
      { x: 0, y: 0, z: 0 },
      { state: 'idle' },
      { x: 1.5, y: 0, z: 0 },
      false,
      1500,
      'attack',
      false,
      2
    )

    expect(result).toEqual({ action: 'attack_cycle', rotation: Math.PI / 2 })
  })

  it('re-approaches when a wall stands between us and a target in reach', () => {
    const controller = new CombatController()
    controller.beginCombat('m1', true)

    const result = controller.update(
      1500,
      { x: 0, y: 0, z: 0 },
      { state: 'idle' },
      { x: 1.5, y: 0, z: 0 },
      false,
      1500,
      'attack',
      true,
      2
    )

    expect(result).toEqual({
      action: 'chasing',
      newTarget: { x: 1.5, y: 0, z: 0 },
    })
  })

  describe('server-driven attacks', () => {
    const player = { x: 0, y: 0, z: 0 }
    const monster = { x: 1.5, y: 0, z: 0 }
    const attacking = () => {
      const controller = new CombatController()
      const stop = vi.fn()
      controller.attackStopRequested.on(stop)
      controller.beginCombat('m1', true)
      return { controller, stop }
    }
    const tick = (
      controller: CombatController,
      deltaTime = 16,
      monsterPos = monster,
      { moving = false, blocked = false, chaseStopLead = 0 } = {}
    ) =>
      controller.update(
        deltaTime,
        player,
        { state: 'idle' },
        monsterPos,
        moving,
        1533,
        moving ? 'run' : 'attack',
        blocked,
        2,
        chaseStopLead
      )

    it('sends one start request under repeated clicks and never schedules its own swings', () => {
      const controller = new CombatController()
      let starts = 0
      for (let frame = 0; frame < 400; frame++) {
        if (controller.beginCombat('m1', true).startRequested) starts++
        expect(tick(controller).action).toBe('attacking')
      }
      expect(starts).toBe(1)
      expect(controller.attackCounter).toBe(0)
    })

    it('rechecks range and obstacles when the same monster is clicked again', () => {
      const { controller } = attacking()
      expect(controller.clickAction('m1', 1.5, false, 2, 1533)).toBe('keep')
      expect(controller.clickAction('m1', 6, false, 2, 1533)).toBe('chase')
      expect(controller.clickAction('m1', 1.5, true, 2, 1533)).toBe('chase')
      expect(controller.clickAction('m2', 1.5, false, 2, 1533)).toBe('attack')
    })

    it('lets a click restart a silent attack without duplicating an active swing', () => {
      const { controller } = attacking()
      const click = () => controller.clickAction('m1', 1.5, false, 2, 1533)
      tick(controller, 1600)
      expect(click()).toBe('keep')
      tick(controller, 1000)
      expect(click()).toBe('restart')
      controller.restartCombat('m1')
      expect(click()).toBe('keep')
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      expect(controller.clickAction('m1', 4, false, 2, 1533)).toBe('keep')
    })

    it('advances the animation only for confirmed server attacks', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', true)
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      expect(controller.attackCounter).toBe(1)
      expect(tick(controller, 5000).action).toBe('attacking')
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      expect(controller.attackCounter).toBe(2)
    })

    it('gives consecutive opening swings distinct animation keys even without an idle frame', () => {
      const { controller } = attacking()
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      const first = controller.attackCounter
      expect(controller.beginCombat('m2', true).attackCounter).toBe(0)
      controller.attackConfirmed('m2')
      expect(tick(controller).action).toBe('attack_cycle')
      expect(controller.attackCounter).toBeGreaterThan(first)
    })

    it('finishes a confirmed killing swing when the server stops before the next frame', () => {
      const { controller, stop } = attacking()
      controller.attackConfirmed('m1')
      controller.attackStopped('m1', controller.attackRequestId)
      const frame = (ms: number) =>
        controller.update(
          ms,
          player,
          { state: 'dead' },
          monster,
          false,
          1533,
          'attack',
          false,
          2
        ).action
      expect(frame(16)).toBe('attack_cycle')
      expect(frame(540)).toBe('attacking')
      expect(frame(1000)).toBe('idle')
      expect(frame(16)).toBe('none')
      expect(stop).not.toHaveBeenCalled()
    })

    it('restarts the request so the stop for the replaced one is ignored', () => {
      const { controller, stop } = attacking()
      const replaced = controller.attackRequestId
      expect(controller.restartCombat('m1').startRequested).toBe(true)
      expect(controller.attackRequestId).not.toBe(replaced)
      controller.attackStopped('m1', replaced)
      controller.attackConfirmed('m1')
      expect(stop).not.toHaveBeenCalled()
      expect(tick(controller).action).toBe('attack_cycle')
    })

    it('stops the server attack once when combat is cancelled', () => {
      const { controller, stop } = attacking()
      const requestId = controller.attackRequestId
      controller.cancelCombat()
      controller.cancelCombat()
      expect(stop).toHaveBeenCalledExactlyOnceWith(requestId)
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('none')
    })

    it('clears combat for movement without a stop request or a late idle transition', () => {
      const { controller, stop } = attacking()
      const requestId = controller.attackRequestId
      controller.attackConfirmed('m1')
      controller.cancelCombat({ notifyServer: false })
      controller.attackStopped('m1', requestId)
      controller.attackConfirmed('m1')
      expect(stop).not.toHaveBeenCalled()
      expect(controller.targetMonsterId).toBeNull()
      expect(controller.attackCounter).toBe(0)
      expect(tick(controller).action).toBe('none')
    })

    it('keeps the chase target and lets movement stop the server attack', () => {
      const { controller, stop } = attacking()
      expect(tick(controller, 16, { x: 4, y: 0, z: 0 }).action).toBe('chasing')
      expect(stop).not.toHaveBeenCalled()
      expect(controller.attackRequested).toBe(false)
      expect(controller.targetMonsterId).toBe('m1')
      controller.attackStopped('m1', controller.attackRequestId)
      expect(controller.targetMonsterId).toBe('m1')
      expect(controller.beginCombat('m1', true).startRequested).toBe(true)
    })

    const reject = (controller: CombatController, reason = 'out_of_range') => {
      controller.attackRejected('m1', reason)
      controller.attackStopped('m1', controller.attackRequestId)
    }

    it('ends the chase when the server rejects and stops its attack', () => {
      const { controller } = attacking()
      expect(tick(controller, 16, { x: 4, y: 0, z: 0 }).action).toBe('chasing')
      reject(controller, 'invalid_target')
      expect(tick(controller).action).toBe('idle')
      expect(controller.targetMonsterId).toBeNull()
    })

    it('chases a target the server found out of range and swings from closer', () => {
      const { controller } = attacking()
      reject(controller)
      expect(tick(controller)).toEqual({
        action: 'chasing',
        newTarget: monster,
      })
      expect(controller.targetMonsterId).toBe('m1')
      const closer = (x: number) =>
        tick(controller, 16, { x, y: 0, z: 0 }, { moving: true }).action
      expect(closer(1.8)).toBe('chasing')
      expect(closer(1.4)).toBe('reached_attack_range')
      expect(controller.beginCombat('m1', true).startRequested).toBe(true)
    })

    it('stops when its own view shows a wall behind the rejection', () => {
      const { controller } = attacking()
      reject(controller)
      expect(tick(controller, 16, monster, { blocked: true }).action).toBe(
        'idle'
      )
      expect(controller.targetMonsterId).toBeNull()
    })

    it('gives up after repeated range rejections until a swing lands', () => {
      const { controller } = attacking()
      for (let retry = 0; retry < 2; retry++) {
        reject(controller)
        expect(tick(controller).action).toBe('chasing')
        controller.beginCombat('m1', true)
      }
      reject(controller)
      expect(tick(controller).action).toBe('idle')

      controller.beginCombat('m1', true)
      reject(controller)
      expect(tick(controller).action).toBe('chasing')
      controller.beginCombat('m1', true)
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      reject(controller)
      expect(tick(controller, 2000).action).toBe('attacking')
      expect(tick(controller).action).toBe('chasing')
      controller.beginCombat('m1', true)
      reject(controller)
      expect(tick(controller).action).toBe('chasing')
    })

    it('lets movement stop the old attack when chasing a different monster', () => {
      const { controller, stop } = attacking()
      const requestId = controller.attackRequestId
      expect(controller.beginCombat('m2', false).startRequested).toBe(false)
      controller.attackStopped('m1', requestId)
      expect(stop).not.toHaveBeenCalled()
      expect(controller.targetMonsterId).toBe('m2')
      expect(controller.beginCombat('m2', true).startRequested).toBe(true)
    })

    it('returns to idle after the server stops the current request', () => {
      const { controller, stop } = attacking()
      controller.attackStopped('m1', controller.attackRequestId)
      expect(tick(controller).action).toBe('idle')
      expect(tick(controller).action).toBe('none')
      expect(stop).not.toHaveBeenCalled()
    })

    it('ignores an old stop after restarting combat with the same monster', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', true)
      const oldRequest = controller.attackRequestId
      controller.cancelCombat()
      controller.beginCombat('m1', true)
      controller.attackStopped('m1', oldRequest)
      expect(controller.attackRequested).toBe(true)
    })

    it('ignores confirmations and stops for a previous target', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', true)
      const requestId = controller.attackRequestId
      controller.beginCombat('m2', true)
      controller.attackConfirmed('m1')
      controller.attackStopped('m1', requestId)
      expect(controller.attackCounter).toBe(0)
      expect(controller.targetMonsterId).toBe('m2')
    })

    it('cancels combat immediately when a chased target is pending death', () => {
      const { controller, stop } = attacking()
      const res = controller.update(
        16,
        player,
        { state: 'hit', isDeadPending: true },
        { x: 4, y: 0, z: 0 },
        true,
        1533,
        'run',
        false,
        2
      )
      expect(res).toEqual({ action: 'idle' })
      expect(controller.isInCombat).toBe(false)
      expect(stop).toHaveBeenCalledTimes(1)
    })

    it('finishes an in-progress killing swing before cancelling a pending-death target', () => {
      const { controller } = attacking()
      controller.attackConfirmed('m1')
      const dying = { state: 'hit', isDeadPending: true }
      expect(
        controller.update(
          16,
          player,
          dying,
          monster,
          false,
          1533,
          'attack',
          false,
          2
        )
      ).toEqual({ action: 'attack_cycle', rotation: Math.PI / 2 })
      expect(
        controller.update(
          1000,
          player,
          dying,
          monster,
          false,
          1533,
          'attack',
          false,
          2
        ).action
      ).toBe('attacking')
      expect(
        controller.update(
          600,
          player,
          dying,
          monster,
          false,
          1533,
          'attack',
          false,
          2
        )
      ).toEqual({ action: 'idle' })
      expect(controller.isInCombat).toBe(false)
    })

    it.each([{ state: 'dead' }, { state: 'hit', isDeadPending: true }])(
      'does not chase a killing blow target beyond reach at cooldown expiry: %j',
      (dying) => {
        const { controller } = attacking()
        controller.attackConfirmed('m1')
        expect(tick(controller).action).toBe('attack_cycle')
        expect(
          controller.update(
            1520,
            player,
            dying,
            { ...monster, x: 2.9 },
            false,
            1533,
            'attack',
            false,
            2
          ).action
        ).toBe('idle')
        expect(controller.isInCombat).toBe(false)
      }
    )

    it('keeps closing after an early stop falls short, even before the new path arrives', () => {
      const controller = new CombatController()
      const target = { ...monster, x: 2.3 }
      const approach = { moving: true, chaseStopLead: 0.4 }
      controller.beginCombat('m1', false)
      expect(tick(controller, 16, target, approach).action).toBe(
        'reached_attack_range'
      )
      controller.beginCombat('m1', true)
      expect(tick(controller, 400, target).action).toBe('chasing')
      for (const x of [2.3, 2.3, 2.2, 2.1]) {
        expect(tick(controller, 16, { ...target, x }, approach).action).toBe(
          'chasing'
        )
      }
      expect(tick(controller, 16, { ...target, x: 2 }, approach).action).toBe(
        'reached_attack_range'
      )
    })

    it('waits for a new swing after chasing the same monster again', () => {
      const { controller } = attacking()
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
      expect(tick(controller, 1600, { ...monster, x: 3 }).action).toBe(
        'chasing'
      )
      expect(tick(controller, 16, monster, { moving: true }).action).toBe(
        'reached_attack_range'
      )
      expect(controller.beginCombat('m1', true)).toEqual({
        startRequested: true,
        attackCounter: 0,
      })
      controller.attackConfirmed('m1')
      expect(tick(controller).action).toBe('attack_cycle')
    })

    it('reaches and faces a monster across the world seam', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', false)
      const update = () =>
        controller.update(
          16,
          { ...player, x: WORLD_MAX_X - 0.75 },
          { state: 'idle' },
          { ...monster, x: WORLD_MIN_X + 0.75 },
          false,
          1533,
          'idle',
          false,
          2
        )
      expect(update().action).toBe('reached_attack_range')
      controller.beginCombat('m1', true)
      expect(update()).toEqual({ action: 'attacking', rotation: Math.PI / 2 })
    })

    it('stops earlier when chasing head-on but drops the lead after a range rejection', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', false)
      expect(
        tick(
          controller,
          16,
          { x: 2.3, y: 0, z: 0 },
          { moving: true, chaseStopLead: 0.4 }
        )
      ).toEqual({ action: 'reached_attack_range' })

      controller.beginCombat('m1', true)
      reject(controller)
      expect(tick(controller).action).toBe('chasing')
      expect(
        tick(
          controller,
          16,
          { x: 1.8, y: 0, z: 0 },
          { moving: true, chaseStopLead: 0.4 }
        )
      ).toEqual({ action: 'chasing' })
    })

    it('requests an attack when server movement stops in range before an attack was sent', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', false)
      expect(
        controller.update(
          16,
          player,
          { state: 'idle' },
          monster,
          false,
          1533,
          'idle',
          false,
          2
        )
      ).toEqual({ action: 'reached_attack_range' })
    })

    it('keeps the pending first swing alive across a head-on stop until server confirmation arrives', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', false)
      expect(
        tick(
          controller,
          16,
          { x: 2.3, y: 0, z: 0 },
          { moving: true, chaseStopLead: 0.4 }
        )
      ).toEqual({ action: 'reached_attack_range' })

      controller.beginCombat('m1', true)
      expect(tick(controller, 16, { x: 2.25, y: 0, z: 0 }).action).toBe(
        'attacking'
      )
      expect(controller.attackRequested).toBe(true)

      controller.attackConfirmed('m1')
      expect(controller.attackCounter).toBe(1)
      expect(tick(controller, 16, { x: 2.1, y: 0, z: 0 })).toEqual({
        action: 'attack_cycle',
        rotation: Math.PI / 2,
      })
    })

    it('resumes chasing if the target flees past the stop-lead window before confirmation', () => {
      const controller = new CombatController()
      controller.beginCombat('m1', false)
      expect(
        tick(
          controller,
          16,
          { x: 2.3, y: 0, z: 0 },
          { moving: true, chaseStopLead: 0.4 }
        )
      ).toEqual({ action: 'reached_attack_range' })

      controller.beginCombat('m1', true)
      expect(tick(controller, 16, { x: 3.2, y: 0, z: 0 }).action).toBe(
        'chasing'
      )
    })
  })
})

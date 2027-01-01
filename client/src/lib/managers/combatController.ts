import type { Position } from '../utils/movementUtils'
import { shortestWrappedDeltaX } from '../terrain/world-wrap'
import { startBattleMusic, stopBattleMusic } from './bgmManager'
import { createEvent } from '../network/networkEvents'

export interface MonsterInfo {
  state?: string
  position?: Position
  serverCombatPosition?: Position
  isDeadPending?: boolean
  health?: number
}

export type CombatUpdateResult =
  | { action: 'none' }
  | { action: 'idle' }
  | { action: 'chasing'; newTarget?: Position }
  | { action: 'reached_attack_range' }
  | { action: 'attacking'; rotation: number }
  | { action: 'attack_cycle'; rotation: number }

export interface CombatStart {
  attackCounter: number
  startRequested: boolean
}

const RANGE_RETRIES = 2
const RETRY_CLOSER_M = 0.5
const STOP_SETTLE_LEAD_M = 0.5
const STOP_LEAD_HOLD_MS = 350
const ATTACK_REPLY_GRACE_MS = 750

export class CombatController {
  private _targetMonsterId: string | null = null
  private _attackTimer = 0
  // Zero means waiting. A target switch may never render that waiting frame.
  private _swingSequence = 0
  private _attackCounter = 0
  private _lastChaseUpdate = 0
  private _attackRequested = false
  private _attackRequestId = 0
  private _pendingSwing = false
  private _serverStopped = false
  private _rejected: { monsterId: string; reason: string } | null = null
  private _rangeRejected = false
  private _rangeRetries = RANGE_RETRIES
  private _allowEarlyStop = true
  private _pendingStopLead = 0
  private _pendingStopLeadMs = 0
  readonly attackStopRequested = createEvent<(requestId: number) => void>()

  get attackRequested(): boolean {
    return this._attackRequested
  }

  get attackRequestId(): number {
    return this._attackRequestId
  }

  get targetMonsterId(): string | null {
    return this._targetMonsterId
  }

  get attackCounter(): number {
    return this._attackCounter
  }

  get isInCombat(): boolean {
    return this._targetMonsterId !== null
  }

  getAbilityTarget(
    hoveredMonsterId: string | null,
    getMonster: (id: string) => MonsterInfo | undefined
  ): string | null {
    for (const id of [hoveredMonsterId, this._targetMonsterId]) {
      if (!id) continue
      const monster = getMonster(id)
      if (
        monster &&
        monster.state !== 'dead' &&
        !monster.isDeadPending &&
        (monster.health === undefined || monster.health > 0)
      )
        return id
    }
    return null
  }

  clickAction(
    monsterId: string,
    distance: number,
    lineBlocked: boolean,
    attackRange: number,
    cooldownMs: number
  ): 'keep' | 'chase' | 'attack' | 'restart' {
    const active = this._attackRequested && this._targetMonsterId === monsterId
    const reach = this.effectiveReach(attackRange, monsterId)
    if (active && this._attackCounter > 0 && this._attackTimer < cooldownMs)
      return 'keep'
    if (lineBlocked || distance > reach + (active ? this._pendingStopLead : 0))
      return 'chase'
    if (!active) return 'attack'
    return this._attackTimer > cooldownMs + ATTACK_REPLY_GRACE_MS
      ? 'restart'
      : 'keep'
  }

  beginCombat(monsterId: string, inRange: boolean): CombatStart {
    const wasInCombat = this.isInCombat
    const targetChanged = monsterId !== this._targetMonsterId
    const startRequested = inRange && (targetChanged || !this._attackRequested)
    if (!inRange) this.prepareChase(Date.now())
    if (targetChanged || startRequested) {
      this.resetSwing()
      this._allowEarlyStop = !startRequested
    }
    if (targetChanged) {
      if (inRange) this.clearStopLead()
      this.resetRangeRetries()
    }
    this._targetMonsterId = monsterId
    this._serverStopped = false
    if (startRequested) {
      this._attackRequested = true
      this._attackRequestId = (this._attackRequestId + 1) >>> 0
    }
    if (!wasInCombat) startBattleMusic()
    return { attackCounter: this._attackCounter, startRequested }
  }

  /** Issue a fresh request ID so a late stop cannot cancel it. */
  restartCombat(monsterId: string): CombatStart {
    this.stopAttack(false)
    return this.beginCombat(monsterId, true)
  }

  private stopAttack(notifyServer = true) {
    if (!this._attackRequested) return
    this._attackRequested = false
    if (notifyServer) this.attackStopRequested.emit(this._attackRequestId)
  }

  cancelCombat({ notifyServer = true } = {}) {
    const wasInCombat = this.isInCombat
    this.stopAttack(notifyServer)
    this._targetMonsterId = null
    this.resetSwing()
    this._serverStopped = false
    this.clearStopLead()
    this.resetRangeRetries()
    if (wasInCombat) stopBattleMusic()
  }

  holdInitialStopLead(lead = STOP_SETTLE_LEAD_M) {
    this._pendingStopLead = Math.max(this._pendingStopLead, lead)
    this._pendingStopLeadMs = STOP_LEAD_HOLD_MS
  }

  private clearStopLead() {
    this._pendingStopLead = 0
    this._pendingStopLeadMs = 0
  }

  private resetRangeRetries() {
    this._rangeRejected = false
    this._rangeRetries = RANGE_RETRIES
  }

  private resetSwing() {
    this._attackCounter = 0
    this._attackTimer = 0
    this._pendingSwing = false
  }

  attackConfirmed(monsterId: string) {
    if (!this._attackRequested || monsterId !== this._targetMonsterId) return
    this._attackCounter = ++this._swingSequence
    this._attackTimer = 0
    this._pendingSwing = true
    this.clearStopLead()
    this.resetRangeRetries()
  }

  attackRejected(monsterId: string, reason: string) {
    this._rejected = { monsterId, reason }
  }

  attackStopped(monsterId: string, requestId: number) {
    // The server follows a rejection with the stop for that request. A chase
    // drops the request locally, but a rejected one must still end combat, or
    // reaching range re-sends it every goal interval.
    const rejected =
      this._rejected?.monsterId === monsterId ? this._rejected.reason : null
    this._rejected = null
    if (
      (!this._attackRequested && !rejected) ||
      monsterId !== this._targetMonsterId ||
      requestId !== this._attackRequestId
    )
      return
    this.stopAttack(false)
    this.clearStopLead()
    if (rejected === 'out_of_range' && this._rangeRetries > 0) {
      this._rangeRetries--
      this._rangeRejected = true
      return
    }
    this._serverStopped = true
  }

  private prepareChase(now: number) {
    this.stopAttack(false)
    this.clearStopLead()
    this._lastChaseUpdate = now
  }

  private startChase(target: Position, now = Date.now()): CombatUpdateResult {
    this.prepareChase(now)
    return { action: 'chasing', newTarget: { ...target } }
  }

  effectiveReach(
    attackRange: number,
    monsterId = this._targetMonsterId
  ): number {
    return monsterId === this._targetMonsterId &&
      this._rangeRetries < RANGE_RETRIES
      ? attackRange - RETRY_CLOSER_M
      : attackRange
  }

  update(
    deltaTime: number,
    playerPos: Position,
    monsterInfo: MonsterInfo | undefined,
    monsterObjPos: Position | undefined,
    isMoving: boolean,
    cooldownMs: number,
    currentPlayerState: string,
    lineBlocked: boolean,
    attackRange: number,
    chaseStopLead = 0
  ): CombatUpdateResult {
    if (!this._targetMonsterId) return { action: 'none' }
    const isFinishingAttack =
      (currentPlayerState === 'attack' || this._pendingSwing) &&
      this._attackCounter > 0 &&
      this._attackTimer < cooldownMs

    const targetDead =
      monsterInfo?.state === 'dead' || monsterInfo?.isDeadPending === true

    const combatEnded = this._serverStopped || targetDead
    if (!monsterInfo || !monsterObjPos || (combatEnded && !isFinishingAttack)) {
      this.cancelCombat()
      return { action: 'idle' }
    }

    if (this._rangeRejected && !isFinishingAttack) {
      this._rangeRejected = false
      // A wall we can see explains the rejection; chasing would not help.
      if (lineBlocked) {
        this.cancelCombat({ notifyServer: false })
        return { action: 'idle' }
      }
      return this.startChase(monsterObjPos)
    }

    const reach = this.effectiveReach(attackRange)
    const dx = shortestWrappedDeltaX(playerPos.x, monsterObjPos.x)
    const dz = monsterObjPos.z - playerPos.z
    const dist = Math.sqrt(dx * dx + dz * dz)

    if (isMoving) {
      // A failed early stop must close to actual reach before trying again.
      if (chaseStopLead > 0 && dist > reach + chaseStopLead)
        this._allowEarlyStop = true
      const stopReach =
        this._allowEarlyStop && this._rangeRetries === RANGE_RETRIES
          ? reach + Math.max(0, chaseStopLead)
          : reach
      if (dist <= stopReach && !lineBlocked) {
        this.holdInitialStopLead(
          Math.max(STOP_SETTLE_LEAD_M, stopReach - reach)
        )
        return { action: 'reached_attack_range' }
      }

      const now = Date.now()
      if (now - this._lastChaseUpdate >= 1000) {
        return this.startChase(monsterObjPos, now)
      }
      return { action: 'chasing' }
    }

    const visible = monsterInfo.serverCombatPosition && monsterInfo.position
    const rotation = visible
      ? Math.atan2(
          shortestWrappedDeltaX(playerPos.x, visible.x),
          visible.z - playerPos.z
        )
      : Math.atan2(dx, dz)

    if (this._pendingSwing) {
      this._attackTimer += deltaTime
      this._pendingSwing = false
      return { action: 'attack_cycle', rotation }
    }

    let holdLead = 0
    if (this._attackRequested && this._pendingStopLeadMs > 0) {
      this._pendingStopLeadMs = Math.max(0, this._pendingStopLeadMs - deltaTime)
      if (this._pendingStopLeadMs > 0) holdLead = this._pendingStopLead
      else this._pendingStopLead = 0
    }

    const inRange = dist <= reach + holdLead && !lineBlocked

    if (!inRange && !isFinishingAttack) {
      return this.startChase(monsterObjPos)
    }

    if (!this._attackRequested && !isFinishingAttack) {
      return { action: 'reached_attack_range' }
    }

    this._attackTimer += deltaTime

    if (this._attackTimer >= cooldownMs) {
      if (combatEnded) {
        this.cancelCombat()
        return { action: 'idle' }
      }
      if (!inRange) return this.startChase(monsterObjPos)
    }

    return { action: 'attacking', rotation }
  }
}

export const combatController = new CombatController()

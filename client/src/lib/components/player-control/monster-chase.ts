import { travelDistance } from '../../utils/autoTravel'
import type { Position } from '../../utils/movementUtils'
import { planApproach, type RouteQuality } from './fsm/approach'

const STALL_MS = 1000
const RETRY_MS = 350
const MAX_GOALS = 4

interface ChaseInput {
  monsterId: string
  from: Position
  aim: Position
  stopRange: number
  active: boolean
  routeQuality: (position: Position) => RouteQuality
  lineBlocked: (position: Pick<Position, 'x' | 'z'>) => boolean
  now: number
}

type ChasePlan =
  | { kind: 'wait' }
  | { kind: 'blocked' }
  | { kind: 'move'; target: Position; stopRange: number }

export class MonsterChase {
  private last?: {
    monsterId: string
    from: Position
    aim: Position
    at: number
    tried: Position[]
  }

  clear() {
    this.last = undefined
  }

  plan({
    monsterId,
    from,
    aim,
    stopRange,
    active,
    routeQuality,
    lineBlocked,
    now,
  }: ChaseInput): ChasePlan {
    const last = this.last
    let tried: Position[] = []
    const drift =
      last?.monsterId === monsterId ? travelDistance(last.aim, aim) : Infinity
    if (last && drift <= 1.5) {
      const progressed = travelDistance(last.from, from) > 0.1
      // Allow for another interval of target movement before the next check.
      if (progressed && active && drift * 2 <= stopRange) {
        last.from = { ...from }
        last.at = now
        if (last.tried.length > 1) last.tried = last.tried.slice(-1)
        return { kind: 'wait' }
      }
      if (!progressed) {
        if (now - last.at < (active ? STALL_MS : RETRY_MS))
          return { kind: 'wait' }
        tried = last.tried
      }
    }

    if (tried.length >= MAX_GOALS) {
      this.clear()
      return { kind: 'blocked' }
    }

    let target = aim
    if (tried.length || routeQuality(aim) === 'none') {
      const plan = planApproach(
        from,
        { position: aim, range: stopRange, stopShort: stopRange },
        routeQuality,
        false,
        (p) =>
          !tried.some((goal) => travelDistance(goal, p) < 0.25) &&
          !lineBlocked(p)
      )
      if (plan.kind === 'walk') target = plan.target
      else if (tried.length) {
        this.clear()
        return { kind: 'blocked' }
      }
    }
    // Leave room for the server's closing-speed allowance on retries.
    if (tried.length) stopRange = Math.max(0.2, stopRange - 0.5)
    tried.push({ ...target })
    this.last = {
      monsterId,
      from: { ...from },
      aim: { ...aim },
      at: now,
      tried,
    }
    return { kind: 'move', target, stopRange }
  }
}

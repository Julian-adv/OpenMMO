import { smoothstep } from '../terrain/terrain-constants'
import {
  DAYS_PER_YEAR,
  HOURS_PER_DAY,
  positiveModulo,
} from './celestialSimulation'

export interface FoliageSeason {
  grassDry: number
  leafTurn: number
  leafFall: number
}

export interface WindLeafSeason {
  share: number
  rate: number
  dry: number
}

/** Days since 12/30, matching `winter_day` in shared/src/weather/seasonal.rs. */
export function winterDay(gameMinutes: number): number {
  return positiveModulo(gameMinutes / (HOURS_PER_DAY * 60) + 1, DAYS_PER_YEAR)
}

export function foliageSeason(day: number): FoliageSeason {
  if (day >= DAYS_PER_YEAR / 2) {
    return {
      grassDry: smoothstep(290, 340, day),
      leafTurn: smoothstep(270, 310, day),
      leafFall: smoothstep(315, 350, day),
    }
  }
  return {
    grassDry: 1 - smoothstep(75, 115, day),
    leafTurn: 0,
    leafFall: 1 - smoothstep(85, 125, day),
  }
}

/** Clears fallen leaves before spring budbreak (day 85) and thins winter gusts. */
export function windLeafSeason(day: number): WindLeafSeason {
  if (day >= DAYS_PER_YEAR / 2) {
    return {
      share: smoothstep(270, 310, day),
      rate: 1 - 0.65 * smoothstep(325, 355, day),
      dry: smoothstep(320, 355, day),
    }
  }
  const thaw = smoothstep(55, 85, day)
  return {
    share: 1 - thaw,
    rate: 0.35 + 0.65 * thaw,
    dry: 1 - smoothstep(85, 125, day),
  }
}

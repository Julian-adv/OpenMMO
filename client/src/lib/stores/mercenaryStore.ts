import { writable } from 'svelte/store'
import type { CharacterClass } from '../network/networkTypes'

/** Mirrors `onlinerpg_shared::mercenary` (doc/MERCENARY_HIRE.md). */
export type MercenaryStance = 'guard' | 'aggressive' | 'follow'

export const MERCENARY_OFFER_TTL_MS = 90_000
export const MERCENARY_FEE_PERCENT = 10
export const MERCENARY_MAX_LEVEL_ABOVE = 10

export interface MercenaryRecord {
  contracts: number
  completed: number
  quit: number
  escorted_ticks: number
  total_ticks: number
}

export interface MercenaryRosterEntry {
  character_id: number
  name: string
  official: boolean
  class: CharacterClass
  female: boolean
  level: number
  guard: number
  weapon_def_id: string | null
  weapon_enchant: number
  hourly_rate: number
  intro: string
  online: boolean
  hired: boolean
  record: MercenaryRecord
}

export interface MercenaryOfferView {
  offer_id: number
  employer_name: string
  employer_level: number
  hourly_rate: number
  expires_in_secs: number
}

export interface MercenaryContractView {
  contract_id: number
  employer_name: string
  mercenary_name: string
  official: boolean
  class: CharacterClass
  level: number
  hourly_rate: number
  secs_left: number
  escorted_ticks: number
  total_ticks: number
  stance: MercenaryStance
  as_employer: boolean
}

export interface MercenaryDuty {
  contract_id: number
  partner_name: string
  partner_level: number
  official: boolean
  as_employer: boolean
  secs_left: number
  escorted_ticks: number
  total_ticks: number
  in_range: boolean
  stance: MercenaryStance
  receivedAt: number
}

export interface MercenaryRoster {
  npcPlayerId: number
  employerLevel: number
  entries: MercenaryRosterEntry[]
  listed: boolean
  hourlyRate: number
  minRate: number
  maxRate: number
  intro: string | null
  offers: MercenaryOfferView[]
  contracts: MercenaryContractView[]
}

export interface PendingMercenaryOffer extends MercenaryOfferView {
  offeredAt: number
}

export const mercenaryRoster = writable<MercenaryRoster | null>(null)
export const mercenaryDuty = writable<MercenaryDuty | null>(null)
export const pendingMercenaryOffers = writable<PendingMercenaryOffer[]>([])

export function queueMercenaryOffer(offer: MercenaryOfferView) {
  const entry: PendingMercenaryOffer = { ...offer, offeredAt: Date.now() }
  pendingMercenaryOffers.update((list) => [
    ...list.filter((o) => o.offer_id !== offer.offer_id),
    entry,
  ])
}

export function mercenaryHireCost(hourlyRate: number, official: boolean) {
  return {
    escrow: hourlyRate,
    fee: official ? 0 : Math.floor((hourlyRate * MERCENARY_FEE_PERCENT) / 100),
  }
}

export function mercenaryEscortPercent(record: MercenaryRecord): number {
  if (record.total_ticks <= 0) return 100
  return Math.round((record.escorted_ticks * 100) / record.total_ticks)
}

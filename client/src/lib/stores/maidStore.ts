import { writable } from 'svelte/store'
import { bagItemCount } from './inventoryStore'

/** Mirrors `onlinerpg_shared::maid` (doc/MAID_HIRE.md). */
export type MaidShift = 'Day' | 'Night'
export type MaidUniformState =
  | 'none'
  | 'need_draw'
  | 'need_wear'
  | 'worn'
  | 'need_return'

export interface UniformWardrobeItem {
  item_id: number
  item_def_id: string
  enchant: number
  cape_color?: string | null
  cape_texture?: string | null
}

export interface UniformWardrobeView {
  wardrobe_id: number
  estate_name: string
  available: UniformWardrobeItem[]
  borrowed: UniformWardrobeItem[]
  returnable: boolean
}

export const MAID_SOUP = 'maid_soup'
export const MAID_RETURN_SCROLL = 'scroll_of_maid_return'
export const SOUP_POT = 'furniture_soup_pot'
export const UNIFORM_WARDROBE = 'furniture_uniform_wardrobe'
export const OFFICIAL_SHIFT_WAGE = 1_000
export const SHIFT_WAGE = 20_000
export const OFFICE_FEE_PERCENT = 10
export const MAX_DAYS = 30
export const OFFICIAL_MAX_DAYS = 10

export interface MaidRecord {
  shifts: number
  absent: number
  guests: number
  served: number
  ended_by_owner: number
}

export interface MaidRosterEntry {
  character_id: number
  name: string
  official: boolean
  female: boolean
  level: number
  intro: string
  hired: MaidShift | null
  record: MaidRecord
}

export interface MaidOfferView {
  offer_id: number
  estate_name: string
  owner_name: string
  shift: MaidShift
  days: number
}

export interface MaidContractView {
  contract_id: number
  estate_name: string
  owner_name: string
  maid_name: string
  official: boolean
  shift: MaidShift
  days: number
  shifts_done: number
  escrow: number
  paid: number
  as_owner: boolean
}

export interface MaidWaitingGuest {
  player_id: number
  name: string
  cot_id: number
  secs_left: number
}

export interface MaidDuty {
  contract_id: number
  estate_id: number
  estate_name: string
  shift: MaidShift
  on_shift: boolean
  on_estate: boolean
  clocked_in: boolean
  uniform: MaidUniformState
  guests: number
  served: number
  waiting: MaidWaitingGuest[]
  /** Local receipt time, to count the guests' seconds down. */
  receivedAt: number
}

export interface MaidRoster {
  npcPlayerId: number
  entries: MaidRosterEntry[]
  intro: string | null
  offers: MaidOfferView[]
  contracts: MaidContractView[]
  ownsEstate: boolean
}

/** The roster window at the office manager; null when closed. */
export const maidRoster = writable<MaidRoster | null>(null)
/** The maid's contract status; null without an active contract. */
export const maidDuty = writable<MaidDuty | null>(null)
export const maidSoupCount = bagItemCount(MAID_SOUP)
export const uniformWardrobe = writable<UniformWardrobeView | null>(null)

export function contractEscrow(days: number, official: boolean) {
  const escrow = days * (official ? OFFICIAL_SHIFT_WAGE : SHIFT_WAGE)
  return {
    escrow,
    fee: official ? 0 : Math.floor((escrow * OFFICE_FEE_PERCENT) / 100),
  }
}

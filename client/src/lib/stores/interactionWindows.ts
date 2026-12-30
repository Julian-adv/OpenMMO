import { writable } from 'svelte/store'
import { SvelteMap } from 'svelte/reactivity'
import {
  PET_KINDS,
  type PetKind,
  type ShelterState,
} from '../network/networkTypes'
import { blessSession, bookmarkDialog } from './bookmarkStore'
import { openEstateChest } from './estateStorageStore'
import { shownTrophy } from './estateTrophyStore'
import { mergerPledgeOpen } from './familyStore'
import { impoundSession } from './impoundStore'
import { landClaimDialog } from './landClaimStore'
import { maidRoster, uniformWardrobe } from './maidStore'
import { mercenaryRoster } from './mercenaryStore'
import { closeMailbox } from './mailStore'
import { closeNoticeBoard } from './noticeBoardStore'
import { closePawnshop } from './pawnshopStore'
import { playerTrade } from './playerTradeStore'
import { salonSession } from './salonStore'
import { openStall } from './stallStore'
import { shopSession } from './tradeStore'
import { watchOffer, watchRack } from './watchDutyStore'
import { closeAllWatchAutoPanels } from './watchStore'

export const petShelter = writable<ShelterState | null>(null)

export const shelterHearts = new SvelteMap<PetKind, { ready: boolean }>()
export const heartBurstMs = 1700

export function receiveShelter(state: ShelterState) {
  const kind = state.fed_kind
  if (kind) {
    const ready = state.affinity[PET_KINDS.indexOf(kind)] === 100
    const effect = { ready }
    shelterHearts.set(kind, effect)
    setTimeout(
      () => {
        if (shelterHearts.get(kind) === effect) shelterHearts.delete(kind)
      },
      ready ? heartBurstMs : 1100
    )
    petShelter.update((open) => {
      if (open) return { ...open, affinity: state.affinity }
      return ready ? state : null
    })
    return
  }
  petShelter.set(state)
}

export function closeInteractionWindows() {
  shelterHearts.clear()
  petShelter.set(null)
  shopSession.set(null)
  openEstateChest.set(null)
  uniformWardrobe.set(null)
  watchRack.set(null)
  watchOffer.set(null)
  maidRoster.set(null)
  mercenaryRoster.set(null)
  playerTrade.set(null)
  openStall.set(null)
  impoundSession.set(null)
  shownTrophy.set(null)
  blessSession.set(null)
  bookmarkDialog.set(null)
  salonSession.set(null)
  closePawnshop()
  landClaimDialog.set(null)
  mergerPledgeOpen.set(false)
  closeNoticeBoard()
  closeMailbox()
  closeAllWatchAutoPanels()
}

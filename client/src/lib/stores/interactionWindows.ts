import { writable } from 'svelte/store'
import type { ShelterState } from '../network/networkTypes'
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
import { playerTrade } from './playerTradeStore'
import { salonSession } from './salonStore'
import { openStall } from './stallStore'
import { shopSession } from './tradeStore'
import { watchOffer, watchRack } from './watchDutyStore'
import { closeAllWatchAutoPanels } from './watchStore'

export const petShelter = writable<ShelterState | null>(null)

export function closeInteractionWindows() {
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
  landClaimDialog.set(null)
  mergerPledgeOpen.set(false)
  closeNoticeBoard()
  closeMailbox()
  closeAllWatchAutoPanels()
}

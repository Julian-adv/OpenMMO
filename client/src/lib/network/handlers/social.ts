import {
  showAnnouncement,
  showOperatorNotice,
} from '../../stores/announcementStore'
import { translate, translateServerMessage } from '../../i18n'
import { npcNameById } from '../../data/traderDefs'
import { isCoinPileJackpot } from '../coinPileJackpot'
import { showPetWeightWarning } from '../../stores/hungerStore'
import { handleAltarStatus } from '../altarMessages'
import {
  handleNoticeBoard,
  handleNoticeBoardPapers,
  handleNoticeBoardRefused,
  handleNoticePostView,
} from '../../stores/noticeBoardStore'
import {
  handleMailbox,
  handleMailLetter,
  handleMailNotice,
  handleMailRefused,
  handleMailSent,
} from '../../stores/mailStore'
import { get } from 'svelte/store'
import {
  updatePlayer,
  addChatMessage,
  addChatBubble,
} from '../../stores/gameStore'
import { playPropSound } from '../../managers/sfxManager'
import { queueMergerCelebration } from '../../stores/mergerCelebrationStore'
import {
  partyRoster,
  partyPanelVisible,
  applyPartyPositions,
  applyPartyVitals,
  resetPartyPositions,
  pendingPartyInvites,
  pendingPartySummons,
  SUMMON_TTL_MS,
  MAX_PENDING_PARTY_INVITES,
  type PartyMemberEntry,
  type PartyMemberPositionEntry,
  type PartyMemberVitalsEntry,
} from '../../stores/partyStore'
import {
  applyFriendList,
  applyFriendsOnline,
  type OnlineFriendWire,
  friendList,
  friendOnlineNoticeEnabled,
  pendingFriendRequests,
  MAX_PENDING_FRIEND_REQUESTS,
} from '../../stores/friendStore'
import { openBlessing } from '../../stores/bookmarkStore'
import {
  applyFamilyState,
  familyStorageLog,
  mergerPledgeOpen,
  showFamilyEmblem,
  pendingFamilyMerges,
  type FamilyMergeTerms,
  type FamilyStorageEntry,
  pendingFamilyInvites,
  MAX_PENDING_FAMILY_INVITES,
  type FamilyInfo,
} from '../../stores/familyStore'
import { enqueueConsent } from '../../stores/consentQueue'
import {
  whisperChatEntry,
  partyChatEntry,
  shoutChatEntry,
  familyChatEntry,
} from '../../chat-format'
import type { CharacterClass } from '../networkTypes'
import {
  type HandlerMap,
  addSystemMessage,
  getGameState,
  logSpokenLine,
} from './context'

const RECITAL_BUBBLE_MS = 12000

export const socialHandlers: HandlerMap = {
  ChatMessage(data) {
    logSpokenLine(data.player_id, data.message)
    addChatBubble(data.player_id, data.message)
  },
  Recital(data) {
    if (data.logged) logSpokenLine(data.player_id, data.line)
    // Held until the next verse replaces it.
    addChatBubble(data.player_id, data.line, { holdMs: RECITAL_BUBBLE_MS })
  },
  WhisperMessage(data) {
    const own = getGameState().currentPlayer?.name
    addChatMessage(
      whisperChatEntry(
        data.from,
        data.to,
        data.message,
        own,
        data.from_family ?? null,
        data.to_family ?? null
      )
    )
  },
  ShoutMessage(data) {
    addChatMessage(
      shoutChatEntry(data.from, data.message, data.from_family ?? null)
    )
    addChatBubble(data.player_id, data.message, { shout: true })
  },
  PartyChatMessage(data) {
    addChatMessage(
      partyChatEntry(data.from, data.message, data.from_family ?? null)
    )
  },
  FamilyMergeProposal(data) {
    const proposal = data.proposal
    enqueueConsent(
      pendingFamilyMerges,
      3,
      (offer) => offer.proposerId === proposal.proposer_id,
      {
        proposerId: proposal.proposer_id,
        proposerName: proposal.proposer_name,
        proposerFamily: proposal.proposer_family,
        targetName: proposal.target_name,
        targetFamily: proposal.target_family,
        terms: proposal.terms as FamilyMergeTerms,
        emblem: proposal.emblem,
        members: proposal.members,
        offeredAt: Date.now(),
      }
    )
  },
  FamilyStorageLog(data) {
    familyStorageLog.set(
      (data.entries as FamilyStorageEntry[]).map((entry) => ({
        ...entry,
        quantity: Number(entry.quantity),
        at: Number(entry.at),
      }))
    )
  },
  FamilyChatMessage(data) {
    addChatMessage(familyChatEntry(data.from, data.message))
  },
  SystemMessage(data) {
    const code = data.localization?.code
    if (
      code === 'server.innDue' ||
      code === 'server.innBill' ||
      code === 'server.innPaid' ||
      code === 'server.innClear'
    ) {
      const chef = npcNameById('chef')
      const line = translateServerMessage(data)
      for (const [id, player] of getGameState().otherPlayers) {
        if (player.isOfficialNpc && player.name === chef) {
          addChatBubble(id, line)
          logSpokenLine(id, line)
          return
        }
      }
      addChatMessage({ sender: 'remote', name: chef, text: line })
      return
    }
    if (isCoinPileJackpot(data.localization)) playPropSound('coinJackpot')
    if (code === 'server.dungeonKeyFound') playPropSound('keyDrop')
    if (code === 'pet.tooHeavy' || code === 'pet.tooHeavyWet')
      showPetWeightWarning()
    addSystemMessage(data.message, {
      localization: data.localization,
      autoTranslate: true,
    })
  },
  OperatorNotice(data) {
    showOperatorNotice(data.message)
    addSystemMessage(data.message)
  },
  ServerAnnouncement(data) {
    showAnnouncement(data.message)
    addSystemMessage(data.message)
  },
  PartyInviteReceived(data) {
    enqueueConsent(
      pendingPartyInvites,
      MAX_PENDING_PARTY_INVITES,
      (invite) => invite.inviterId === data.inviter_id,
      {
        inviterId: data.inviter_id,
        inviterName: data.inviter_name,
        offeredAt: Date.now(),
      }
    )
  },
  PartyInviteResult(data) {
    addSystemMessage(data.message, { autoTranslate: true })
  },
  PartySummonReceived(data) {
    // Replace any stale same-caster entry and prune expired summons.
    const now = Date.now()
    pendingPartySummons.update((queue) => [
      ...queue.filter(
        (s) =>
          now - s.offeredAt < SUMMON_TTL_MS && s.casterId !== data.caster_id
      ),
      {
        casterId: data.caster_id,
        casterName: data.caster_name,
        offeredAt: now,
      },
    ])
  },
  PartyState(data) {
    const members = data.members as PartyMemberEntry[]
    const joined = members.length > 0
    if (joined !== (get(partyRoster) !== null)) partyPanelVisible.set(joined)
    partyRoster.set(
      joined
        ? { leaderId: data.leader_id, members, lootShared: data.loot_shared }
        : null
    )
    if (joined) {
      pendingPartyInvites.set([])
    } else {
      resetPartyPositions()
    }
    // A summons only lives while its caster shares the roster — one from
    // someone who left can only ever be answered with "faded".
    const rosterIds = new Set(members.map((m) => m.id))
    pendingPartySummons.update((queue) =>
      queue.filter((summon) => rosterIds.has(summon.casterId))
    )
  },
  PartyVitals(data) {
    applyPartyVitals(data.members as PartyMemberVitalsEntry[])
  },
  FriendList(data) {
    applyFriendList(
      (
        data.friends as {
          character_id: number
          name: string
          level: number
          class: CharacterClass
          family?: string | null
        }[]
      ).map((f) => ({
        characterId: f.character_id,
        name: f.name,
        level: f.level,
        class: f.class,
        family: f.family ?? null,
      }))
    )
  },
  FriendsOnline(data) {
    const announced = applyFriendsOnline(
      data.friends as OnlineFriendWire[],
      get(friendList)
    )
    if (get(friendOnlineNoticeEnabled)) {
      for (const name of announced) {
        addSystemMessage(translate('system.friendOnline', { name }))
      }
    }
  },
  FriendRequestReceived(data) {
    enqueueConsent(
      pendingFriendRequests,
      MAX_PENDING_FRIEND_REQUESTS,
      (request) => request.requesterId === data.requester_id,
      {
        requesterId: data.requester_id,
        requesterName: data.requester_name,
        offeredAt: Date.now(),
      }
    )
  },
  FamilyState(data) {
    applyFamilyState((data.family as FamilyInfo | null) ?? null)
  },
  FamilyInviteReceived(data) {
    enqueueConsent(
      pendingFamilyInvites,
      MAX_PENDING_FAMILY_INVITES,
      (invite) => invite.inviterId === data.inviter_id,
      {
        inviterId: data.inviter_id,
        inviterName: data.inviter_name,
        familyName: data.family_name,
        offeredAt: Date.now(),
      }
    )
  },
  PartyPositions(data) {
    applyPartyPositions(
      data.members as PartyMemberPositionEntry[],
      getGameState().currentPlayer?.id,
      get(partyRoster) !== null
    )
  },
  PlayerFamilyChanged(data) {
    updatePlayer(data.player_id, { family: data.family ?? null })
  },
  AltarStatus(data) {
    handleAltarStatus(data)
  },
  NoticeBoard(data) {
    handleNoticeBoard(data)
  },
  NoticePostView(data) {
    handleNoticePostView(data)
  },
  NoticeBoardRefused(data) {
    handleNoticeBoardRefused(data.reason)
  },
  NoticeBoardPapers(data) {
    handleNoticeBoardPapers(data)
  },
  Mailbox(data) {
    handleMailbox(data)
  },
  MailLetter(data) {
    handleMailLetter(data)
  },
  MailSent(data) {
    handleMailSent(data.recipient)
  },
  MailRefused(data) {
    handleMailRefused(data.reason)
  },
  MailNotice(data) {
    handleMailNotice(data.unread)
  },
  MergerCelebrated(data) {
    queueMergerCelebration(data.position)
  },
  MergerPledgeOffered() {
    mergerPledgeOpen.set(true)
  },
  BlessingOffered(data) {
    openBlessing(data.npc_player_id)
  },
  FamilyEmblemShown(data) {
    showFamilyEmblem(data.player_name, data.emblem)
  },
}

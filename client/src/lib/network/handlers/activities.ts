import { translate, type MessageKey } from '../../i18n'
import { endMining, noteMiningSwing, setMining } from '../../stores/miningStore'
import { showPropText } from '../../effects/prop-text-queue'
import { get } from 'svelte/store'
import {
  isFocalPlayer,
  updatePlayer,
  reportSkillFailure,
} from '../../stores/gameStore'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import {
  cancelPendingFishingSounds,
  playFishingSound,
  playPropSound,
} from '../../managers/sfxManager'
import {
  FISHING_CAST_SWING_DELAY_MS,
  MINING_SWING_IMPACT_MS,
  MINING_SWING_MS,
} from '../../data/combatTiming'
import { dungeonManager } from '../../managers/dungeonManager'
import { grilling } from '../../stores/hungerStore'
import { campfireManager } from '../../managers/campfireManager'
import { mealManager } from '../../managers/mealManager'
import { catchMessage } from '../fishingMessages'
import type { FishingOutcome } from '../networkTypes'
import {
  myFishing,
  applyFightUpdate,
  upsertBobber,
  markBobberBite,
  updateBobberFight,
  landFishingCatch,
  removeBobber,
} from '../../stores/fishingStore'
import { getItemDef, itemDisplayName } from '../../data/itemDefs'
import { openSalonFromChair, salonSession } from '../../stores/salonStore'
import { currentDungeonDepth } from '../../stores/dungeonStore'
import {
  startMusicPerformance,
  stopMusicPerformance,
  applyInteractionChange,
} from '../../managers/musicPerformance'
import { holdLiveInstrumentQuiet } from '../../managers/bgmManager'
import {
  emoteRequest,
  emotePanelVisible,
  emoteStopRequest,
  MUSIC_EMOTE_ANIM,
  SLASH_EMOTE_ANIMS,
} from '../../stores/emoteStore'
import { clearDanceBeat, setDanceBeat } from '../../stores/danceBeatStore'
import { openInstrumentPanel } from '../../stores/instrumentStore'
import {
  fishing_cast_ms,
  fishing_trophy_min_tension,
} from '../../wasm/onlinerpg_shared'
import {
  type HandlerMap,
  actorName,
  addLocalCombatMessage,
  addSystemMessage,
  aliasHandlers,
  applyObjectInteraction,
  isSelfPlayer,
  remoteObjectInteractions,
} from './context'
import { playRemoteInstrumentNotes, stopPlayerInstrument } from './audio'

const MINED_TEXT_HEIGHT = 1.2
const MINED_TEXT_COLOR = '#8fd3ff'

const INTERACTION_REJECTION_MESSAGES: Record<string, MessageKey> = {
  occupied: 'system.occupied',
  no_pickaxe: 'system.noPickaxe',
}

const remoteMiningSwings = new Map<number, ReturnType<typeof setInterval>>()

function startRemoteMining(playerId: number) {
  stopRemoteMining(playerId)
  const swing = (): boolean => {
    if (remotePlayerManager.players.has(playerId)) {
      remotePlayerManager.handleAttack(playerId)
      noteMiningSwing(playerId)
      playPropSound('pickaxe', MINING_SWING_IMPACT_MS)
      return true
    }
    stopRemoteMining(playerId)
    setMining(playerId, false)
    return false
  }
  if (swing()) {
    remoteMiningSwings.set(playerId, setInterval(swing, MINING_SWING_MS))
  }
}

function stopRemoteMining(playerId: number) {
  clearInterval(remoteMiningSwings.get(playerId))
  remoteMiningSwings.delete(playerId)
}

export const activitiesHandlers: HandlerMap = {
  PlayerMusicStarted(data) {
    const isMe = isSelfPlayer(data.player_id)
    stopPlayerInstrument(data.player_id)
    startMusicPerformance(data.player_id, data.track, isMe, data.elapsed_secs)
    // Our own /play_music went to the server unresolved; its reply names
    // the track and is what strikes up our emote.
    if (isMe) emoteRequest.set(MUSIC_EMOTE_ANIM)
    addSystemMessage(
      isMe
        ? translate('system.playMusic', { track: data.track })
        : translate('system.playerPlayMusic', {
            name: actorName(data.player_id),
            track: data.track,
          })
    )
  },
  PlayerInstrumentStarted(data) {
    stopPlayerInstrument(data.player_id, false)
    if (isSelfPlayer(data.player_id)) {
      emotePanelVisible.set(false)
      openInstrumentPanel()
      emoteRequest.set(MUSIC_EMOTE_ANIM)
    } else {
      holdLiveInstrumentQuiet()
    }
    stopMusicPerformance(data.player_id)
  },
  PlayerDanceSync(data) {
    setDanceBeat(data.player_id, data.elapsed_secs * 1000)
  },
  PlayerInstrumentNotes(data) {
    playRemoteInstrumentNotes(
      data.player_id,
      data.position,
      data.floor_level,
      data.events
    )
  },
  PlayerInteractionChanged(data, ctx) {
    clearDanceBeat(data.player_id)
    applyInteractionChange(data.player_id, data.object_type ?? null)
    if (data.object_type !== MUSIC_EMOTE_ANIM) {
      stopPlayerInstrument(data.player_id)
    }
    if (data.object_type === 'chair' && isFocalPlayer(data.player_id)) {
      openSalonFromChair()
    }
    if (isSelfPlayer(data.player_id)) {
      ctx.events.interactionChanged.emit(data)
      if (!data.object_type) emoteStopRequest.set(true)
      // Our own /emote went to the server unresolved; this broadcast is
      // its reply, the way PlayerMusicStarted starts /play_music.
      if (data.object_type && SLASH_EMOTE_ANIMS.has(data.object_type)) {
        emoteRequest.set(data.object_type)
      }
      return
    }
    const ft: string | null = data.object_type ?? null
    remotePlayerManager.setAuthoritativePose(
      data.player_id,
      data.position,
      data.rotation
    )
    updatePlayer(data.player_id, { floorLevel: data.floor_level })
    if (ft) {
      applyObjectInteraction(
        data.player_id,
        ft,
        data.position.x,
        data.position.z,
        data.object_id
      )
    } else {
      if (
        remoteObjectInteractions.get(data.player_id)?.objectType === 'chair' &&
        isFocalPlayer(data.player_id)
      ) {
        salonSession.set(null)
      }
      remoteObjectInteractions.delete(data.player_id)
      remotePlayerManager.handleStopInteraction(data.player_id)
    }
  },
  InteractionRejected(data, ctx) {
    const key = Object.hasOwn(INTERACTION_REJECTION_MESSAGES, data.reason)
      ? INTERACTION_REJECTION_MESSAGES[data.reason]
      : undefined
    addSystemMessage(key ? translate(key) : data.reason, {
      autoTranslate: !key,
    })
    ctx.events.interactionRejected.emit(data.reason)
  },
  FishingCasted(data) {
    upsertBobber(
      data.player_id,
      data.position,
      FISHING_CAST_SWING_DELAY_MS + fishing_cast_ms(),
      { origin: data.origin, rotation: data.rotation }
    )
    if (isSelfPlayer(data.player_id)) {
      myFishing.set({ phase: 'casting' })
      playFishingSound('cast', FISHING_CAST_SWING_DELAY_MS)
      playFishingSound(
        'splash',
        FISHING_CAST_SWING_DELAY_MS + fishing_cast_ms()
      )
      addLocalCombatMessage(translate('fishing.cast'))
    } else {
      remotePlayerManager.applyFishingPose(data.player_id)
    }
  },
  FishingBite(data) {
    markBobberBite(data.player_id)
    if (isSelfPlayer(data.player_id)) {
      myFishing.set({ phase: 'bite' })
      playFishingSound('plop')
      addLocalCombatMessage(translate('fishing.bite'))
    }
  },
  FishingFight(data) {
    updateBobberFight(
      data.player_id,
      data.bobber,
      data.fish_state,
      data.stamina_pct,
      data.stance
    )
    if (isSelfPlayer(data.player_id)) {
      if (get(myFishing).phase === 'bite' && data.trophy) {
        addLocalCombatMessage(
          translate('fishing.trophyFight', {
            tension: fishing_trophy_min_tension(),
          })
        )
      }
      applyFightUpdate(
        data.fish_state,
        data.tension_pct,
        data.stamina_pct,
        data.trophy
      )
    }
  },
  FishingEnded(data) {
    const outcome: FishingOutcome = data.outcome
    const caught =
      typeof outcome === 'object' && 'Caught' in outcome
        ? outcome.Caught
        : undefined
    if (caught && getItemDef(caught.item_def_id)?.category === 'fish') {
      landFishingCatch(data.player_id, caught)
    } else {
      removeBobber(data.player_id)
    }
    const isSelf = isSelfPlayer(data.player_id)
    if (!isSelf) remotePlayerManager.handleStopInteraction(data.player_id)
    if (!isSelf && caught?.trophy) {
      const { item_def_id, size_cm } = caught
      addLocalCombatMessage(
        translate('fishing.playerTrophy', {
          name: actorName(data.player_id),
          fish: itemDisplayName(item_def_id),
          size: size_cm,
        })
      )
    }
    if (isSelf) {
      myFishing.set({ phase: 'idle' })
      cancelPendingFishingSounds()
      if (outcome === 'Aborted') {
        addLocalCombatMessage(translate('fishing.reel'))
      } else if ('Escaped' in outcome) {
        playFishingSound('snap')
        const text = translate(`fishing.escaped.${outcome.Escaped}`)
        addLocalCombatMessage(text)
        addSystemMessage(text)
      } else {
        playFishingSound('catch')
        const { item_def_id, size_cm, trophy } = outcome.Caught
        const text = catchMessage(
          getItemDef(item_def_id),
          item_def_id,
          size_cm,
          trophy
        )
        addLocalCombatMessage(text)
        addSystemMessage(text)
      }
    }
  },
  FishingError(data) {
    reportSkillFailure(data.message, 'combat')
  },
  ...aliasHandlers(['CampfireSpawned', 'CampfireAppeared'], (data) => {
    campfireManager.spawn(data.campfire)
  }),
  CampfireRemoved(data) {
    campfireManager.remove(data.campfire_id)
  },
  ...aliasHandlers(['MealPlaced', 'MealAppeared'], (data) => {
    mealManager.spawn(data.meal)
  }),
  MealEaten(data) {
    mealManager.markEaten(data.meal_id)
  },
  MealRemoved(data) {
    mealManager.remove(data.meal_id)
  },
  GrillStarted() {
    grilling.set(true)
  },
  MiningStarted(data) {
    setMining(data.player_id, true)
    if (!isSelfPlayer(data.player_id)) startRemoteMining(data.player_id)
  },
  MiningEnded(data, ctx) {
    const swingLeftMs = endMining(data.player_id)
    if (isSelfPlayer(data.player_id)) ctx.events.miningEnded.emit(swingLeftMs)
    else stopRemoteMining(data.player_id)
    const at =
      data.found &&
      dungeonManager.propAnchor(
        get(currentDungeonDepth),
        data.prop_id,
        MINED_TEXT_HEIGHT
      )
    if (data.found && at) {
      const [itemId, quantity] = data.found
      const name = itemDisplayName(itemId)
      showPropText(
        quantity > 1 ? `+${name} ×${quantity}` : `+${name}`,
        MINED_TEXT_COLOR,
        at
      )
    }
  },
  GrillEnded(data) {
    grilling.set(false)
    if (data.grilled_item_def_id == null) {
      addLocalCombatMessage(translate('system.grillInterrupted'))
    }
  },
}

import { petShelter, receiveShelter } from '../../stores/interactionWindows'
import { manaState } from '../../stores/manaStore'
import { respawnOptions } from '../../stores/respawnStore'
import { tempHealth } from '../../stores/playerHealthDisplay'
import { beginChargeStrike } from '../../stores/chargeStrikeStore'
import { translate, type MessageKey } from '../../i18n'
import {
  playTeleportEffect,
  finishTeleportArrival,
} from '../../stores/teleportEffectStore'
import {
  inspectionResult,
  type InspectionResult,
} from '../../stores/inspectionStore'
import { get } from 'svelte/store'
import { watchMode, watchedPlayerId } from '../../stores/watchStore'
import { activeBuffs, timerSnapshot } from '../../stores/abilityStore'
import type { AbilityTimer } from '../../data/abilities'
import {
  gameStore,
  updatePlayer,
  addCombatMessage,
  localInvisible,
  type LocalPlayer,
} from '../../stores/gameStore'
import { Vector3 } from 'three'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import {
  playPetrifySound,
  playPlayerDeathSound,
} from '../../managers/sfxManager'
import { monsterManager } from '../../managers/monsterManager'
import { bridgeManager } from '../../managers/bridgeManager'
import { queueXpArrival, releaseXpArrival } from '../../managers/xpArrival'
import { localStr, playerEffectiveStats } from '../../stores/inventoryStore'
import { queueLevelUp } from '../../stores/levelUpEffectStore'
import { capeDyeDialog } from '../../stores/capeDyeStore'
import { capeTextureDialog } from '../../stores/capeTextureStore'
import {
  clearPetWeightWarning,
  hungerState,
  type HungerBand,
} from '../../stores/hungerStore'
import { maidRoster, uniformWardrobe } from '../../stores/maidStore'
import { setXpRecovery } from '../../stores/xpRecoveryStore'
import { activeDebuffs, type ActiveDebuff } from '../../stores/debuffStore'
import { debuffPresentation } from '../../data/debuffPresentation'
import { earnedTitles } from '../../stores/titleStore'
import { titleNameNow } from '../../data/titleDefs'
import { skillsStore } from '../../stores/skillsStore'
import { pendingPartySummons } from '../../stores/partyStore'
import {
  applySalonResult,
  openSalonFromChair,
  salonSession,
} from '../../stores/salonStore'
import {
  applyBlessResult,
  applyBookmarks,
  refuseBookmark,
} from '../../stores/bookmarkStore'
import { requestCameraReset } from '../../stores/cameraStore'
import {
  stopMusicPerformance,
  fadeOutMusicPerformance,
} from '../../managers/musicPerformance'
import { respawnPoseRequest } from '../../stores/respawnPoseStore'
import { syncOwnFloor } from '../ownFloor'
import type { ServerPlayer, XpSource } from '../networkTypes'
import {
  type HandlerMap,
  addLocalCombatMessage,
  addRemotePlayerToState,
  addSystemMessage,
  applyObjectInteraction,
  claimPlayerDeath,
  getGameState,
  isSelfPlayer,
  remoteObjectInteractions,
  removeRemotePlayerFromState,
  toLocalPlayer,
  toRemotePlayer,
} from './context'
import { stopPlayerInstrument } from './audio'

const SOUP_END_MESSAGES = {
  BuffCombat: 'combat.soupBuffBroken',
  CombatBeforeSoup: 'combat.soupLostToCombat',
  SoupLapsed: 'combat.soupLapsed',
} satisfies Record<string, MessageKey>

const HUNGER_BAND_MESSAGES: Record<HungerBand, MessageKey> = {
  Normal: 'hunger.normalMessage',
  Hungry: 'hunger.hungryMessage',
  Weak: 'hunger.weakMessage',
}

function nextRegenInfo(player: LocalPlayer | null, newHealth: number) {
  if (!player) return undefined
  const diff = newHealth - player.health
  if (diff <= 0) return undefined
  return {
    damage: diff,
    hit: true,
    trigger: (player.lastRegenInfo?.trigger ?? 0) + 1,
  }
}

export const playerHandlers: HandlerMap = {
  PlayerJoined(data) {
    const serverPlayer: ServerPlayer = data.player
    let joinedName: string | null = null
    gameStore.update((state) => {
      if (!state.currentPlayer) {
        const player = toLocalPlayer(serverPlayer)
        console.log('Setting current player from PlayerJoined:', player)
        return { ...state, currentPlayer: player }
      } else if (serverPlayer.id !== state.currentPlayer.id) {
        addRemotePlayerToState(state, serverPlayer)
        joinedName = serverPlayer.name
      }
      return state
    })
    if (joinedName) {
      addSystemMessage(translate('system.playerJoined', { name: joinedName }))
    }
  },
  PlayerAppeared(data) {
    finishTeleportArrival(data.player.id)
    const serverPlayer: ServerPlayer = data.player
    gameStore.update((state) => {
      if (serverPlayer.id === state.currentPlayer?.id) {
        state.currentPlayer = {
          ...state.currentPlayer,
          ...toLocalPlayer(serverPlayer),
        }
        syncOwnFloor(
          serverPlayer.floor_level,
          serverPlayer.position.x,
          serverPlayer.position.z
        )
      } else {
        addRemotePlayerToState(state, serverPlayer)
      }
      return state
    })
  },
  PlayerLeft(data) {
    stopMusicPerformance(data.player_id)
    stopPlayerInstrument(data.player_id)
    let leftName: string | null = null
    gameStore.update((state) => {
      const player = state.otherPlayers.get(data.player_id)
      removeRemotePlayerFromState(state, data.player_id)
      if (player) {
        leftName = player.name
      }
      return state
    })
    if (leftName) {
      addSystemMessage(translate('system.playerLeft', { name: leftName }))
    }
  },
  PlayerDisappeared(data) {
    // Out of earshot by distance: their tune fades rather than cuts.
    fadeOutMusicPerformance(data.player_id)
    stopPlayerInstrument(data.player_id)
    gameStore.update((state) => {
      removeRemotePlayerFromState(state, data.player_id)
      return state
    })
  },
  PlayerMoved(data) {
    const state = getGameState()
    if (state.currentPlayer?.id === data.player_id) {
      return
    }
    const deckY = bridgeManager.findDeckYAt(
      data.position.x,
      data.position.z,
      null
    )
    remotePlayerManager.setTargetPosition(
      data.player_id,
      deckY !== null
        ? { x: data.position.x, y: deckY, z: data.position.z }
        : data.position,
      data.rotation,
      data.sprinting === true
    )
    const existing = state.otherPlayers.get(data.player_id)
    if (existing && existing.floorLevel !== data.floor_level) {
      updatePlayer(data.player_id, { floorLevel: data.floor_level })
    }
  },
  PlayerMovePath(data, ctx) {
    const id = watchMode ? get(watchedPlayerId) : null
    if (id !== null) remotePlayerManager.watchMovement(id, data)
    else ctx.events.movePath.emit(data)
  },
  PlayerMoveProgress(data, ctx) {
    const id = watchMode ? get(watchedPlayerId) : null
    if (id !== null) remotePlayerManager.watchMovement(id, data)
    else ctx.events.moveProgress.emit(data)
  },
  PlayerTeleportEffect(data) {
    playTeleportEffect(
      {
        playerId: data.player_id,
        position: data.position,
        floorLevel: data.floor_level,
        phase: data.phase,
      },
      isSelfPlayer(data.player_id)
    )
    if (data.phase === 'Departing') {
      const remote = remotePlayerManager.players.get(data.player_id)
      if (remote)
        remotePlayerManager.teleportPlayer(
          data.player_id,
          data.position,
          remote.rotation
        )
    }
  },
  PlayerTeleported(data, ctx) {
    finishTeleportArrival(data.player_id)
    const state = getGameState()
    if (state.currentPlayer && state.currentPlayer.id === data.player_id) {
      // Through the store, not a bare mutation: subscribers that live
      // across a teleport (HUD widgets) otherwise keep the old position.
      gameStore.update((s) => {
        s.currentPlayer?.position.set(
          data.position.x,
          data.position.y,
          data.position.z
        )
        return s
      })
      syncOwnFloor(data.floor_level, data.position.x, data.position.z)
      ctx.events.playerRelocated.emit(data.position, data.rotation)
      requestCameraReset()
      // Any teleport settles the summon toast — an accepted one succeeded,
      // and one surviving the player's own departure would mislead.
      pendingPartySummons.set([])
      maidRoster.set(null)
      uniformWardrobe.set(null)
      return
    }
    const tpDeckY = bridgeManager.findDeckYAt(
      data.position.x,
      data.position.z,
      null
    )
    const tpPosition =
      tpDeckY !== null ? { ...data.position, y: tpDeckY } : data.position
    remotePlayerManager.teleportPlayer(
      data.player_id,
      tpPosition,
      data.rotation
    )
    const remote = state.otherPlayers.get(data.player_id)
    const floorChanged =
      remote !== undefined && remote.floorLevel !== data.floor_level
    const isWatched =
      watchMode &&
      data.player_id === get(watchedPlayerId) &&
      Boolean(state.currentPlayer)
    if (floorChanged || isWatched) {
      gameStore.update((s) => {
        const player = s.otherPlayers.get(data.player_id)
        if (player) player.floorLevel = data.floor_level
        if (isWatched && s.currentPlayer) {
          s.currentPlayer.position.set(tpPosition.x, tpPosition.y, tpPosition.z)
          s.currentPlayer.rotation = data.rotation
        }
        return s
      })
    }
  },
  PlayerCharged(data, ctx) {
    const charge = { ...data, duration_ms: Number(data.duration_ms) }
    beginChargeStrike(data.player_id, charge.duration_ms)
    if (isSelfPlayer(data.player_id)) {
      syncOwnFloor(data.floor_level, data.position.x, data.position.z)
      ctx.events.playerCharged.emit(charge)
      return
    }
    remotePlayerManager.dashPlayer(charge)
    if (
      getGameState().otherPlayers.get(data.player_id)?.floorLevel !==
      data.floor_level
    )
      updatePlayer(data.player_id, { floorLevel: data.floor_level })
  },
  PlayerDead(data) {
    remoteObjectInteractions.delete(data.player_id)
    console.log('Player dead:', data.player_id)
    stopPlayerInstrument(data.player_id)
    const gameState = getGameState()
    const isDeadCurrentPlayer = gameState.currentPlayer?.id === data.player_id
    const deadPlayer = isDeadCurrentPlayer
      ? gameState.currentPlayer
      : gameState.otherPlayers.get(data.player_id)
    const deadPlayerName = isDeadCurrentPlayer
      ? translate('chat.you')
      : (deadPlayer?.name ?? translate('chat.unknown'))
    if (deadPlayer && claimPlayerDeath(data.player_id)) {
      playPlayerDeathSound(deadPlayer.gender)
    }
    addCombatMessage({
      text: isDeadCurrentPlayer
        ? translate('combat.youSlain')
        : translate('combat.playerSlain', { name: deadPlayerName }),
      sender: 'system',
    })

    if (!isDeadCurrentPlayer) {
      remotePlayerManager.handleDead(data.player_id)
    }
  },
  PlayerRespawned(data, ctx) {
    const serverPlayer: ServerPlayer = data.player
    remoteObjectInteractions.delete(serverPlayer.id)
    stopPlayerInstrument(serverPlayer.id)
    console.log('Player respawned:', serverPlayer.id)
    const gameState = getGameState()
    const isCurrentPlayerRespawned =
      gameState.currentPlayer?.id === serverPlayer.id

    if (isCurrentPlayerRespawned) {
      const respawnPosition = new Vector3(
        serverPlayer.position.x,
        serverPlayer.position.y,
        serverPlayer.position.z
      )
      updatePlayer(serverPlayer.id, {
        position: respawnPosition,
        health: serverPlayer.health,
        maxHealth: serverPlayer.max_health,
      })
      // A death lands on the inn's floor; a talisman revive stays put.
      syncOwnFloor(
        serverPlayer.floor_level,
        serverPlayer.position.x,
        serverPlayer.position.z
      )
      requestCameraReset()
      addSystemMessage(translate('system.revived'))
      ctx.events.playerRelocated.emit(
        serverPlayer.position,
        serverPlayer.rotation
      )
    } else {
      // Respawns now travel across floors (for NPCs tending the sick
      // room); a player this client doesn't render is not ours to move.
      if (!gameState.otherPlayers.has(serverPlayer.id)) return
      updatePlayer(serverPlayer.id, toRemotePlayer(serverPlayer))
      addSystemMessage(
        translate('system.playerRevived', { name: serverPlayer.name })
      )
      remotePlayerManager.handleRespawn(
        serverPlayer.id,
        serverPlayer.position,
        serverPlayer.rotation
      )
      if (serverPlayer.object_type) {
        applyObjectInteraction(
          serverPlayer.id,
          serverPlayer.object_type,
          serverPlayer.position.x,
          serverPlayer.position.z,
          serverPlayer.object_id
        )
      }
    }
    ctx.events.playerRespawned.emit(serverPlayer.id)
    // After the idle transition the emit triggers, so it keeps the pose.
    if (isCurrentPlayerRespawned && serverPlayer.object_type) {
      respawnPoseRequest.set({
        objectType: serverPlayer.object_type,
        objectId: serverPlayer.object_id ?? null,
      })
    }
  },
  PlayerHealthUpdate(data) {
    const player = getGameState().currentPlayer
    const isCurrentPlayer = player?.id === data.player_id
    updatePlayer(data.player_id, {
      health: data.health,
      maxHealth: data.max_health,
      ...(isCurrentPlayer
        ? { lastRegenInfo: nextRegenInfo(player, data.health) }
        : {}),
    })
  },
  PlayerRadianceToggled(data) {
    updatePlayer(data.player_id, { radianceOn: data.enabled })
  },
  PlayerRageToggled(data) {
    updatePlayer(data.player_id, { raging: data.enabled })
  },
  PlayerMountChanged(data) {
    updatePlayer(data.player_id, { mount: data.mount })
  },
  PetShelter(data) {
    if (!watchMode) receiveShelter(data.state)
  },
  PlayerPetChanged(data) {
    updatePlayer(data.player_id, { pet: data.pet })
    if (!isSelfPlayer(data.player_id)) return
    clearPetWeightWarning()
    const shelter = get(petShelter)
    if (shelter?.pet && !shelter.boarded) {
      if (!data.pet) petShelter.set(null)
      else petShelter.set({ ...shelter, pet: data.pet })
    }
  },
  PlayerWetToggled(data) {
    if (!isSelfPlayer(data.player_id))
      updatePlayer(data.player_id, { wet: data.wet })
  },
  PlayerPetrifiedToggled(data) {
    updatePlayer(data.player_id, { petrified: data.petrified })
    if (data.petrified) playPetrifySound()
  },
  PlayerTitleChanged(data) {
    updatePlayer(data.player_id, { title: data.title ?? null })
  },
  PlayerAppearanceChanged(data) {
    updatePlayer(data.player_id, { appearance: data.appearance })
  },
  AppearanceChangeResult(data) {
    if (watchMode && !data.error && !get(salonSession)) openSalonFromChair()
    applySalonResult(data)
  },
  Bookmarks(data) {
    applyBookmarks(data.bookmarks)
  },
  BookmarkRefused(data) {
    refuseBookmark(data.error)
  },
  BlessResult(data) {
    applyBlessResult(data)
  },
  PlayerTitles(data) {
    earnedTitles.set(data.titles ?? [])
    const state = getGameState()
    if (state.currentPlayer) {
      updatePlayer(state.currentPlayer.id, { title: data.active ?? null })
    }
  },
  TitleEarned(data) {
    addSystemMessage(
      translate('system.titleEarned', {
        title: titleNameNow(data.title),
      })
    )
  },
  PlayerGearChanged(data) {
    if (!isSelfPlayer(data.player_id))
      updatePlayer(data.player_id, { gear: data.gear })
  },
  CapeDyePrompt(data) {
    capeDyeDialog.set({ instanceId: data.instance_id })
  },
  CapeTexturePrompt(data) {
    capeTextureDialog.set({ instanceId: data.instance_id })
  },
  PlayerLeveledUp(data) {
    queueLevelUp(data.player_id)
  },
  RespawnOptions(data) {
    respawnOptions.set(data)
  },
  EffectiveStatsUpdated(data) {
    localStr.set(Number(data.str))
    playerEffectiveStats.set({
      str: Number(data.str),
      guard: Number(data.guard),
      cha: Number(data.cha),
      int: Number(data.int),
      maxHpBonus: Number(data.max_hp_bonus ?? 0),
      criticalChancePercent: Number(data.critical_chance_percent),
    })
  },
  XpGained(data) {
    const previousPlayer = getGameState().currentPlayer
    const isCurrentPlayer = previousPlayer?.id === data.player_id
    const previousLevel =
      previousPlayer && previousPlayer.id === data.player_id
        ? previousPlayer.level
        : null
    const newTotalXp = Number(data.total_xp)
    const xpLost = Number(data.xp_lost ?? 0)
    // Ignore out-of-order lower XP totals from concurrent kill shares.
    const isStaleGain =
      xpLost === 0 &&
      isCurrentPlayer &&
      newTotalXp < (previousPlayer?.totalXp ?? 0)

    const source = data.source as XpSource
    const killedId: string | null =
      typeof source === 'object' ? source.Kill.monster_id : null
    // Hold kill XP until the monster's death animation starts.
    const heldForKill =
      isCurrentPlayer &&
      !isStaleGain &&
      data.xp_amount > 0 &&
      killedId !== null &&
      monsterManager.isDeathPending(killedId)
        ? killedId
        : null
    if (isCurrentPlayer && !heldForKill) releaseXpArrival()
    updatePlayer(data.player_id, {
      ...(isStaleGain || heldForKill
        ? {}
        : { level: data.new_level, totalXp: newTotalXp }),
      health: data.current_hp,
      maxHealth: data.max_hp,
      ...(isCurrentPlayer
        ? { lastRegenInfo: nextRegenInfo(previousPlayer, data.current_hp) }
        : {}),
    })
    const lines: string[] = []
    if (source === 'InnRecovery') {
      lines.push(
        translate('combat.xpRecovered', { amount: Number(data.xp_amount) })
      )
    } else if (data.xp_amount > 0) {
      lines.push(translate('combat.xpGained', { amount: data.xp_amount }))
    } else if (previousLevel !== null) {
      lines.push(
        xpLost > 0
          ? translate('combat.xpLost', { amount: xpLost })
          : translate('combat.deathPenalty')
      )
    }
    if (!isStaleGain) {
      if (data.leveled_up) {
        lines.push(translate('combat.levelUp', { level: data.new_level }))
      } else if (previousLevel !== null && data.new_level < previousLevel) {
        lines.push(translate('combat.levelDown', { level: data.new_level }))
      }
    }
    if (heldForKill) {
      const playerId = data.player_id
      queueXpArrival(
        { level: data.new_level, totalXp: newTotalXp, lines },
        heldForKill,
        (xp) => {
          const before = getGameState().currentPlayer?.level ?? xp.level
          updatePlayer(playerId, { level: xp.level, totalXp: xp.totalXp })
          if (xp.level > before) queueLevelUp(playerId)
          for (const text of xp.lines) addLocalCombatMessage(text)
        }
      )
    } else {
      for (const text of lines) addLocalCombatMessage(text)
      if (isCurrentPlayer && !isStaleGain && data.leveled_up)
        queueLevelUp(data.player_id)
    }
  },
  SkillsUpdate(data) {
    skillsStore.set(data.skills)
  },
  ManaUpdate(data) {
    manaState.set({ mana: data.mana, max_mana: data.max_mana })
  },
  TempHealthUpdate(data) {
    tempHealth.set(data.amount)
  },
  XpRecoveryUpdate(data) {
    setXpRecovery(
      Number(data.soup_xp),
      data.soup_secs_left,
      Number(data.buff_xp_left),
      data.buff_secs_left
    )
    const ended = data.ended as keyof typeof SOUP_END_MESSAGES | null
    if (ended) addLocalCombatMessage(translate(SOUP_END_MESSAGES[ended]))
  },
  HungerUpdate(data) {
    const prev = get(hungerState)
    const band = data.state as HungerBand
    hungerState.set({
      satiation: data.satiation,
      band,
      moveMult: data.move_mult,
      attackMult: data.attack_mult,
      carryMult: data.carry_mult,
    })
    if (prev && prev.band !== band) {
      addLocalCombatMessage(translate(HUNGER_BAND_MESSAGES[band]))
    }
  },
  InvisibilityChanged(data) {
    localInvisible.set(data.invisible === true)
  },
  BuffUpdate(data) {
    const before = get(activeBuffs)
    const next = timerSnapshot(data.buffs as AbilityTimer[])
    activeBuffs.set(next)
    if (
      next.guardian_ward &&
      (!before.guardian_ward ||
        next.guardian_ward - before.guardian_ward > 1000)
    ) {
      addLocalCombatMessage(translate('buff.guardianWardApplied'))
    } else if (!next.guardian_ward && before.guardian_ward) {
      addLocalCombatMessage(translate('buff.guardianWardExpired'))
    }
    for (const [id, key] of [
      ['rage', 'rage'],
      ['primal_roar', 'primalRoar'],
      ['battle_hymn', 'battleHymn'],
      ['radiance', 'radiance'],
      ['bow_mark', 'trueAim'],
    ] as const)
      if (!next[id] !== !before[id])
        addLocalCombatMessage(
          translate(`buff.${key}${next[id] ? 'Applied' : 'Expired'}`)
        )
  },
  InspectionResult(data) {
    inspectionResult.set(data.inspection as InspectionResult)
  },
  DebuffUpdate(data) {
    const now = Date.now()
    const prevIds = new Set(get(activeDebuffs).map((d) => d.id))
    const next: ActiveDebuff[] = (
      data.debuffs as { id: string; remaining_ms: number }[]
    ).map((d) => ({ id: d.id, until: now + Number(d.remaining_ms) }))
    activeDebuffs.set(next)
    const nextIds = new Set(next.map((d) => d.id))
    for (const id of nextIds) {
      if (!prevIds.has(id)) {
        addLocalCombatMessage(debuffPresentation(id).applied)
      }
    }
    for (const id of prevIds) {
      if (!nextIds.has(id)) {
        addLocalCombatMessage(debuffPresentation(id).expired)
      }
    }
  },
}

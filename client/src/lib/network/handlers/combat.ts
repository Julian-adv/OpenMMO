import {
  handleEstateDefenseEnded,
  handleEstateDefenseStatus,
  handleEstateDefenseWave,
  warHornBlown,
} from '../../stores/estateDefenseStore'
import { playerHealthDisplay } from '../../stores/playerHealthDisplay'
import { chargeImpactMs } from '../../stores/chargeStrikeStore'
import { translate, type MessageKey } from '../../i18n'
import {
  handleFieldBossSleeping,
  handleFieldBossWaking,
  handleFieldRaidNotice,
} from '../altarMessages'
import { playGroundEruption } from '../../stores/groundEruptionStore'
import { MONSTER_SKILL_DEFS } from '../../data/monsterSkills'
import { attackLog, daggerSkippedLog } from '../combatLog'
import {
  acknowledgeDaggerSkill,
  clearDaggerCast,
  daggerSkillState,
  playDaggerSkill,
} from '../../stores/daggerSkillStore'
import {
  applyAbilityCooldowns,
  abilityPending,
  updateBowMark,
  queueAbilityEffect,
  queuePrayerPose,
  type AbilityEffectEvent,
} from '../../stores/abilityStore'
import {
  DOUBLE_SLASH,
  GUARDIAN_WARD,
  abilityRequirementsNotMet,
  abilityEquipmentNotMet,
  abilityDisplayName,
  type AbilityTimer,
} from '../../data/abilities'
import {
  updatePlayer,
  reportSkillFailure,
  addCombatMessage,
  isFocalPlayer,
} from '../../stores/gameStore'
import { remotePlayerManager } from '../../managers/remotePlayerManager'
import { playBattleMusicOnHit } from '../../managers/bgmManager'
import {
  playPlayerDeathSound,
  playPlayerHurtSound,
  playPropSound,
  playSwordHitSound,
  playSwordMissSound,
  playWildlifeMissSound,
  playWolfHowl,
} from '../../managers/sfxManager'
import { monsterManager } from '../../managers/monsterManager'
import { getItemDef } from '../../data/itemDefs'
import { getMonsterDef } from '../../data/monsterDefs'
import { getMaterialMissSoundUrl } from '../../data/materialImpactSounds'
import { combatController } from '../../managers/combatController'
import type { Position, ServerMonster } from '../networkTypes'
import {
  type HandlerMap,
  actorName,
  addLocalCombatMessage,
  claimPlayerDeath,
  getGameState,
  isSelfPlayer,
  localFloorLevel,
} from './context'
import { listenerGain, playBattleHymnTune } from './audio'

function emitFocalPlayerDamageInfo(
  playerId: number,
  damage: number,
  hit: boolean,
  currentHealth: number,
  delayMs: number
) {
  const applyImpact = isSelfPlayer(playerId)
    ? playerHealthDisplay.prepareImpact(playerId, hit, currentHealth)
    : null
  const emit = () => {
    const state = getGameState()
    if (!isFocalPlayer(playerId, state)) return
    const target =
      state.currentPlayer?.id === playerId
        ? state.currentPlayer
        : state.otherPlayers.get(playerId)
    if (!target || (applyImpact && !applyImpact())) return

    updatePlayer(playerId, {
      lastDamageInfo: {
        damage,
        hit,
        trigger: (target.lastDamageInfo?.trigger ?? 0) + 1,
      },
    })
  }

  if (delayMs > 0) {
    globalThis.setTimeout(emit, delayMs)
  } else {
    emit()
  }
}

function emitPlayerHit(
  playerId: number,
  isCurrentPlayer: boolean,
  delayMs: number
) {
  const bump = () => {
    if (!isCurrentPlayer) {
      remotePlayerManager.handleHit(playerId)
      return
    }
    const player = getGameState().currentPlayer
    if (player?.id === playerId) {
      if (player.health > 0) playBattleMusicOnHit()
      updatePlayer(playerId, { hitCounter: (player.hitCounter ?? 0) + 1 })
    }
  }

  if (delayMs > 0) {
    globalThis.setTimeout(bump, delayMs)
  } else {
    bump()
  }
}

const DAGGER_REJECTION_MESSAGES: Record<string, MessageKey> = {
  cooldown: 'combat.skillCoolingDown',
  attack_cooldown: 'combat.attackCooldown',
  invalid_target: 'combat.invalid_target',
  out_of_range: 'combat.out_of_range',
  attacker_dead: 'combat.attackerDead',
  busy: 'combat.busy',
}

const ATTACK_REJECTION_MESSAGES: Record<string, MessageKey> = {
  invalid_target: 'combat.invalid_target',
  out_of_range: 'combat.out_of_range',
  attacker_dead: 'combat.attackerDead',
  out_of_ammo: 'combat.outOfAmmo',
}

function addPlayerCombatMessage(playerId: number, text: string, hit: boolean) {
  const state = getGameState()
  const local = state.currentPlayer?.id === playerId
  addCombatMessage({
    text,
    sender: local ? 'local' : 'remote',
    name: local
      ? translate('chat.you')
      : state.otherPlayers.get(playerId)?.name || translate('chat.unknown'),
    hit,
  })
}

export function reportAttackRejected(reason: string) {
  const reasonKey = Object.hasOwn(ATTACK_REJECTION_MESSAGES, reason)
    ? ATTACK_REJECTION_MESSAGES[reason]
    : undefined
  addCombatMessage({
    text: translate('combat.attackRejected', {
      reason: reasonKey ? translate(reasonKey) : reason,
    }),
    sender: 'local',
    name: translate('chat.you'),
    hit: false,
  })
}

export function reactToMonsterBlow(
  playerId: number,
  hit: boolean,
  damage: number,
  currentHealth: number,
  delayMs: number,
  groan = true
) {
  const gameState = getGameState()
  const isCurrentPlayer = gameState.currentPlayer?.id === playerId
  const target = isCurrentPlayer
    ? gameState.currentPlayer
    : gameState.otherPlayers.get(playerId)
  if (isFocalPlayer(playerId, gameState)) {
    emitFocalPlayerDamageInfo(playerId, damage, hit, currentHealth, delayMs)
  }
  if (!hit || damage <= 0 || !target) return
  if (currentHealth <= 0) {
    if (claimPlayerDeath(playerId)) playPlayerDeathSound(target.gender)
  } else {
    if (groan) playPlayerHurtSound(target.gender, delayMs)
    emitPlayerHit(playerId, isCurrentPlayer, delayMs)
  }
}

function playMonsterMissSound(monsterId: string, delayMs: number) {
  const monster = monsterManager.monsters.get(monsterId)
  const def = monster && getMonsterDef(monster.type)
  if (def?.attackSound) return
  if (monster && def?.model.startsWith('wildlife/')) {
    playWildlifeMissSound(
      monster.type,
      listenerGain(monster.position, monster.floorLevel ?? 0),
      delayMs
    )
    return
  }

  const material = def?.weapon ? getItemDef(def.weapon)?.material : undefined
  playSwordMissSound(getMaterialMissSoundUrl(material), delayMs)
}

function markMonsterSkillSpots(
  monsterId: string,
  skill: string,
  spots: Position[],
  radius: number
) {
  const marks = MONSTER_SKILL_DEFS[skill]?.marks
  const monster = monsterManager.monsters.get(monsterId)
  if (!marks || !monster) return
  const startedAt = Date.now()
  for (const position of spots) {
    playGroundEruption({
      position,
      floorLevel: monster.floorLevel ?? 0,
      radius,
      startedAt,
      impactMs: marks.impactMs,
      lingerMs: marks.lingerMs,
      sound: marks.sound,
      crystal: marks.crystal,
    })
  }
}

function handleHealingPrayed(
  casterId: number,
  targetId: number | null,
  monsterId: string | null,
  amount: number
) {
  queuePrayerPose(casterId)
  const state = getGameState()
  const selfId = state.currentPlayer?.id
  if (monsterId) {
    monsterManager.handleStruck(monsterId, casterId, amount)
    if (casterId === selfId)
      addCombatMessage({
        text: translate('combat.prayerSeared', { damage: amount }),
        sender: 'local',
        hit: true,
      })
    return
  }
  if (targetId === null) return
  // Your own +N comes from the `PlayerHealthUpdate` diff.
  const target = state.otherPlayers.get(targetId)
  if (target)
    updatePlayer(targetId, {
      lastRegenInfo: {
        damage: amount,
        hit: true,
        trigger: (target.lastRegenInfo?.trigger ?? 0) + 1,
      },
    })
  if (casterId !== selfId && targetId !== selfId) return
  let text = translate('combat.prayerHealedSelf', { amount })
  if (casterId !== targetId)
    text =
      casterId === selfId
        ? translate('combat.prayerHealed', {
            amount,
            name: actorName(targetId),
          })
        : translate('combat.prayerHealedYou', {
            amount,
            name: actorName(casterId),
          })
  addLocalCombatMessage(text)
}

const SKILL_HURT_SOUNDS = 3

function handleMonsterSkillStruck(
  victims: { player_id: number; damage: number; current_health: number }[],
  burn: boolean
) {
  const selfId = getGameState().currentPlayer?.id
  const own = victims.find((v) => v.player_id === selfId)
  let groans = own ? 1 : 0
  for (const v of victims) {
    reactToMonsterBlow(
      v.player_id,
      true,
      v.damage,
      v.current_health,
      0,
      v === own || (!burn && groans++ < SKILL_HURT_SOUNDS)
    )
  }
  // Magma burns every second; only its own victim needs the line.
  if (burn && !own) return
  addCombatMessage({
    text: own
      ? translate('combat.skillStruckYou', {
          count: victims.length,
          damage: own.damage,
        })
      : translate('combat.skillStruck', { count: victims.length }),
    sender: 'system',
    name: translate('combat.monster'),
    hit: true,
  })
}

export const combatHandlers: HandlerMap = {
  MonsterSpawned(data) {
    monsterManager.spawnWithId(data.monster as ServerMonster)
  },
  MonsterMoved(data) {
    monsterManager.updateMonsterFromNetwork(
      data.monster_id,
      data.position,
      data.rotation,
      data.state,
      data.target_position,
      data.chasing,
      combatController.targetMonsterId === data.monster_id
    )
  },
  MonsterRemoved(data) {
    monsterManager.remove(data.monster_id)
  },
  MonsterDead(data) {
    monsterManager.handleMonsterDead(
      data.monster_id,
      data.dropped_weapon_item_def_id
    )
  },
  MonsterHealthUpdate(data) {
    monsterManager.handleMonsterHealth(
      data.monster_id,
      data.health,
      data.max_health
    )
  },
  PlayerAttacked(data) {
    const isLocalAttacker = isSelfPlayer(data.player_id)
    if (data.dagger_strike == null && !data.charge) {
      clearDaggerCast(data.player_id)
      remotePlayerManager.handleAttack(data.player_id)
      if (isLocalAttacker) combatController.attackConfirmed(data.monster_id)
    }

    addPlayerCombatMessage(
      data.player_id,
      attackLog(
        data.roll,
        data.hit,
        data.damage,
        data.dagger_strike,
        data.critical,
        data.effective
      ),
      data.hit
    )

    monsterManager.handleMonsterAttacked(
      data.monster_id,
      data.player_id,
      data.hit,
      data.damage,
      {
        ammoItemDefId: data.ammo_item_def_id,
        daggerSkill: data.dagger_strike != null,
        critical: data.critical,
        chargeImpactMs: data.charge
          ? chargeImpactMs(data.player_id)
          : undefined,
        effective: data.effective,
      }
    )
  },
  PlayerSwung(data) {
    remotePlayerManager.handleAttack(data.player_id)
  },
  DaggerDoubleSlashStarted(data) {
    playDaggerSkill(data.player_id)
    if (isSelfPlayer(data.player_id)) {
      acknowledgeDaggerSkill(data.cooldown_ms)
      combatController.attackConfirmed(data.monster_id)
    } else {
      remotePlayerManager.handleAttack(data.player_id)
    }
  },
  DaggerDoubleSlashSkipped(data) {
    addPlayerCombatMessage(
      data.player_id,
      daggerSkippedLog(data.strike, data.reason),
      false
    )
  },
  DaggerDoubleSlashRejected(data) {
    const playerId = getGameState().currentPlayer?.id
    if (playerId !== undefined) clearDaggerCast(playerId)
    if (data.cooldown_ms > 0) acknowledgeDaggerSkill(data.cooldown_ms)
    else daggerSkillState.update((state) => ({ ...state, queued: false }))
    const reasonKey = Object.hasOwn(DAGGER_REJECTION_MESSAGES, data.reason)
      ? DAGGER_REJECTION_MESSAGES[data.reason]
      : undefined
    reportSkillFailure(
      data.reason === 'dagger_required' || data.reason === 'rogue_required'
        ? abilityRequirementsNotMet(abilityDisplayName(DOUBLE_SLASH.id))
        : translate('combat.doubleSlashRejected', {
            reason: reasonKey ? translate(reasonKey) : data.reason,
          })
    )
  },
  PlayerAttackRejected(data) {
    combatController.attackRejected(data.monster_id, data.reason)
    if (data.reason === 'invalid_target') {
      const monster = monsterManager.monsters.get(data.monster_id)
      // Corpse rejections must not cut short impact or death animations.
      if (monster && monster.state !== 'dead' && !monster.isDeadPending) {
        monsterManager.remove(data.monster_id)
      }
    }
    reportAttackRejected(data.reason)
  },
  PlayerAttackStopped(data) {
    combatController.attackStopped(data.monster_id, data.request_id)
  },
  MonsterStunned(data) {
    monsterManager.handleMonsterStunned(
      data.monster_ids,
      Number(data.duration_ms)
    )
  },
  BattleHymnStarted(data) {
    playBattleHymnTune(
      data.player_id,
      data.position,
      data.floor_level,
      data.tune
    )
  },
  HealingPrayed(data) {
    handleHealingPrayed(
      data.player_id,
      data.target_player_id,
      data.monster_id,
      data.amount
    )
  },
  MonsterSlowed(data) {
    monsterManager.handleMonsterSlowed(
      data.monster_id,
      data.move_mult,
      Number(data.duration_ms)
    )
  },
  MonsterSkillStarted(data) {
    monsterManager.handleMonsterSkillStarted(
      data.monster_id,
      data.skill,
      data.rotation,
      data.range,
      data.half_angle
    )
    markMonsterSkillSpots(
      data.monster_id,
      data.skill,
      data.spots,
      data.spot_radius
    )
  },
  MonsterSwung(data) {
    monsterManager.handleMonsterAttackStarted(data.monster_id, 0, data.at)
  },
  MonsterGroundStrike(data) {
    monsterManager.handleMonsterAttackStarted(
      data.monster_id,
      250,
      data.position
    )
    const striker = monsterManager.monsters.get(data.monster_id)
    playGroundEruption({
      position: data.position,
      floorLevel: data.floor_level,
      radius: data.radius,
      startedAt: Date.now(),
      impactMs: data.impact_ms,
      sound: striker && getMonsterDef(striker.type)?.rangedAttackSound,
    })
  },
  MonsterSkillStruck(data) {
    handleMonsterSkillStruck(data.victims, data.burn)
  },
  MonsterSkillReflected(data) {
    addPlayerCombatMessage(
      data.player_id,
      translate('combat.skillReflected', { damage: data.damage }),
      true
    )
    monsterManager.handleMonsterAttacked(
      data.monster_id,
      data.player_id,
      true,
      data.damage,
      { chargeImpactMs: 0 }
    )
  },
  MonsterDormant(data) {
    monsterManager.handleMonsterDormant(data.monster_id, data.dormant)
  },
  WolfHowled(data) {
    monsterManager.handleWolfHowled(data.monster_id)
    playWolfHowl(listenerGain(data.position, 0))
  },
  MonsterStared(data) {
    const state = getGameState()
    monsterManager.handleMonsterAttackStarted(
      data.monster_id,
      0,
      state.currentPlayer?.id === data.player_id
        ? state.currentPlayer?.position
        : remotePlayerManager.players.get(data.player_id)?.position
    )
  },
  MonsterAttackedPlayer(data) {
    const gameState = getGameState()
    const isCurrentPlayer = gameState.currentPlayer?.id === data.player_id
    const target = isCurrentPlayer
      ? gameState.currentPlayer
      : gameState.otherPlayers.get(data.player_id)
    const targetPos = isCurrentPlayer
      ? gameState.currentPlayer?.position
      : remotePlayerManager.players.get(data.player_id)?.position
    // Ground strikes already played their swing and eruption.
    if (!data.ranged) {
      monsterManager.handleMonsterAttackStarted(data.monster_id, 250, targetPos)
    }

    const impactDelayMs = data.ranged
      ? 0
      : monsterManager.getMonsterAttackDamageTextDelayMs(data.monster_id)

    reactToMonsterBlow(
      data.player_id,
      data.hit,
      data.damage,
      data.current_health,
      impactDelayMs
    )
    if (!data.hit && !data.ranged) {
      playMonsterMissSound(data.monster_id, impactDelayMs)
    }
    updatePlayer(data.player_id, {
      health: data.current_health,
    })

    const monsterTargetName = isCurrentPlayer
      ? translate('chat.you')
      : (target?.name ?? translate('chat.unknown'))
    addCombatMessage({
      text: data.hit
        ? translate('combat.monsterHit', {
            roll: data.roll,
            name: monsterTargetName,
            damage: data.damage,
          })
        : translate('combat.miss', { roll: data.roll }),
      sender: 'system',
      name: translate('combat.monster'),
      hit: data.hit,
    })
  },
  FieldRaidNotice(data) {
    handleFieldRaidNotice(data)
  },
  FieldBossWaking(data) {
    handleFieldBossWaking(data)
  },
  FieldBossSleeping(data) {
    handleFieldBossSleeping(data)
  },
  WarHornBlown(data) {
    if (localFloorLevel() === 0)
      warHornBlown.emit(data.player_id, listenerGain(data.position, 0))
  },
  EstateDefenseStatus(data) {
    if (handleEstateDefenseStatus(data.state)) playSwordHitSound()
  },
  EstateDefenseWave(data) {
    handleEstateDefenseWave(data.spawns, data.rise_in_ms, data.leader)
  },
  EstateDefenseEnded(data) {
    handleEstateDefenseEnded(
      data.estate_id,
      data.banner,
      data.outcome,
      data.open_in_ms,
      data.vanished,
      data.vanish_in_ms
    )
    if (data.outcome !== 'held') playPropSound('defenseLost')
  },
  AbilityCooldowns(data) {
    applyAbilityCooldowns(data.cooldowns as AbilityTimer[])
  },
  BowMarkUpdate(data) {
    updateBowMark(data.monster_id, Number(data.remaining_ms))
  },
  AbilityRejected(data) {
    abilityPending.set({})
    const name = abilityDisplayName(data.ability)
    let text: string
    if (data.reason === 'not_enough_mana') text = translate('skillFailure.mana')
    else if (data.reason === 'out_of_range')
      text = translate('skillFailure.range')
    else if (data.reason === 'too_close')
      text = translate('skillFailure.tooClose')
    else if (data.reason === 'blocked') text = translate('skillFailure.blocked')
    else if (data.reason === 'full_health')
      text = translate('skillFailure.fullHealth')
    else if (data.reason === 'not_undead')
      text = translate('skillFailure.notUndead')
    else if (data.reason === 'interrupted')
      text = translate('skillFailure.interrupted', { name })
    else if (data.reason === 'cooldown')
      text = translate('skillFailure.cooldown', { name })
    else if (data.reason === 'equipment')
      text = abilityEquipmentNotMet(data.ability)
    else text = abilityRequirementsNotMet(name)
    reportSkillFailure(text)
  },
  AbilityUsed(data) {
    if (
      data.ability === GUARDIAN_WARD.id ||
      data.ability === 'radiance' ||
      data.ability === 'primal_roar'
    )
      queueAbilityEffect(data as Omit<AbilityEffectEvent, 'startedAt'>)
  },
}

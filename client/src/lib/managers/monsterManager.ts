import { SvelteMap } from 'svelte/reactivity'
import { hmrSingleton } from '../utils/hmr'
import * as THREE from 'three'
import { get } from 'svelte/store'
import { gameStore, isFocalPlayer, type GameState } from '../stores/gameStore'
import { inventoryStore } from '../stores/inventoryStore'
import { partyRoster } from '../stores/partyStore'
import { remotePlayerManager } from './remotePlayerManager'
import { isDeer, isHoofed, type MonsterData } from '../types/Monster'
import type { ServerMonster } from '../network/networkTypes'
import {
  getMonsterDef,
  monsterGait,
  monsterWalkStepMeters,
} from '../data/monsterDefs'
import { getItemDef, isRangedWeapon } from '../data/itemDefs'
import { flightMsFor, requestArrow } from '../stores/arrowStore'
import {
  getMaterialHitSoundUrl,
  getMaterialMissSoundUrl,
} from '../data/materialImpactSounds'
import { dungeonManager } from './dungeonManager'
import { SLEEP_SINK_MS } from '../effects/dormant-sleep'
import { housingManager } from './housingManager'
import { chaseDistanceCorrection, computeChaseAim } from './chase-aim'
import { travelDistance } from '../utils/autoTravel'
import type { Position } from '../utils/movementUtils'
import type { TerrainHeightManager } from './terrainHeightManager'
import {
  playMonsterDeathSound,
  playMonsterSound,
  playBowSound,
  playSwordHitSound,
  playSwordMissSound,
} from './sfxManager'
import { clearXpArrival, releaseXpArrival } from './xpArrival'
import {
  deer_turn,
  monster_body_engage_point,
  monster_radial_point,
  passability_remove_monster_body,
  passability_set_monster_body,
} from '../wasm/onlinerpg_shared'
import { MONSTER_SKILL_DEFS } from '../data/monsterSkills'
import {
  shortestWrappedDeltaX,
  unwrapWorldXNear,
  wrapWorldX,
} from '../terrain/world-wrap'
import {
  DAMAGE_TEXT_AFTER_IMPACT_MS,
  PLAYER_RANGED_DRAW_DELAY_MS,
  PLAYER_RANGED_IMPACT_DELAY_MS,
  DEFAULT_MONSTER_ATTACK_IMPACT_DELAY_MS,
  PLAYER_ATTACK_IMPACT_DELAY_MS,
  SWORD_MISS_DELAY_MS,
} from '../data/combatTiming'
type MonsterState = MonsterData['state']

const MONSTER_POSITION_EPSILON = 0.001
const SYNC_STRIDE_METERS = 0.45
const SYNC_BLEND_MAX_METERS = 12
const CHASE_SYNC_MS = 500
const SYNC_CATCHUP_FRACTION = 0.5 // of move speed, while moving
const SYNC_IDLE_ABSORB_MPS = 2.0
const COMBAT_IDLE_HOLD_MS = 2500
const SYNC_COMBAT_ABSORB_MPS = 5.0
// Backstop for a pending death whose hit clip never reports completion.
const DEAD_PENDING_TIMEOUT_MS = 2000

function bearingTo(
  from: Pick<Position, 'x' | 'z'>,
  to: Pick<Position, 'x' | 'z'>
): number | undefined {
  const dx = shortestWrappedDeltaX(from.x, to.x)
  const dz = to.z - from.z
  return Math.hypot(dx, dz) > MONSTER_POSITION_EPSILON
    ? Math.atan2(dx, dz)
    : undefined
}

class MonsterManager {
  monsters = new SvelteMap<string, MonsterData>()
  heightManager: TerrainHeightManager | null = null
  onKillPhase?: (
    type: string,
    phase: 'received' | 'impact' | 'damage' | 'fall'
  ) => void
  /** Living solid bodies, sealed in the wasm passability cache like the
   *  server's. Their facing never changes. */
  private bodies = new Set<string>()

  private removeBody(id: string) {
    if (this.bodies.delete(id)) passability_remove_monster_body(id)
  }

  engagePosition(monster: MonsterData, from: Position): Position {
    const { id, type } = monster
    const position = monster.serverCombatPosition ?? monster.position
    const point =
      this.bodies.has(id) && monster_body_engage_point(id, from.x, from.z)
    const radius = getMonsterDef(type)?.bodyRadius ?? 0
    const at = radius
      ? monster_radial_point(
          point ? point[0] : position.x,
          point ? point[1] : position.z,
          radius,
          from.x,
          from.z
        )
      : point
    return at ? { x: at[0], y: position.y, z: at[1] } : position
  }

  /** Keep the current height until terrain is available. */
  private monsterGroundYOrNull(
    monster: MonsterData,
    x: number,
    z: number,
    fallbackY: number
  ): number | null {
    const fl = monster.floorLevel ?? 0
    if (fl < 0) {
      return dungeonManager.floorHeightAt(-fl, x, z) ?? fallbackY
    }
    if (!this.heightManager) return fallbackY
    const y = this.heightManager.groundYOrNull(x, z)
    const footprint = getMonsterDef(monster.type)?.footprint
    if (y === null || fl !== 0 || !footprint) return y
    return this.lowestUnderBody(monster, footprint, x, z, y)
  }

  /** `halfWidth|front|back` → body-frame sample points (corners, edge
   *  midpoints), parsed once per footprint. */
  private bodySamples = new Map<string, [number, number][]>()
  /** Last settled height per bodied monster; they rarely move or turn. */
  private bodyGround = new Map<
    string,
    { x: number; z: number; rotation: number; y: number }
  >()

  /** A body on a slope settles to its lowest corner, so no edge floats over
   *  the downhill side. `footprint` is `halfWidth|front|back` (monsters.csv). */
  private lowestUnderBody(
    monster: MonsterData,
    footprint: string,
    x: number,
    z: number,
    centerY: number
  ): number {
    const { rotation } = monster
    const cached = this.bodyGround.get(monster.id)
    if (
      cached &&
      cached.x === x &&
      cached.z === z &&
      cached.rotation === rotation
    )
      return cached.y
    let samples = this.bodySamples.get(footprint)
    if (!samples) {
      const [halfWidth, front, back] = footprint.split('|').map(Number)
      samples = [-halfWidth, 0, halfWidth].flatMap((lx) =>
        [front, 0, -back].map((lz): [number, number] => [lx, lz])
      )
      this.bodySamples.set(footprint, samples)
    }
    const s = Math.sin(rotation)
    const c = Math.cos(rotation)
    let lowest = centerY
    let complete = true
    for (const [lx, lz] of samples) {
      const y = this.heightManager!.groundYOrNull(
        wrapWorldX(x + lx * c + lz * s),
        z - lx * s + lz * c
      )
      if (y === null) complete = false
      else if (y < lowest) lowest = y
    }
    // Unloaded tiles may hold a lower corner; ask again next frame.
    if (complete) this.bodyGround.set(monster.id, { x, z, rotation, y: lowest })
    return lowest
  }

  private monsterGroundY(monster: MonsterData, x: number, z: number): number {
    const y = monster.position.y
    return this.monsterGroundYOrNull(monster, x, z, y) ?? y
  }

  /** Ground-resolved position, or null while terrain is loading. */
  private snapToMonsterGround(
    monster: MonsterData,
    position: { x: number; y: number; z: number }
  ): Position | null {
    const y = this.monsterGroundYOrNull(
      monster,
      position.x,
      position.z,
      position.y
    )
    if (y === null) return null
    return { x: position.x, y, z: position.z }
  }

  spawnWithId(monster: ServerMonster) {
    const { id, monster_type: type } = monster
    const spawnDead = monster.state === 'dead'
    const existing = this.monsters.get(id)
    if (existing) {
      // A corpse can re-enter before the previous movement finishes.
      if (!spawnDead || this.isGone(id)) return
      this.drop(id)
    }

    const def = getMonsterDef(type)
    const record: MonsterData = {
      id,
      type,
      position: monster.position,
      rotation: def?.footprint || isDeer(type) ? monster.rotation : 0,
      state: spawnDead ? 'dead' : 'idle',
      moveSpeed: def?.walkSpeed ?? 1,
      attackCounter: 0,
      hitCounter: 0,
      health: monster.health ?? 10,
      maxHealth: monster.max_health ?? 10,
      floorLevel: monster.floor_level ?? 0,
      dormant: !spawnDead && !!monster.dormant,
      scale: monster.scale ?? undefined,
    }
    this.monsters.set(id, record)
    const { x, y, z } = monster.position
    if (
      def?.footprint &&
      !spawnDead &&
      record.floorLevel === 0 &&
      passability_set_monster_body(id, def.footprint, x, y, z, monster.rotation)
    )
      this.bodies.add(id)
  }

  /** A sleeping boss outlives its removal until its sink ends. */
  remove(id: string) {
    if (this.monsters.get(id)?.sinkAt === undefined) this.drop(id)
  }

  private drop(id: string) {
    this.monsters.delete(id)
    this.removeBody(id)
    this.bodyGround.delete(id)
  }

  // Whether a killing blow should play the hit reaction before the death clip.
  // Defaults to true; monsters with an awkward hit clip opt out via the def.
  private deathPlaysHitFor(monster: MonsterData): boolean {
    return getMonsterDef(monster.type)?.deathPlaysHit ?? true
  }

  private playPendingSwordHitSound(monster: MonsterData) {
    if (!monster.pendingSwordHitSoundUrl) return

    playSwordHitSound(monster.pendingSwordHitSoundUrl)
    monster.pendingSwordHitSoundUrl = undefined
  }

  // Rides the killing blow's contact frame; the death clip lands much later.
  private playDeathSound(monster: MonsterData) {
    this.onKillPhase?.(monster.type, 'impact')
    const url = getMonsterDef(monster.type)?.deathSound
    if (url) playMonsterDeathSound(url)
  }

  /** This kill is still on its way down (waiting out the blade's impact or
   *  the hit reaction), so its XP has a moment to wait for. */
  isDeathPending(id: string): boolean {
    return this.monsters.get(id)?.isDeadPending === true
  }

  handleMonsterDead(id: string, droppedWeaponItemDefId?: string | null) {
    this.removeBody(id)
    const monster = this.monsters.get(id)
    if (monster) {
      this.onKillPhase?.(monster.type, 'received')
      monster.droppedWeaponItemDefId = droppedWeaponItemDefId ?? undefined
      const hidden = typeof document !== 'undefined' && document.hidden
      const deathPlaysHit = this.deathPlaysHitFor(monster)
      if (!hidden && monster.impactDelay && monster.impactDelay > 0) {
        monster.isDeadPending = true
        monster.deadPendingTimer = 0
        monster.deadPendingDeadline =
          Date.now() + monster.impactDelay + DEAD_PENDING_TIMEOUT_MS
      } else if (
        !hidden &&
        monster.state === 'hit' &&
        monster.isLastHitSuccess &&
        deathPlaysHit
      ) {
        this.playDeathSound(monster)
        monster.isDeadPending = true
        monster.deadPendingDeadline = Date.now() + DEAD_PENDING_TIMEOUT_MS
        this.restartHitClip(monster)
      } else {
        if (!hidden) this.playDeathSound(monster)
        monster.impactDelay = 0
        monster.isDeadPending = false
        monster.deadPendingDeadline = undefined
        this.applyMonsterPose(monster, { state: 'dead' })
      }
      this.monsters.set(id, { ...monster })
    }
  }

  handleMonsterHealth(id: string, health: number, maxHealth: number) {
    const monster = this.monsters.get(id)
    if (!monster) return
    this.monsters.set(id, { ...monster, health, maxHealth })
  }

  handleMonsterHitFinished(id: string) {
    const monster = this.monsters.get(id)
    if (!monster?.isDeadPending || monster.state !== 'hit') return

    this.finishPendingDeath(monster)
  }

  private finishPendingDeath(monster: MonsterData) {
    monster.impactDelay = 0
    monster.isDeadPending = false
    monster.deadPendingDeadline = undefined
    this.applyMonsterPose(monster, { state: 'dead' })
    this.monsters.set(monster.id, { ...monster })
  }

  // Restarts the flinch clip (a bump forces the component to replay it even
  // when the state is already 'hit') and re-opens the pending-death window.
  private restartHitClip(monster: MonsterData) {
    monster.hitCounter = (monster.hitCounter ?? 0) + 1
    monster.deadPendingTimer = 0
  }

  private landHit(monster: MonsterData) {
    // Keep the stride playing when an arrow catches a moving animal.
    if (
      isHoofed(monster.type) &&
      this.isMovementState(monster.state) &&
      !monster.standingStill
    ) {
      this.playPendingSwordHitSound(monster)
    } else {
      this.applyMonsterPose(monster, { state: 'hit' })
    }
    this.restartHitClip(monster)
  }

  handleMonsterAttacked(
    monsterId: string,
    playerId: number,
    hit: boolean,
    damage: number,
    options: {
      /** The round the server spent, so the arrow drawn is the one that left
       *  the quiver — a remote shooter's bag is not visible from here. */
      ammoItemDefId?: string | null
      daggerSkill?: boolean
      critical?: boolean
      /** Valhalla Charge: the blade lands as the dash arrives. */
      chargeImpactMs?: number
      effective?: boolean
    } = {}
  ) {
    const {
      ammoItemDefId,
      daggerSkill = false,
      critical = false,
      chargeImpactMs,
      effective = false,
    } = options
    const monster = this.monsters.get(monsterId)
    if (!monster || monster.state === 'dead') return

    // Resolve the attacker's weapon from local inventory or remote state.
    const state = get(gameStore)
    const isLocalPlayerAttack = playerId === state.currentPlayer?.id
    const isFocalPlayerAttack = isFocalPlayer(playerId, state)
    const weaponItemDefId = isLocalPlayerAttack
      ? get(inventoryStore).equipped.main_hand?.item_def_id
      : (state.otherPlayers.get(playerId)?.gear.main_hand ?? undefined)
    const ranged = isRangedWeapon(weaponItemDefId)
    const audibleHit =
      hit &&
      (daggerSkill || !ranged) &&
      (isFocalPlayerAttack ||
        get(partyRoster)?.members.some((member) => member.id === playerId))

    if (daggerSkill) {
      monster.targetPlayerId = playerId
      monster.isLastHitSuccess = hit
      if (isFocalPlayerAttack) {
        this.emitDamageText(monster, damage, hit, critical, effective)
      }
      if (audibleHit) {
        playSwordHitSound(
          getMaterialHitSoundUrl('metal', getMonsterDef(monster.type)?.material)
        )
      }
      if (!hit) playSwordMissSound(getMaterialMissSoundUrl('metal'), 0)
      if (hit) this.landHit(monster)
      this.monsters.set(monsterId, { ...monster })
      return
    }

    // A ranged shot resolves when its arrow lands, so everything the impact
    // drives waits out the flight on top of the release.
    const shooter = isLocalPlayerAttack
      ? state.currentPlayer?.position
      : remotePlayerManager.players.get(playerId)?.position
    const flightMs = ranged
      ? flightMsFor(
          Math.hypot(
            shortestWrappedDeltaX(
              shooter?.x ?? monster.position.x,
              monster.position.x
            ),
            monster.position.z - (shooter?.z ?? monster.position.z)
          )
        )
      : 0
    monster.impactDelay = ranged
      ? PLAYER_RANGED_IMPACT_DELAY_MS + flightMs
      : chargeImpactMs !== undefined
        ? Math.max(1, chargeImpactMs)
        : PLAYER_ATTACK_IMPACT_DELAY_MS
    monster.targetPlayerId = playerId
    monster.isLastHitSuccess = hit
    const weaponMaterial = weaponItemDefId
      ? getItemDef(weaponItemDefId)?.material
      : undefined
    // Bow material describes the stave, so skip melee impact sounds for arrows.
    if (audibleHit) {
      const monsterMaterial = getMonsterDef(monster.type)?.material
      monster.pendingSwordHitSoundUrl = getMaterialHitSoundUrl(
        weaponMaterial,
        monsterMaterial
      )
    } else {
      monster.pendingSwordHitSoundUrl = undefined
    }
    if (ranged) {
      playBowSound('draw', PLAYER_RANGED_DRAW_DELAY_MS)
      playBowSound('release', PLAYER_RANGED_IMPACT_DELAY_MS)
      // GameScene reads the bow's position at release time.
      window.setTimeout(
        () =>
          requestArrow({ playerId, monsterId, hit, flightMs, ammoItemDefId }),
        PLAYER_RANGED_IMPACT_DELAY_MS
      )
    } else if (!hit) {
      // Every swing that misses whooshes, another player's included.
      playSwordMissSound(
        getMaterialMissSoundUrl(weaponMaterial),
        chargeImpactMs ?? SWORD_MISS_DELAY_MS
      )
    }
    if (isFocalPlayerAttack) {
      monster.pendingDamageText = {
        delay: monster.impactDelay + DAMAGE_TEXT_AFTER_IMPACT_MS,
        damage,
        hit,
        critical,
        effective,
      }
    }

    // Trigger reactivity
    this.monsters.set(monsterId, { ...monster })
  }

  /** Struck without a swing (Healing Prayer searing an undead, a rolling
   *  cart): it flinches `delayMs` from now. */
  handleStruck(
    monsterId: string,
    playerId: number,
    damage: number,
    delayMs = 0
  ) {
    const monster = this.monsters.get(monsterId)
    if (!monster || monster.state === 'dead') return
    monster.impactDelay = Math.max(1, delayMs)
    monster.targetPlayerId = playerId
    monster.isLastHitSuccess = true
    monster.pendingSwordHitSoundUrl = undefined
    if (isFocalPlayer(playerId))
      monster.pendingDamageText = {
        delay: monster.impactDelay + DAMAGE_TEXT_AFTER_IMPACT_MS,
        damage,
        hit: true,
        critical: false,
      }
    this.monsters.set(monsterId, { ...monster })
  }

  handleMonsterSkillStarted(
    monsterId: string,
    skill: string,
    rotation: number,
    range: number,
    halfAngle: number
  ) {
    const monster = this.monsters.get(monsterId)
    const def = MONSTER_SKILL_DEFS[skill]
    if (!monster || monster.state === 'dead' || !def) return
    this.applyMonsterPose(monster, {
      rotation: def.rear ? rotation + Math.PI : rotation,
      state: 'attack',
    })
    monster.skill = {
      id: skill,
      counter: (monster.skill?.counter ?? 0) + 1,
      startedAt: globalThis.performance?.now() ?? Date.now(),
      rotation,
      range,
      halfAngle,
    }
    this.monsters.set(monsterId, { ...monster })
  }

  handleMonsterStunned(monsterIds: string[], durationMs: number) {
    const until = (globalThis.performance?.now() ?? Date.now()) + durationMs
    for (const id of monsterIds) {
      const monster = this.monsters.get(id)
      if (!monster || monster.state === 'dead') continue
      monster.stunnedUntil = until
      this.monsters.set(id, { ...monster })
    }
  }

  handleMonsterSlowed(monsterId: string, moveMult: number, durationMs: number) {
    const monster = this.monsters.get(monsterId)
    if (!monster || monster.state === 'dead') return
    monster.slowedUntil =
      (globalThis.performance?.now() ?? Date.now()) + durationMs
    monster.slowMult = moveMult
  }

  private stepSpeed(monster: MonsterData) {
    if (monster.slowedUntil === undefined) return monster.moveSpeed
    if (monster.slowedUntil > performance.now())
      return monster.moveSpeed * (monster.slowMult ?? 1)
    monster.slowedUntil = undefined
    return monster.moveSpeed
  }

  /** A killing blow's flinch is `deathPlaysHit`'s call. */
  private shrugsOffHit(monster: MonsterData) {
    return (
      !monster.isDeadPending &&
      getMonsterDef(monster.type)?.staggerImmune === true
    )
  }

  /** A cast owns the pose: its strikes start no swing and cause no flinch. */
  isCasting(monster: MonsterData) {
    const skill = monster.skill
    if (!skill || monster.state === 'dead') return false
    const now = globalThis.performance?.now() ?? Date.now()
    return now - skill.startedAt < MONSTER_SKILL_DEFS[skill.id].durationMs
  }

  // Facing is the client's call: the server's rotation lags the target.
  handleMonsterAttackStarted(
    monsterId: string,
    dedupeWindowMs = 0,
    target?: { x: number; z: number }
  ) {
    const monster = this.monsters.get(monsterId)
    if (!monster || monster.state === 'dead' || this.isCasting(monster)) return

    const now = globalThis.performance?.now() ?? Date.now()
    if (
      dedupeWindowMs > 0 &&
      monster.lastAttackStartedAt !== undefined &&
      now - monster.lastAttackStartedAt < dedupeWindowMs
    ) {
      return
    }

    let rotation: number | undefined
    let fromLeft = false
    if (target) {
      const correction = monster.syncCorrection
      const dx =
        shortestWrappedDeltaX(monster.position.x, target.x) -
        (correction?.stride ? correction.x : 0)
      const dz =
        target.z - monster.position.z - (correction?.stride ? correction.z : 0)
      if (dx !== 0 || dz !== 0) rotation = Math.atan2(dx, dz)
      const r = monster.rotation
      fromLeft = dx * Math.cos(r) - dz * Math.sin(r) > 0
    }
    this.applyMonsterPose(monster, { rotation, state: 'attack' })
    monster.attackFromLeft = fromLeft
    monster.attackCounter = (monster.attackCounter ?? 0) + 1
    monster.lastAttackStartedAt = now
    this.monsters.set(monsterId, { ...monster })
  }

  getMonsterAttackDamageTextDelayMs(monsterId: string) {
    const monster = this.monsters.get(monsterId)
    if (!monster) return DEFAULT_MONSTER_ATTACK_IMPACT_DELAY_MS
    if (this.isCasting(monster)) return 0

    const def = getMonsterDef(monster.type)
    return (
      def?.attackDamageTextDelay ??
      def?.attackImpactDelay ??
      DEFAULT_MONSTER_ATTACK_IMPACT_DELAY_MS
    )
  }

  private emitDamageText(
    monster: MonsterData,
    damage: number,
    hit: boolean,
    critical = false,
    effective = false
  ) {
    if (monster.isDeadPending || monster.state === 'dead') {
      this.onKillPhase?.(monster.type, 'damage')
    }
    monster.lastDamageInfo = {
      damage,
      hit,
      critical,
      effective,
      trigger: (monster.lastDamageInfo?.trigger || 0) + 1,
    }
  }

  reset() {
    for (const id of [...this.bodies]) this.removeBody(id)
    this.bodyGround.clear()
    this.monsters.clear()
    clearXpArrival()
  }

  handleWolfHowled(id: string) {
    const monster = this.monsters.get(id)
    if (monster?.type !== 'wolf' || !this.canHowl(monster.state)) return
    this.monsters.set(id, { ...monster, howledAt: performance.now() })
  }

  /** A waking statue comes to life or settles back into stone. */
  handleMonsterDormant(id: string, dormant: boolean) {
    const monster = this.monsters.get(id)
    if (!monster || monster.state === 'dead') return
    if (!dormant) {
      const wakeSound = getMonsterDef(monster.type)?.wakeSound
      if (wakeSound) playMonsterSound(wakeSound)
    }
    this.monsters.set(id, {
      ...monster,
      dormant,
      wokeAt: dormant ? undefined : Date.now(),
    })
  }

  /** A raid boss goes back to sleep: it drops its fight and stands idle,
   *  bodiless at once like the server's, then sinks from `sinkAt`. */
  beginSleep(id: string, sinkAt: number) {
    const monster = this.monsters.get(id)
    if (!monster) return
    this.removeBody(id)
    this.monsters.set(id, {
      ...monster,
      state: 'idle',
      skill: undefined,
      sinkAt,
    })
  }

  /** A corpse, or a boss going back to sleep: already gone on the server. */
  isGone(id: string) {
    const monster = this.monsters.get(id)
    return (
      monster?.state === 'dead' ||
      monster?.isDeadPending === true ||
      monster?.sinkAt !== undefined
    )
  }

  update(deltaTime: number) {
    // FSM & Movement Logic
    const gameState = get(gameStore)
    const now = Date.now()
    for (const monster of this.monsters.values()) {
      if (monster.sinkAt !== undefined) {
        if (now - monster.sinkAt >= SLEEP_SINK_MS) this.drop(monster.id)
        continue
      }
      const terrainY = this.monsterGroundY(
        monster,
        monster.position.x,
        monster.position.z
      )
      if (Math.abs(monster.position.y - terrainY) > MONSTER_POSITION_EPSILON) {
        this.applyMonsterPose(monster, {
          position: { ...monster.position, y: terrainY },
        })
      }

      let impactJustExpired = false
      let damageTextFired = false

      if (
        monster.isDeadPending &&
        monster.deadPendingDeadline !== undefined &&
        now >= monster.deadPendingDeadline
      ) {
        this.finishPendingDeath(monster)
      }

      // Impact Delay Handling (Global for all clients to keep visuals synced)
      if (monster.impactDelay !== undefined && monster.impactDelay > 0) {
        monster.impactDelay -= deltaTime
        if (monster.impactDelay <= 0) {
          monster.impactDelay = 0
          impactJustExpired = true

          if (monster.isDeadPending) {
            this.playDeathSound(monster)
            const leadWithHit =
              monster.isLastHitSuccess && this.deathPlaysHitFor(monster)
            this.applyMonsterPose(monster, {
              state: leadWithHit ? 'hit' : 'dead',
            })
            if (leadWithHit) {
              this.restartHitClip(monster)
            } else {
              monster.isDeadPending = false
              monster.deadPendingDeadline = undefined
            }
          } else if (monster.isLastHitSuccess) {
            this.landHit(monster)
          } else if (
            monster.targetPlayerId &&
            monster.state !== 'attack' &&
            !isDeer(monster.type)
          ) {
            // Show retaliation after a missed swing.
            this.applyMonsterPose(monster, { state: 'attack' })
          }
        }
      }

      // Backstop: never leave a killed monster standing if the hit clip's
      // completion event is missed.
      if (monster.isDeadPending && !monster.impactDelay) {
        monster.deadPendingTimer = (monster.deadPendingTimer ?? 0) + deltaTime
        if (monster.deadPendingTimer > DEAD_PENDING_TIMEOUT_MS) {
          this.finishPendingDeath(monster)
        }
      }

      // Release the damage number once its attack-start delay has elapsed.
      if (monster.pendingDamageText) {
        monster.pendingDamageText.delay -= deltaTime
        if (monster.pendingDamageText.delay <= 0) {
          const { damage, hit, critical, effective } = monster.pendingDamageText
          monster.pendingDamageText = undefined
          this.emitDamageText(monster, damage, hit, critical, effective)
          damageTextFired = true
        }
      }

      let combatIdleExpired = false
      if (
        monster.combatIdleUntil !== undefined &&
        now >= monster.combatIdleUntil
      ) {
        monster.combatIdleUntil = undefined
        combatIdleExpired = true
      }

      const pinnedToSelf = monster.targetPosition === monster.position
      const striding = monster.syncCorrection?.stride
      const blended = this.absorbSyncCorrection(monster, deltaTime)
      if (pinnedToSelf && blended) {
        monster.targetPosition = monster.position
      }
      let changed =
        blended || impactJustExpired || damageTextFired || combatIdleExpired
      if (
        !striding &&
        monster.state !== 'dead' &&
        !monster.isDeadPending &&
        this.isMovementState(monster.state) &&
        monster.targetPosition
      ) {
        const wasStanding = monster.standingStill
        const prevPos = monster.position
        const prevRot = monster.rotation
        const liveTarget = this.liveChaseTarget(monster, gameState)
        const aim =
          this.liveChaseAim(monster, liveTarget) ?? monster.targetPosition
        let holdShortStep = false
        if (wasStanding && monster.chaseAim) {
          const def = getMonsterDef(monster.type)
          const minStep = monsterWalkStepMeters(
            def,
            def ? monsterGait(def) : undefined,
            monster.scale
          )
          holdShortStep = travelDistance(monster.position, aim) < minStep
        }
        const reached =
          holdShortStep || this.moveTowards(monster, aim, deltaTime)
        monster.standingStill = reached
        if (reached && !pinnedToSelf && aim === monster.targetPosition)
          monster.syncCorrection = undefined
        if (reached && liveTarget && !this.bodies.has(monster.id)) {
          const facing = bearingTo(monster.position, liveTarget)
          if (facing !== undefined) monster.rotation = facing
        }
        changed ||=
          !reached ||
          !wasStanding ||
          monster.position !== prevPos ||
          monster.rotation !== prevRot
      } else if (!striding) {
        changed ||= !!monster.standingStill
        monster.standingStill = false
      }
      if (changed) this.monsters.set(monster.id, { ...monster })
    }
  }

  private movementBlocked(monster: MonsterData, x: number, z: number) {
    const from = monster.position
    return housingManager.isMovementBlocked(
      from.x,
      from.z,
      x,
      z,
      dungeonManager.passabilityFloorFor(monster.floorLevel ?? 0),
      from.y
    )
  }

  private updateMoveSpeedFromState(monster: MonsterData) {
    const def = getMonsterDef(monster.type)
    if (monster.state === 'run') {
      monster.moveSpeed = def?.runSpeed ?? 8
    } else if (monster.state === 'walk') {
      monster.moveSpeed = def?.walkSpeed ?? 1
    }
  }

  private isMovementState(state: MonsterData['state']) {
    return state === 'walk' || state === 'run'
  }

  private canHowl(state: MonsterState) {
    return state === 'idle' || this.isMovementState(state)
  }

  private applyMonsterPose(
    monster: MonsterData,
    update: {
      position?: Position
      rotation?: number
      state?: MonsterState
      targetPosition?: Position
    }
  ) {
    if (
      update.state === 'hit' &&
      (this.isCasting(monster) || this.shrugsOffHit(monster))
    ) {
      this.playPendingSwordHitSound(monster)
      update = { ...update, state: undefined }
    }
    if (update.state) {
      // The frame the kill starts falling: XP held for it can ride the clip.
      const falling = update.state === 'dead' && monster.state !== 'dead'
      monster.state = update.state
      if (update.state === 'dead') {
        monster.syncCorrection = undefined
        monster.serverCombatPosition = undefined
      }
      if (monster.howledAt !== undefined && !this.canHowl(update.state))
        monster.howledAt = undefined
      this.updateMoveSpeedFromState(monster)
      if (update.state === 'hit' || update.state === 'dead') {
        this.playPendingSwordHitSound(monster)
      }
      if (falling) {
        this.onKillPhase?.(monster.type, 'fall')
        releaseXpArrival(monster.id)
      }
    }

    if (update.rotation !== undefined && !this.bodies.has(monster.id)) {
      monster.rotation = update.rotation
    }

    if (update.targetPosition !== undefined) {
      monster.targetPosition = update.targetPosition
    }

    if (!update.position) return

    monster.position = update.position
  }

  updateMonsterFromNetwork(
    id: string,
    position: { x: number; y: number; z: number },
    rotation: number,
    state: MonsterData['state'],
    targetPosition: { x: number; y: number; z: number },
    chasing?: { player_id: number; stop_range: number } | null,
    targetedByPlayer = false
  ) {
    const monster = this.monsters.get(id)
    if (monster) {
      if (monster.state === 'dead') return
      const hasPendingImpact =
        monster.impactDelay !== undefined && monster.impactDelay > 0
      const shouldDelayNetworkHit = hasPendingImpact && state === 'hit'

      const wasChasing = Boolean(monster.chaseAim)
      const wasStandingStill = Boolean(monster.standingStill)
      const prevState = monster.state
      monster.chaseAim = chasing
        ? { playerId: chasing.player_id, stopRange: chasing.stop_range }
        : undefined
      if (state === 'idle') {
        if (wasChasing || prevState === 'attack' || prevState === 'hit') {
          monster.combatIdleUntil = Date.now() + COMBAT_IDLE_HOLD_MS
        } else if (prevState === 'walk') {
          monster.combatIdleUntil = undefined
        }
      } else if (!shouldDelayNetworkHit) {
        monster.combatIdleUntil = undefined
      }

      const jumpDx = shortestWrappedDeltaX(monster.position.x, position.x)
      const jumpDz = position.z - monster.position.z
      const jump = Math.hypot(jumpDx, jumpDz)
      const inCombat =
        state === 'attack' ||
        state === 'hit' ||
        !!chasing ||
        (state === 'idle' &&
          (targetedByPlayer ||
            hasPendingImpact ||
            prevState === 'run' ||
            monster.combatIdleUntil !== undefined))
      const def = getMonsterDef(monster.type)
      const gait = inCombat && def ? monsterGait(def) : undefined
      const strideMeters = inCombat
        ? monsterWalkStepMeters(def, gait, monster.scale)
        : SYNC_STRIDE_METERS
      const soften =
        jump > MONSTER_POSITION_EPSILON &&
        jump < SYNC_BLEND_MAX_METERS &&
        state !== 'dead' &&
        !this.bodies.has(id) &&
        def?.runSpeed !== 0 &&
        ((!inCombat && jump < SYNC_STRIDE_METERS) ||
          !this.movementBlocked(
            monster,
            monster.position.x + jumpDx,
            position.z
          ))
      const snappedPosition = soften
        ? monster.position
        : (this.snapToMonsterGround(monster, position) ?? position)
      let pinTarget = false
      if (soften) {
        const segDx = shortestWrappedDeltaX(position.x, targetPosition.x)
        const segDz = targetPosition.z - position.z
        if (Math.hypot(segDx, segDz) <= MONSTER_POSITION_EPSILON) {
          pinTarget = true
        } else {
          const remDx = shortestWrappedDeltaX(
            snappedPosition.x,
            targetPosition.x
          )
          const remDz = targetPosition.z - snappedPosition.z
          pinTarget = remDx * segDx + remDz * segDz <= 0
        }
      }
      const snappedTargetPosition = pinTarget
        ? snappedPosition
        : (this.snapToMonsterGround(monster, targetPosition) ?? targetPosition)
      const previous = monster.syncCorrection
      const lastSlot = monster.serverCombatPosition
      const sameSlot =
        lastSlot && lastSlot.x === position.x && lastSlot.z === position.z
      const sameAttack =
        sameSlot && prevState === 'attack' && state === 'attack'
      monster.syncCorrection = soften ? { x: jumpDx, z: jumpDz } : undefined
      if (isDeer(monster.type)) {
        monster.deerArc =
          !chasing && !pinTarget && this.isMovementState(state)
            ? deer_turn(
                shortestWrappedDeltaX(position.x, targetPosition.x),
                targetPosition.z - position.z,
                rotation,
                state === 'run'
              )
            : undefined
      }
      this.applyMonsterPose(monster, {
        position: snappedPosition,
        rotation: sameAttack ? monster.rotation : rotation,
        state: shouldDelayNetworkHit ? undefined : state,
        targetPosition: snappedTargetPosition,
      })
      const wasStationary = !this.isMovementState(prevState) || wasStandingStill
      monster.standingStill = false
      let stoppedTarget: Position | undefined
      let heldShortChase = false
      if (this.isMovementState(state)) {
        const liveTarget = monster.chaseAim
          ? this.liveChaseTarget(monster, get(gameStore))
          : undefined
        const liveAim = this.liveChaseAim(monster, liveTarget)
        if (liveAim && state === 'run') this.syncChase(monster, liveAim)
        const aim = liveAim ?? snappedTargetPosition
        const aimFacing = bearingTo(snappedPosition, aim)
        heldShortChase =
          aimFacing !== undefined &&
          wasStationary &&
          Boolean(monster.chaseAim) &&
          jump < strideMeters &&
          travelDistance(snappedPosition, aim) < strideMeters
        if (aimFacing === undefined || heldShortChase) {
          monster.standingStill = true
          stoppedTarget = liveTarget
          if (heldShortChase) {
            monster.chaseAim!.pace = undefined
            monster.syncCorrection = undefined
          }
        } else if (liveTarget && !this.bodies.has(id)) {
          monster.rotation = aimFacing
        }
      }
      const stopped = !this.isMovementState(state) || monster.standingStill
      let travel = jump
      monster.serverCombatPosition = heldShortChase ? position : undefined
      if (monster.syncCorrection && stopped && strideMeters > 0) {
        if (inCombat) {
          monster.serverCombatPosition = position
          monster.targetPosition = monster.position
          if (sameSlot && previous) {
            monster.syncCorrection = previous
          } else {
            travel = Math.floor(jump / strideMeters) * strideMeters
            if (travel > 0) {
              const fraction = travel / jump
              monster.syncCorrection.x *= fraction
              monster.syncCorrection.z *= fraction
            } else {
              monster.syncCorrection = undefined
            }
          }
        } else if (jump < strideMeters && !previous?.stride) {
          monster.serverCombatPosition = position
          monster.targetPosition = monster.position
          monster.syncCorrection = undefined
        }
      }
      if (
        monster.syncCorrection &&
        !monster.syncCorrection.stride &&
        (travel >= strideMeters || previous?.stride) &&
        stopped &&
        !monster.dormant &&
        !this.isCasting(monster)
      ) {
        const singleStep = gait && travel === strideMeters
        const walk = singleStep ? travel / 0.3 : (def?.walkSpeed ?? 1)
        const run = def?.runSpeed ?? 5
        const walking =
          singleStep ||
          (state === 'idle' &&
            !wasChasing &&
            prevState !== 'run' &&
            travel <= walk * 0.5)
        // Keep the swing queued until its approach finishes.
        monster.syncCorrection.stride = {
          gait: walking ? 'walk' : 'run',
          speed: walking
            ? walk
            : THREE.MathUtils.clamp(
                travel / 0.4,
                run,
                Math.max(run * 1.5, SYNC_COMBAT_ABSORB_MPS)
              ),
          rotation: Math.atan2(jumpDx, jumpDz),
          attackCounter:
            previous?.stride?.attackCounter ?? monster.attackCounter ?? 0,
        }
      }
      if (stoppedTarget && !this.bodies.has(id)) {
        const offset = monster.syncCorrection
        const facing = bearingTo(
          offset
            ? {
                x: snappedPosition.x + offset.x,
                z: snappedPosition.z + offset.z,
              }
            : snappedPosition,
          stoppedTarget
        )
        if (facing !== undefined) monster.rotation = facing
      }
      this.monsters.set(id, { ...monster })
    }
  }

  private syncChase(monster: MonsterData, aim: Position) {
    const { chaseAim, syncCorrection } = monster
    if (!chaseAim) return
    chaseAim.aimAtSync = aim
    if (!syncCorrection) return

    const meters = chaseDistanceCorrection(
      syncCorrection,
      monster.position,
      aim,
      chaseAim.stopRange
    )
    if (meters === undefined) return
    monster.syncCorrection = undefined
    if (Math.abs(meters) > MONSTER_POSITION_EPSILON)
      chaseAim.pace = { meters, rate: Math.abs(meters) / CHASE_SYNC_MS }
  }

  private liveChaseTarget(
    monster: MonsterData,
    gameState: GameState
  ): Position | undefined {
    const chase = monster.chaseAim
    if (!chase) return undefined
    return gameState.currentPlayer?.id === chase.playerId
      ? gameState.currentPlayer.position
      : remotePlayerManager.players.get(chase.playerId)?.position
  }

  private liveChaseAim(
    monster: MonsterData,
    live: Position | undefined
  ): Position | undefined {
    const chase = monster.chaseAim
    const legTarget = monster.targetPosition
    if (!chase || !legTarget || !live) return undefined
    const aim = computeChaseAim(
      monster.position,
      legTarget,
      live,
      chase.stopRange,
      chase.aimAtSync
    )
    if (!aim || aim === monster.position) return aim
    const x = unwrapWorldXNear(monster.position.x, aim.x)
    return this.movementBlocked(monster, x, aim.z) ? undefined : aim
  }

  private absorbSyncCorrection(monster: MonsterData, deltaTime: number) {
    const c = monster.syncCorrection
    if (!c) return false
    if (
      !c.stride &&
      (!this.isMovementState(monster.state) || monster.standingStill)
    ) {
      monster.syncCorrection = undefined
      return false
    }
    const rate =
      c.stride?.speed ??
      (this.isMovementState(monster.state)
        ? this.stepSpeed(monster) * SYNC_CATCHUP_FRACTION
        : monster.state === 'hit' || monster.state === 'attack'
          ? SYNC_COMBAT_ABSORB_MPS
          : SYNC_IDLE_ABSORB_MPS)
    const remaining = Math.hypot(c.x, c.z)
    const step = (rate * deltaTime) / 1000
    const p = monster.position
    const done = this.moveTowards(
      monster,
      { x: wrapWorldX(p.x + c.x), y: p.y, z: p.z + c.z },
      deltaTime,
      rate,
      false
    )
    if (done) {
      monster.syncCorrection = undefined
    } else {
      const keep = 1 - step / remaining
      c.x *= keep
      c.z *= keep
    }
    return true
  }

  // Sync corrections preserve the travel heading.
  private moveTowards(
    monster: MonsterData,
    target: { x: number; y: number; z: number },
    deltaTime: number, // in ms
    speed = this.stepSpeed(monster),
    face = true
  ): boolean {
    let { x, z } = monster.position
    let moveStep = (speed * deltaTime) / 1000
    // Spread chase corrections along the current heading over one sync.
    const chase = monster.chaseAim
    if (face && chase?.pace) {
      const pace = chase.pace
      const limit = Math.min(
        moveStep * SYNC_CATCHUP_FRACTION,
        pace.rate * deltaTime
      )
      const correction = THREE.MathUtils.clamp(pace.meters, -limit, limit)
      moveStep += correction
      pace.meters -= correction
      if (Math.abs(pace.meters) < MONSTER_POSITION_EPSILON)
        chase.pace = undefined
    }
    if (face && monster.deerArc) {
      const [radius, exit] = monster.deerArc
      const yaw = monster.rotation
      const arc = Math.abs((exit - yaw) * radius)
      const next = moveStep < arc ? yaw + moveStep / radius : exit
      x += radius * (Math.cos(yaw) - Math.cos(next))
      z += radius * (Math.sin(next) - Math.sin(yaw))
      monster.rotation = next
      if (moveStep < arc) return this.finishMoveStep(monster, x, z, false)
      monster.deerArc = undefined
      moveStep -= arc
    }
    const dx = shortestWrappedDeltaX(x, target.x)
    const dz = target.z - z
    const distance = Math.sqrt(dx * dx + dz * dz)
    if (distance <= MONSTER_POSITION_EPSILON) {
      return true
    }
    if (face && !this.bodies.has(monster.id)) {
      monster.rotation = Math.atan2(dx, dz)
    }

    const arrived = distance <= moveStep
    return this.finishMoveStep(
      monster,
      arrived ? target.x : x + (dx / distance) * moveStep,
      arrived ? target.z : z + (dz / distance) * moveStep,
      arrived
    )
  }

  private finishMoveStep(
    monster: MonsterData,
    x: number,
    z: number,
    arrived: boolean
  ): boolean {
    x = wrapWorldX(x)
    const y = this.monsterGroundY(monster, x, z)
    if ((monster.floorLevel ?? 0) >= 0 && y < 0) return true
    if (!monster.syncCorrection) monster.serverCombatPosition = undefined
    this.applyMonsterPose(monster, { position: { x, y, z } })
    return arrived
  }
}

export const monsterManager = hmrSingleton(
  'monsterManager',
  () => new MonsterManager()
)

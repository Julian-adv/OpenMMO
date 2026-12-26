<script lang="ts">
  import { T } from '@threlte/core'
  import { onDestroy } from 'svelte'
  import { activeDebuffs } from '../../stores/debuffStore'
  import { sceneFloorLevel } from '../../stores/dungeonStore'
  import { isMounted } from '../../utils/mounts'
  import { dungeonManager } from '../../managers/dungeonManager'
  import { housingManager } from '../../managers/housingManager'
  import { debuffDurationMs } from '../../data/debuffPresentation'
  import {
    WetFootprints,
    STRIDE_M,
    resolveFootprintFloorRange,
  } from '../../effects/wet-footprints'
  import {
    shortestWrappedDeltaX,
    unwrapWorldXNear,
  } from '../../terrain/world-wrap'
  import type { PlayerState } from '../../utils/movementUtils'
  import type { RemotePlayer } from '../../stores/gameStore'
  import type { MonsterData } from '../../types/Monster'

  interface Props {
    mounted?: boolean
    playerPosition?: { x: number; y: number; z: number } | null
    remotePlayers?: Map<number, PlayerState>
    otherPlayers?: Map<number, RemotePlayer>
    monsters?: Map<string, MonsterData>
    enableRemote?: boolean
    waterSurfaceAt?: (x: number, z: number) => number
    groundHeightAt?: (x: number, z: number) => number | null
  }

  let {
    mounted = false,
    playerPosition = null,
    remotePlayers = undefined,
    otherPlayers = undefined,
    monsters = undefined,
    enableRemote = false,
    waterSurfaceAt = undefined,
    groundHeightAt = undefined,
  }: Props = $props()

  const WET_DURATION_MS = debuffDurationMs('wet')
  const TELEPORT_M = 5
  const TELEPORT_Y_M = 2
  const REMOTE_STRENGTH = 0.7
  const SUBMERGED_M = 0.02
  const SNOW_PRINT_MIN_COVER = 0.12
  const SNOW_PRINT_GROUND_M = 0.15

  const system = new WetFootprints()

  let wetUntil = 0
  const unsubscribe = activeDebuffs.subscribe((debuffs) => {
    wetUntil = debuffs.find((d) => d.id === 'wet')?.until ?? 0
  })
  onDestroy(() => {
    unsubscribe()
    system.dispose()
  })

  interface Stride {
    x: number
    y: number
    z: number
    walked: number
    side: number
  }
  let localStride: Stride | null = null
  /* eslint-disable-next-line svelte/prefer-svelte-reactivity */
  const remoteStrides = new Map<number, Stride>()
  /* eslint-disable-next-line svelte/prefer-svelte-reactivity */
  const monsterStrides = new Map<string, Stride>()

  function footprintFloorRange(
    floorLevel: number,
    x: number,
    y: number,
    z: number
  ): [number, number] {
    const stair = dungeonManager.stairFloorSpan(floorLevel, x, y, z)
    const roomFloor =
      stair || floorLevel <= 0
        ? null
        : (housingManager.findRoomUnderFeet(x, y, z)?.floorLevel ?? null)
    return resolveFootprintFloorRange(floorLevel, stair, roomFloor)
  }

  function canShareViewedFloor(floorLevel: number, viewedFloor: number) {
    return viewedFloor < 0
      ? Math.abs(floorLevel - viewedFloor) <= 1
      : floorLevel >= -1 && floorLevel <= viewedFloor
  }

  function trail(
    last: Stride | null,
    x: number,
    y: number,
    z: number,
    floorLevel: number,
    viewedFloor: number,
    strength: number,
    snow = false
  ): Stride {
    if (!last) return { x, y, z, walked: 0, side: 1 }
    if (last.x === x && last.y === y && last.z === z) return last
    const dx = shortestWrappedDeltaX(last.x, x)
    const dy = y - last.y
    const dz = z - last.z
    const moved = Math.hypot(dx, dz)
    last.x = x
    last.y = y
    last.z = z
    if (moved > TELEPORT_M || Math.abs(dy) > TELEPORT_Y_M) {
      last.walked = 0
      return last
    }
    last.walked += moved
    if (last.walked < STRIDE_M) return last
    last.walked = 0
    const [minFloor, maxFloor] = footprintFloorRange(floorLevel, x, y, z)
    if (viewedFloor < minFloor || viewedFloor > maxFloor) return last
    // Dungeon floors and entrance ramps sit below sea level while dry.
    if (
      minFloor >= 0 &&
      (waterSurfaceAt?.(x, z) ?? -Infinity) - y > SUBMERGED_M
    )
      return last
    system.emit(x, y, z, dx, dz, last.side, strength, snow, minFloor, maxFloor)
    last.side = -last.side
    return last
  }

  function onSnow(x: number, y: number, z: number, snowCover: number) {
    if (snowCover < SNOW_PRINT_MIN_COVER) return false
    const ground = groundHeightAt?.(x, z)
    return (
      ground != null &&
      Math.abs(y - ground) < SNOW_PRINT_GROUND_M &&
      !housingManager.findHouseAtPoint(x, y, z)
    )
  }

  export function update(deltaTime: number, snowCover = 0) {
    const viewedFloor = $sceneFloorLevel
    system.update(deltaTime / 1000, viewedFloor)
    const canSnow = snowCover >= SNOW_PRINT_MIN_COVER
    const snowStrength = 0.35 + 0.45 * Math.min(snowCover, 1)

    if (playerPosition && !mounted) {
      const { x, y, z } = playerPosition
      const snow = canSnow && viewedFloor >= 0 && onSnow(x, y, z, snowCover)
      const remaining = wetUntil > 0 ? wetUntil - Date.now() : 0
      const strength = snow
        ? snowStrength
        : remaining > 0
          ? 0.45 + 0.45 * Math.min(remaining / WET_DURATION_MS, 1)
          : 0
      localStride =
        strength > 0
          ? trail(
              localStride,
              x,
              y,
              z,
              viewedFloor,
              viewedFloor,
              strength,
              snow
            )
          : null
    } else {
      localStride = null
    }

    if (!enableRemote || !playerPosition) {
      remoteStrides.clear()
      monsterStrides.clear()
      return
    }
    if (remotePlayers && otherPlayers) {
      for (const [id, pose] of remotePlayers) {
        const other = otherPlayers.get(id)
        if (
          !other ||
          (!other.wet && (!canSnow || other.floorLevel < 0)) ||
          isMounted(other) ||
          !canShareViewedFloor(other.floorLevel, viewedFloor)
        ) {
          if (remoteStrides.size > 0) remoteStrides.delete(id)
          continue
        }
        const x = unwrapWorldXNear(playerPosition.x, pose.position.x)
        const { y, z } = pose.position
        const snow =
          canSnow && other.floorLevel >= 0 && onSnow(x, y, z, snowCover)
        if (!snow && !other.wet) {
          if (remoteStrides.size > 0) remoteStrides.delete(id)
          continue
        }
        const prev = remoteStrides.get(id) ?? null
        const next = trail(
          prev,
          x,
          y,
          z,
          other.floorLevel,
          viewedFloor,
          snow ? snowStrength : REMOTE_STRENGTH,
          snow
        )
        if (!prev) remoteStrides.set(id, next)
      }
      if (remoteStrides.size > 0) {
        for (const id of remoteStrides.keys()) {
          if (!remotePlayers.has(id)) remoteStrides.delete(id)
        }
      }
    } else if (remoteStrides.size > 0) {
      remoteStrides.clear()
    }

    if (!monsters || !canSnow) {
      if (monsterStrides.size > 0) monsterStrides.clear()
      return
    }
    for (const [id, monster] of monsters) {
      if (
        (monster.floorLevel ?? 0) !== 0 ||
        monster.health <= 0 ||
        (monster.state !== 'walk' && monster.state !== 'run')
      ) {
        if (monsterStrides.size > 0) monsterStrides.delete(id)
        continue
      }
      const x = unwrapWorldXNear(playerPosition.x, monster.position.x)
      const { y, z } = monster.position
      if (!onSnow(x, y, z, snowCover)) {
        if (monsterStrides.size > 0) monsterStrides.delete(id)
        continue
      }
      const prev = monsterStrides.get(id) ?? null
      const next = trail(prev, x, y, z, 0, viewedFloor, snowStrength, true)
      if (!prev) monsterStrides.set(id, next)
    }
    if (monsterStrides.size > 0) {
      for (const id of monsterStrides.keys()) {
        if (!monsters.has(id)) monsterStrides.delete(id)
      }
    }
  }
</script>

<T is={system.group} />

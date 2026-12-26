<script lang="ts">
  import { T } from '@threlte/core'
  import * as THREE from 'three'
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
    /** Interpolated remote-player poses, the same source their models use. */
    remotePlayers?: Map<number, PlayerState>
    otherPlayers?: Map<number, RemotePlayer>
    monsters?: Map<string, MonsterData>
    enableRemote?: boolean
    /** Baked water surface height at a world XZ (sea level where none). */
    waterSurfaceAt?: (x: number, z: number) => number
    /** Terrain height, so prints in snow stay off house floors and bridges. */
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
  /** A frame moving farther than this is a teleport, not a stride. */
  const TELEPORT_M = 5
  const TELEPORT_Y_M = 2
  /** Remote prints get no countdown, so they take a fixed strength. */
  const REMOTE_STRENGTH = 0.7
  /** Feet this far under the water surface leave nothing to see. */
  const SUBMERGED_M = 0.02
  /** Lying snow deep enough to take a print. */
  const SNOW_PRINT_MIN_COVER = 0.12
  const SNOW_PRINT_GROUND_M = 0.15

  const system = new WetFootprints()

  export function getGroup(): THREE.Group {
    return system.group
  }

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
      stair || floorLevel < 0
        ? null
        : (housingManager.findRoomUnderFeet(x, y, z)?.floorLevel ?? null)
    return resolveFootprintFloorRange(floorLevel, stair, roomFloor)
  }

  /** Accumulate one walker's travel and stamp a print each full stride. */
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

  /** Open ground under lying snow: on the terrain and not inside a house. */
  function onSnow(x: number, y: number, z: number, snowCover: number) {
    if (snowCover < SNOW_PRINT_MIN_COVER) return false
    const ground = groundHeightAt?.(x, z)
    return (
      ground != null &&
      Math.abs(y - ground) < SNOW_PRINT_GROUND_M &&
      !housingManager.findHouseAtPoint(x, y, z)
    )
  }

  /** Called from GameScene's game loop each frame (deltaTime in ms). */
  export function update(deltaTime: number, snowCover = 0) {
    const viewedFloor = $sceneFloorLevel
    system.update(deltaTime / 1000, viewedFloor)
    const snowStrength = 0.35 + 0.45 * Math.min(snowCover, 1)

    if (playerPosition && !mounted) {
      const { x, y, z } = playerPosition
      const snow = onSnow(x, y, z, snowCover)
      const remaining = wetUntil - Date.now()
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
          isMounted(other) ||
          (viewedFloor < 0
            ? Math.abs(other.floorLevel - viewedFloor) > 1
            : other.floorLevel < -1 || other.floorLevel > viewedFloor)
        ) {
          remoteStrides.delete(id)
          continue
        }
        const x = unwrapWorldXNear(playerPosition.x, pose.position.x)
        const { y, z } = pose.position
        const snow = onSnow(x, y, z, snowCover)
        if (!snow && !other.wet) {
          remoteStrides.delete(id)
          continue
        }
        remoteStrides.set(
          id,
          trail(
            remoteStrides.get(id) ?? null,
            x,
            y,
            z,
            other.floorLevel,
            viewedFloor,
            snow ? snowStrength : REMOTE_STRENGTH,
            snow
          )
        )
      }
      for (const id of remoteStrides.keys()) {
        if (!remotePlayers.has(id)) remoteStrides.delete(id)
      }
    } else {
      remoteStrides.clear()
    }

    if (!monsters || snowCover < SNOW_PRINT_MIN_COVER) {
      monsterStrides.clear()
      return
    }
    for (const [id, monster] of monsters) {
      const x = unwrapWorldXNear(playerPosition.x, monster.position.x)
      const { y, z } = monster.position
      if (
        (monster.floorLevel ?? 0) !== 0 ||
        monster.health <= 0 ||
        (monster.state !== 'walk' && monster.state !== 'run') ||
        !onSnow(x, y, z, snowCover)
      ) {
        monsterStrides.delete(id)
        continue
      }
      monsterStrides.set(
        id,
        trail(
          monsterStrides.get(id) ?? null,
          x,
          y,
          z,
          0,
          viewedFloor,
          snowStrength,
          true
        )
      )
    }
    for (const id of monsterStrides.keys()) {
      if (!monsters.has(id)) monsterStrides.delete(id)
    }
  }
</script>

<T is={system.group} />

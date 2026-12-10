import { shaftCoverRun, type DungeonShaft } from '../managers/dungeonManager'
import { dungeonCaveSeed } from './dungeon-cave-themes'
import { shaftRect } from './dungeon-geo-shaft'
import type { DungeonGeoCtx } from './dungeon-geo-constants'
import { createRng } from './simplex-noise'

export const GRAVEYARD_PROP_MODELS = {
  graveyard_headstone: 'objects/graveyard_headstone.glb',
  graveyard_cross: 'objects/graveyard_cross.glb',
  graveyard_sarcophagus: 'objects/graveyard_sarcophagus.glb',
  graveyard_iron_fence: 'objects/graveyard_iron_fence.glb',
  graveyard_iron_gate: 'objects/graveyard_iron_gate.glb',
  graveyard_stone_wall: 'objects/graveyard_stone_wall.glb',
  graveyard_brazier: 'objects/graveyard_brazier.glb',
  graveyard_ossuary_niche: 'objects/graveyard_ossuary_niche.glb',
  graveyard_dead_tree: 'objects/graveyard_dead_tree.glb',
} as const

export type GraveyardPropKind = keyof typeof GRAVEYARD_PROP_MODELS

export const GRAVEYARD_FLAGSTONE_MODEL = 'objects/graveyard_flagstone.glb'

export interface GraveyardTransform {
  x: number
  z: number
  yaw: number
  tiltX: number
  tiltZ: number
  scale: number
  sink: number
}

export interface GraveyardPropPlacement extends GraveyardTransform {
  kind: GraveyardPropKind
}

export type GraveyardFlagstone = GraveyardTransform

export interface GraveyardLayout {
  props: GraveyardPropPlacement[]
  flagstones: GraveyardFlagstone[]
  braziers: { x: number; z: number }[]
}

const GRAVEYARD_DUNGEONS = new Set([
  'old_crypt',
  'skeleton_crypt',
  'bone_ossuary',
])

export function isGraveyardDungeon(dungeonId: string): boolean {
  return GRAVEYARD_DUNGEONS.has(dungeonId)
}

export function buildGraveyardLayout(
  dungeonId: string,
  entranceShaft: DungeonShaft,
  ctx: DungeonGeoCtx
): GraveyardLayout | null {
  if (!isGraveyardDungeon(dungeonId)) return null

  const r = shaftRect(entranceShaft, ctx)
  const { inset, coverLen } = shaftCoverRun(
    ctx.shaftLen,
    entranceShaft.reversed
  )
  const cr = entranceShaft.alongZ
    ? { x: r.x, w: r.w, z: r.z + inset, d: coverLen }
    : { x: r.x + inset, w: coverLen, z: r.z, d: r.d }

  const cx = cr.x + cr.w / 2
  const cz = cr.z + cr.d / 2
  const halfRun = (entranceShaft.alongZ ? cr.d : cr.w) / 2
  const halfLat = (entranceShaft.alongZ ? cr.w : cr.d) / 2

  // Outward vector from building center through the open double doors.
  const farPositive = !entranceShaft.reversed
  const fx = entranceShaft.alongZ ? 0 : farPositive ? -1 : 1
  const fz = entranceShaft.alongZ ? (farPositive ? -1 : 1) : 0
  // Local +X image under rotation.y = atan2(fx, fz).
  const rx = fz
  const rz = -fx
  const baseYaw = Math.atan2(fx, fz)

  const compact = dungeonId === 'old_crypt'
  const ossuary = dungeonId === 'bone_ossuary'
  const rng = createRng(dungeonCaveSeed(dungeonId, 1))
  const jitter = (amp: number) => (rng() * 2 - 1) * amp

  // Fence pillar sits at local -0.78m; 1.85m pitch plugs each rail into the next pillar.
  const FENCE_PITCH = 1.85
  const PILLAR_OFF = 0.78
  const gateHalf = 2.15
  const frontWings = compact ? 2 : 3
  const halfW = gateHalf + frontWings * FENCE_PITCH
  const sideSegs = compact ? 6 : 7
  const frontF = halfRun + (compact ? 4.3 : 5.4)
  const backF = frontF - sideSegs * FENCE_PITCH

  const props: GraveyardPropPlacement[] = []
  const braziers: { x: number; z: number }[] = []
  const flagstones: GraveyardFlagstone[] = []

  const place = (
    kind: GraveyardPropKind,
    fwd: number,
    right: number,
    relYaw: number,
    opts?: { tiltX?: number; tiltZ?: number; scale?: number; sink?: number }
  ) => {
    const x = cx + fx * fwd + rx * right
    const z = cz + fz * fwd + rz * right
    props.push({
      kind,
      x,
      z,
      yaw: baseYaw + relYaw,
      tiltX: opts?.tiltX ?? 0,
      tiltZ: opts?.tiltZ ?? 0,
      scale: opts?.scale ?? 1,
      sink: opts?.sink ?? 0.06,
    })
    return { x, z }
  }

  for (const side of [-1, 1] as const) {
    braziers.push(
      place('graveyard_brazier', halfRun + 0.9, side * (halfLat + 1.05), 0, {
        sink: 0.04,
      })
    )
  }

  place('graveyard_ossuary_niche', -0.1, -(halfLat + 0.9), -Math.PI / 2, {
    sink: 0.08,
  })
  if (ossuary) {
    place('graveyard_ossuary_niche', -0.1, halfLat + 0.9, Math.PI / 2, {
      sink: 0.08,
    })
  }

  for (let i = 0; i < frontWings; i++) {
    const center = gateHalf + PILLAR_OFF + i * FENCE_PITCH
    const rightWall = !compact && i === frontWings - 1
    if (rightWall) {
      place('graveyard_stone_wall', frontF, center, 0, {
        scale: 0.82,
        sink: 0.1,
      })
    } else {
      place('graveyard_iron_fence', frontF, center, 0, { sink: 0.08 })
    }
    place('graveyard_iron_fence', frontF, -center, Math.PI, { sink: 0.08 })
  }

  const gateHinge = gateHalf - 0.2
  place('graveyard_iron_gate', frontF, -gateHinge, 1.26 + jitter(0.08), {
    tiltX: 0.04,
    tiltZ: -0.08,
    sink: -0.1,
  })
  place(
    'graveyard_iron_gate',
    frontF,
    gateHinge,
    Math.PI + 1.3 + jitter(0.08),
    {
      tiltX: -0.07,
      tiltZ: -0.13,
      sink: -0.1,
    }
  )

  const wallBreakIdx = 3
  for (const side of [-1, 1] as const) {
    for (let i = 0; i < sideSegs; i++) {
      const fwd = frontF - PILLAR_OFF - i * FENCE_PITCH
      if (i === wallBreakIdx) {
        place(
          'graveyard_stone_wall',
          fwd,
          side * halfW,
          side > 0 ? Math.PI / 2 : -Math.PI / 2,
          { scale: 0.85, sink: 0.1 }
        )
      } else {
        place('graveyard_iron_fence', fwd, side * halfW, Math.PI / 2, {
          sink: 0.08,
        })
      }
    }
  }

  const backSegs = Math.round((halfW * 2) / FENCE_PITCH)
  const backStep = (halfW * 2) / backSegs
  for (let i = 0; i < backSegs; i++) {
    if (i === backSegs - 1) {
      // Flip last segment so its stone pillar anchors the back-right corner.
      place('graveyard_iron_fence', backF, halfW - PILLAR_OFF, Math.PI, {
        sink: 0.08,
      })
      continue
    }
    const right = -halfW + PILLAR_OFF + i * backStep
    if (i === 1 || i === backSegs - 2) {
      place('graveyard_stone_wall', backF, right, i === 1 ? Math.PI : 0, {
        scale: 0.88,
        sink: 0.1,
      })
    } else {
      place('graveyard_iron_fence', backF, right, 0, { sink: 0.08 })
    }
  }

  place(
    'graveyard_sarcophagus',
    halfRun + (compact ? 2.2 : 3.0),
    -(halfW - 2.3),
    jitter(0.12),
    { sink: 0.08 }
  )
  if (ossuary) {
    place(
      'graveyard_sarcophagus',
      backF + 2.8,
      halfW - 2.7,
      Math.PI / 2 + jitter(0.12),
      { scale: 0.92, sink: 0.08 }
    )
  }

  const crossSpots: [number, number][] = [
    [halfRun + (compact ? 2.0 : 2.8), halfW - 2.2],
    [halfRun + 0.4, -(halfW - 1.9)],
  ]
  if (!compact) crossSpots.push([backF + 2.5, -(halfW - 2.4)])
  for (const [f, right] of crossSpots) {
    place('graveyard_cross', f, right, jitter(0.28), {
      tiltX: jitter(0.05),
      tiltZ: jitter(0.07),
      scale: 0.94 + rng() * 0.14,
      sink: 0.08,
    })
  }

  const headstoneSpots: [number, number][] = [
    [halfRun + (compact ? 1.0 : 1.6), halfW - 1.7],
    [halfRun + (compact ? 2.9 : 3.9), halfW - 3.1],
    [halfRun - 0.8, halfW - 2.0],
    [halfRun + (compact ? 1.2 : 1.8), -(halfW - 3.3)],
    [halfRun - 1.4, -(halfW - 2.1)],
  ]
  if (!compact) {
    headstoneSpots.push([backF + 3.2, halfW - 4.0])
  }
  for (const [f, right] of headstoneSpots) {
    place(
      'graveyard_headstone',
      f + jitter(0.22),
      right + jitter(0.22),
      jitter(0.32),
      {
        tiltX: jitter(0.06),
        tiltZ: jitter(0.09),
        scale: 0.88 + rng() * 0.24,
        sink: 0.07,
      }
    )
  }

  place(
    'graveyard_dead_tree',
    backF + 1.8,
    -(halfW - 1.8),
    rng() * Math.PI * 2,
    {
      scale: compact ? 0.8 : 0.95,
      sink: 0.14,
    }
  )
  place('graveyard_dead_tree', backF + 1.9, halfW - 1.8, rng() * Math.PI * 2, {
    scale: compact ? 0.74 : 0.88,
    sink: 0.14,
  })

  const patchYaws = [0, Math.PI, Math.PI / 2, -Math.PI / 2]
  const patchCount = compact ? 3 : 4
  for (let i = 0; i < patchCount; i++) {
    const f = halfRun + 1.05 + i * 2.02
    const laneOffset = jitter(0.06)
    flagstones.push({
      x: cx + fx * f + rx * laneOffset,
      z: cz + fz * f + rz * laneOffset,
      yaw: baseYaw + patchYaws[i % patchYaws.length] + jitter(0.03),
      tiltX: jitter(0.01),
      tiltZ: jitter(0.01),
      scale: i === patchCount - 1 ? 0.94 : 1,
      sink: 0.03,
    })
  }

  return { props, flagstones, braziers }
}

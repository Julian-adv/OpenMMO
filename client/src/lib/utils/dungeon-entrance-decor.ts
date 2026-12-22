import type { DungeonShaft } from '../managers/dungeonManager'
import { dungeonCaveSeed } from './dungeon-cave-themes'
import {
  buildGraveyardLayout,
  GRAVEYARD_FLAGSTONE_MODEL,
  GRAVEYARD_PROP_MODELS,
} from './dungeon-graveyard'
import { computeEntranceFrame, type EntranceFrame } from './dungeon-geo-shaft'
import type { DungeonGeoCtx } from './dungeon-geo-constants'
import { createRng } from './simplex-noise'

export interface EntranceDecorTransform {
  x: number
  z: number
  yaw: number
  tiltX: number
  tiltZ: number
  scale: number
  sink: number
}

export interface EntranceDecorPlacement extends EntranceDecorTransform {
  model: string
  castShadow: boolean
  crystalGlow?: boolean
}

interface EntranceDecorLight {
  x: number
  z: number
  flameY: number
}

interface EntranceDecorShell {
  model: string
  x: number
  z: number
  yaw: number
}

/** Fence line in the entrance frame, open for `gateHalf` each side of the walkway. */
export interface EntranceYard {
  gateHalf: number
  halfW: number
  frontF: number
  backF: number
}

export interface EntranceDecorLayout {
  shell?: EntranceDecorShell
  props: EntranceDecorPlacement[]
  lights: EntranceDecorLight[]
  yard: EntranceYard
}

const BRAZIER_FLAME_Y = 1.48

export const ENTRANCE_SHELL_MODELS = {
  crypt: 'objects/entrance_shell_crypt.glb',
  mine: 'objects/entrance_shell_mine.glb',
} as const

export const MINE_ENTRANCE_MODELS = {
  mine_yard_fence: 'objects/mine_yard_fence.glb',
  mine_yard_gate: 'objects/mine_yard_gate.glb',
  mine_lantern_post: 'objects/mine_lantern_post.glb',
  mine_winch_hoist: 'objects/mine_winch_hoist.glb',
  mine_timber_stack: 'objects/mine_timber_stack.glb',
  mine_gravel_pad: 'objects/mine_gravel_pad.glb',
  mine_rail: 'objects/mine_rail.glb',
  mine_cart: 'objects/mine_cart.glb',
  mine_tool_rack: 'objects/mine_tool_rack.glb',
  mine_ore_heap: 'objects/mine_ore_heap.glb',
  mine_rubble: 'objects/mine_rubble.glb',
  mine_crystal_cluster: 'objects/mine_crystal_cluster.glb',
} as const

type MineEntranceModelKey = keyof typeof MINE_ENTRANCE_MODELS

function buildBlackveinMineLayout(frame: EntranceFrame): EntranceDecorLayout {
  const { cx, cz, halfRun, halfLat, fx, fz, rx, rz, baseYaw } = frame

  const rng = createRng(dungeonCaveSeed('blackvein_mine', 1))
  const jitter = (amp: number) => (rng() * 2 - 1) * amp

  // Fence post sits at local -0.85m so 1.92m pitch overlaps each rail end into the next post.
  const FENCE_PITCH = 1.92
  const POST_OFF = 0.85
  const gateHalf = 1.94
  const frontWings = 3
  const halfW = gateHalf + frontWings * FENCE_PITCH
  const sideSegs = 7
  const frontF = halfRun + 5.6
  const backF = frontF - sideSegs * FENCE_PITCH

  const props: EntranceDecorPlacement[] = []
  const lights: EntranceDecorLight[] = []

  const place = (
    key: MineEntranceModelKey,
    fwd: number,
    right: number,
    relYaw: number,
    opts?: {
      tiltX?: number
      tiltZ?: number
      scale?: number
      sink?: number
      castShadow?: boolean
      crystalGlow?: boolean
    }
  ) => {
    const x = cx + fx * fwd + rx * right
    const z = cz + fz * fwd + rz * right
    props.push({
      model: MINE_ENTRANCE_MODELS[key],
      x,
      z,
      yaw: baseYaw + relYaw,
      tiltX: opts?.tiltX ?? 0,
      tiltZ: opts?.tiltZ ?? 0,
      scale: opts?.scale ?? 1,
      sink: opts?.sink ?? 0.06,
      castShadow: opts?.castShadow ?? true,
      crystalGlow: opts?.crystalGlow,
    })
  }

  place('mine_yard_gate', frontF, 0, 0, { sink: 0.08 })

  // Posts face away from the gate so rail ends seat into the gate pillars.
  for (let i = 0; i < frontWings; i++) {
    const center = gateHalf + (i + 1) * FENCE_PITCH - POST_OFF
    place('mine_yard_fence', frontF, center, Math.PI, { sink: 0.08 })
    place('mine_yard_fence', frontF, -center, 0, { sink: 0.08 })
  }

  for (const side of [-1, 1] as const) {
    for (let i = 0; i < sideSegs; i++) {
      const fwd = frontF - POST_OFF - i * FENCE_PITCH
      place('mine_yard_fence', fwd, side * halfW, Math.PI / 2, { sink: 0.08 })
    }
  }

  // Ceil count guarantees overlap into the flipped back-right corner post.
  const backSegs = Math.ceil((halfW * 2) / FENCE_PITCH)
  const backStep = (halfW * 2 - FENCE_PITCH) / (backSegs - 1)
  for (let i = 0; i < backSegs; i++) {
    if (i === backSegs - 1) {
      place('mine_yard_fence', backF, halfW - POST_OFF, Math.PI, { sink: 0.08 })
      continue
    }
    const right = -halfW + POST_OFF + i * backStep
    place('mine_yard_fence', backF, right, 0, { sink: 0.08 })
  }

  const LANTERN_FWD_OFF = 0.5
  const LANTERN_FLAME_Y = 1.58
  for (const side of [-1, 1] as const) {
    const fwd = halfRun + 0.85
    const right = side * (halfLat + 1.25)
    place('mine_lantern_post', fwd, right, 0, { sink: 0.06 })
    lights.push({
      x: cx + fx * (fwd + LANTERN_FWD_OFF) + rx * right,
      z: cz + fz * (fwd + LANTERN_FWD_OFF) + rz * right,
      flameY: LANTERN_FLAME_Y,
    })
  }

  place('mine_tool_rack', -0.45, -(halfLat + 0.62), -Math.PI / 2, {
    sink: 0.04,
  })

  const railRight = halfW - 2.35
  const railScale = 1.15
  const railStep = 2.0 * railScale
  for (let i = 0; i < 4; i++) {
    place('mine_rail', frontF - 1.55 - i * railStep, railRight, 0, {
      scale: railScale,
      sink: 0.02,
      castShadow: false,
    })
  }
  place('mine_cart', frontF - 2.55, railRight, 0, {
    scale: 1.2,
    sink: -0.09,
  })

  place('mine_timber_stack', frontF - 2.15, 2.7, Math.PI / 2 + jitter(0.06), {
    scale: 0.92,
    sink: 0.07,
  })
  place('mine_timber_stack', backF + 1.85, -1.7, jitter(0.08), {
    scale: 0.96,
    sink: 0.07,
  })

  place('mine_winch_hoist', halfRun + 2.0, -(halfW - 2.75), 0.35, {
    scale: 0.96,
    sink: 0.07,
  })

  place('mine_ore_heap', frontF - 1.7, -(halfW - 1.85), rng() * Math.PI * 2, {
    scale: 1.05,
    sink: 0.06,
  })
  place('mine_ore_heap', halfRun - 0.6, -(halfW - 1.9), rng() * Math.PI * 2, {
    scale: 0.95,
    sink: 0.06,
  })
  place('mine_rubble', backF + 2.65, railRight, Math.PI * 0.25, {
    scale: 1.08,
    sink: 0.08,
  })
  place('mine_rubble', backF + 2.35, -(halfW - 2.3), -Math.PI * 0.3, {
    scale: 1.0,
    sink: 0.08,
  })

  place('mine_crystal_cluster', backF + 1.85, -(halfW - 1.85), 0.5, {
    scale: 1.38,
    sink: 0.1,
    crystalGlow: true,
  })
  place('mine_crystal_cluster', backF + 1.9, halfW - 1.9, -0.7, {
    scale: 1.25,
    sink: 0.1,
    crystalGlow: true,
  })
  place('mine_crystal_cluster', backF + 3.4, halfW - 1.4, 1.4, {
    scale: 0.78,
    sink: 0.08,
    crystalGlow: true,
  })

  const padCount = 4
  for (let i = 0; i < padCount; i++) {
    const f = halfRun + 1.15 + i * 2.1
    const laneOffset = jitter(0.05)
    place('mine_gravel_pad', f, laneOffset, i % 2 === 0 ? 0 : Math.PI, {
      tiltX: jitter(0.01),
      tiltZ: jitter(0.01),
      scale: i === padCount - 1 ? 0.94 : 1,
      sink: 0.04,
      castShadow: false,
    })
  }

  return {
    shell: { model: ENTRANCE_SHELL_MODELS.mine, x: cx, z: cz, yaw: baseYaw },
    props,
    lights,
    yard: { gateHalf, halfW, frontF, backF },
  }
}

export function buildEntranceDecorLayout(
  dungeonId: string,
  entranceShaft: DungeonShaft,
  ctx: DungeonGeoCtx
): EntranceDecorLayout | null {
  const frame = computeEntranceFrame(entranceShaft, ctx)
  const g = buildGraveyardLayout(dungeonId, entranceShaft, ctx, frame)
  if (g) {
    return {
      shell: {
        model: ENTRANCE_SHELL_MODELS.crypt,
        x: frame.cx,
        z: frame.cz,
        yaw: frame.baseYaw,
      },
      props: [
        ...g.flagstones.map((f) => ({
          ...f,
          model: GRAVEYARD_FLAGSTONE_MODEL,
          castShadow: false,
        })),
        ...g.props.map((p) => ({
          ...p,
          model: GRAVEYARD_PROP_MODELS[p.kind],
          castShadow: true,
        })),
      ],
      lights: g.braziers.map((b) => ({
        x: b.x,
        z: b.z,
        flameY: BRAZIER_FLAME_Y,
      })),
      yard: g.yard,
    }
  }
  if (dungeonId === 'blackvein_mine') {
    return buildBlackveinMineLayout(frame)
  }
  return null
}

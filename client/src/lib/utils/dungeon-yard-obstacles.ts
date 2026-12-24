import type { DungeonShaft } from '../managers/dungeonManager'
import {
  buildEntranceDecorLayout,
  ENTRANCE_SHELL_MODELS,
  MINE_ENTRANCE_MODELS,
} from './dungeon-entrance-decor'
import { computeEntranceFrame } from './dungeon-geo-shaft'
import type { DungeonGeoCtx } from './dungeon-geo-constants'
import {
  GRAVEYARD_FLAGSTONE_MODEL,
  GRAVEYARD_PROP_MODELS,
} from './dungeon-graveyard'

interface Rect {
  minX: number
  maxX: number
  minZ: number
  maxZ: number
  cellCoverage?: number
}

const rect = (
  minX: number,
  maxX: number,
  minZ: number,
  maxZ: number,
  cellCoverage?: number
): Rect => ({ minX, maxX, minZ, maxZ, cellCoverage })

const M = MINE_ENTRANCE_MODELS
const G = GRAVEYARD_PROP_MODELS

/** Model-local parts at walking height; none for flat props and for fences,
 *  which the yard's fence lines cover. */
const SOLID_PARTS: Record<string, Rect[]> = {
  [ENTRANCE_SHELL_MODELS.mine]: [rect(-1.94, 1.94, -2.83, 1.82)],
  [ENTRANCE_SHELL_MODELS.crypt]: [rect(-2.07, 2.07, -2.73, 1.82)],
  [M.mine_yard_gate]: [
    rect(-2.65, -1.24, -0.71, 0.55),
    rect(1.24, 2.65, -0.71, 0.55),
  ],
  [M.mine_lantern_post]: [rect(-0.19, 0.28, -0.49, -0.03)],
  [M.mine_winch_hoist]: [rect(-1.34, 1.33, -1.04, 1.04)],
  [M.mine_timber_stack]: [rect(-1.07, 1.06, -0.88, 0.88)],
  [M.mine_cart]: [rect(-0.33, 0.33, -0.65, 0.65)],
  [M.mine_tool_rack]: [rect(-0.7, 0.7, 0, 0.63)],
  [M.mine_ore_heap]: [rect(-0.7, 0.7, -0.59, 0.59)],
  [M.mine_rubble]: [rect(-0.85, 0.85, -0.9, 0.9)],
  [M.mine_crystal_cluster]: [rect(-0.56, 0.56, -0.56, 0.56)],
  [G.graveyard_headstone]: [rect(-0.43, 0.43, -0.17, 0.17)],
  [G.graveyard_cross]: [rect(-0.47, 0.47, -0.36, 0.36)],
  [G.graveyard_sarcophagus]: [rect(-1.1, 1.1, -0.73, 0.73)],
  [G.graveyard_iron_gate]: [rect(-0.28, 1.78, -0.07, 0.07, 0.05)],
  [G.graveyard_brazier]: [rect(-0.35, 0.35, -0.35, 0.35)],
  [G.graveyard_ossuary_niche]: [rect(-0.85, 0.85, -0.63, 0.63)],
  [G.graveyard_dead_tree]: [rect(-0.5, 0.5, -0.5, 0.5)],
  [M.mine_yard_fence]: [],
  [M.mine_gravel_pad]: [],
  [M.mine_rail]: [],
  [G.graveyard_iron_fence]: [],
  [G.graveyard_stone_wall]: [],
  [GRAVEYARD_FLAGSTONE_MODEL]: [],
}

const round3 = (n: number) => Math.round(n * 1000) / 1000 + 0

/** Collision of a decorated entrance in dungeon-grid cells, as embedded by
 *  shared/src/dungeon/yard.rs. */
export function buildYardObstacles(
  dungeonId: string,
  shaft: DungeonShaft,
  ctx: DungeonGeoCtx
) {
  const layout = buildEntranceDecorLayout(dungeonId, shaft, ctx)
  if (!layout) return null
  const { cx, cz, fx, fz, rx, rz } = computeEntranceFrame(shaft, ctx)
  const { gateHalf, halfW, frontF, backF } = layout.yard

  const corner = (fwd: number, right: number) => [
    Math.round(cx + fx * fwd + rx * right),
    Math.round(cz + fz * fwd + rz * right),
  ]
  const line = (f0: number, r0: number, f1: number, r1: number) => {
    const [ax, az] = corner(f0, r0)
    const [bx, bz] = corner(f1, r1)
    return [
      Math.min(ax, bx),
      Math.min(az, bz),
      Math.max(ax, bx),
      Math.max(az, bz),
    ]
  }
  const fences = [
    line(frontF, -halfW, frontF, -gateHalf),
    line(frontF, gateHalf, frontF, halfW),
    line(frontF, -halfW, backF, -halfW),
    line(frontF, halfW, backF, halfW),
    line(backF, -halfW, backF, halfW),
  ]

  const placed = [
    ...(layout.shell ? [{ ...layout.shell, scale: 1 }] : []),
    ...layout.props,
  ]
  const solids = placed.flatMap(({ model, x, z, yaw, scale }) => {
    const parts = SOLID_PARTS[model]
    if (!parts) throw new Error(`no collision rule for ${model}`)
    return parts.map((p) => ({
      x: round3(x),
      z: round3(z),
      rotation: round3((yaw * 180) / Math.PI),
      minX: round3(p.minX * scale),
      maxX: round3(p.maxX * scale),
      minZ: round3(p.minZ * scale),
      maxZ: round3(p.maxZ * scale),
      cellCoverage: p.cellCoverage,
    }))
  })
  return { fences, solids }
}

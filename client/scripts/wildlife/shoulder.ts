import { MathUtils } from 'three'
import { foxUnit } from './mammalCoat'
import type { Sculpt } from './models'

const { smoothstep } = MathUtils

export const torsoSections = { fox: 24, wolf: 32 }

export function joinShoulder(
  m: Sculpt,
  leg: { index: number; x: number },
  chest: number,
  shoulder: number,
  center: number,
  kind: keyof typeof torsoSections
) {
  const fox = kind === 'fox'
  const unit = fox ? foxUnit : 1
  const torsoSides = torsoSections[kind]
  const outerColumn = torsoSides / 4 - 1
  const legSides = torsoSides / 2 + 4
  const half = legSides / 2
  const side = Math.sign(leg.x)
  const patch = new Set<number>()
  const point = (row: number, col: number) =>
    (center + row + 0.75) * torsoSides + side * col
  for (let row = -2; row <= 2; row++)
    for (let col = 1; col <= outerColumn; col++) patch.add(point(row, col))

  // Start at the outer edge and follow the winding of the leg ring.
  const rim: number[] = []
  for (let i = 0; i < legSides; i++) {
    const k = side > 0 ? i : (1.5 * legSides - i) % legSides
    const row = MathUtils.clamp(
      k - half,
      -Math.min(2, k),
      Math.min(2, legSides - k)
    )
    const col = MathUtils.clamp(Math.abs(k - half) - 1, 1, outerColumn)
    const vertex = point(row, col)
    rim.push(vertex)
    if (fox)
      m.positions[3 * vertex + 1] +=
        0.08 * unit * smoothstep(-Math.cos((k * 2 * Math.PI) / legSides), 0, 1)
  }
  const base = m.vertexCount - legSides
  const steps = 5
  m.stitch(patch, rim, steps, fox ? 2 : 1)
  for (let i = 0; i < legSides; i++) {
    const lateral = side * Math.cos((i * 2 * Math.PI) / legSides)
    const outer = smoothstep(lateral, -0.36, 1)
    const inner = fox ? smoothstep(-lateral, 0, 1) : 0
    const bulge = 0.041 * outer - 0.018 * inner ** 3
    const lower = 3 * (base + i)
    const upper = 3 * rim[i]
    m.bindVertex(base + i, leg.index + 1, shoulder, 0.85)
    for (let j = 1; j < steps; j++) {
      const v = base + j * legSides + i
      const t = j / steps
      const round = Math.sin(t * Math.PI)
      const spread = t * t * (1.5 - 0.5 * t)
      const widen = spread - t
      m.positions[3 * v] +=
        (m.positions[upper] - m.positions[lower]) * widen +
        side * unit * round * bulge
      m.positions[3 * v + 1] -=
        (m.positions[upper + 1] - m.positions[lower + 1]) * 0.02 * round
      m.positions[3 * v + 2] +=
        (m.positions[upper + 2] - m.positions[lower + 2]) * widen
      if (j < 3) m.bindVertex(v, leg.index + 1, shoulder, j === 1 ? 0.57 : 0.2)
      else
        m.bindVertex(
          v,
          shoulder,
          chest,
          j === 3
            ? 0.64
            : 0.32 -
                0.12 * smoothstep(m.positions[upper + 2] / unit, 0.29, 0.41)
        )
    }
  }
  for (let i = 0; i < m.coatEnd; i++) {
    const x = (m.positions[3 * i] * side) / unit
    const y = m.positions[3 * i + 1] / unit
    const z = m.positions[3 * i + 2] / unit
    const reach =
      smoothstep(z, fox ? 0.1 : 0.01, 0.21) *
      (1 - smoothstep(z, 0.25, fox ? 0.42 : 0.41))
    const weight =
      0.42 * reach * smoothstep(x, 0, 0.06) * (1 - smoothstep(y, 0.48, 0.76))
    if (weight > 0) m.bindVertex(i, shoulder, chest, weight)
  }
}

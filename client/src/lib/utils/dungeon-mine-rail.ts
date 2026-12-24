import * as THREE from 'three'
import type { DungeonFloorLayout } from '../managers/dungeonManager'
import { rectContains } from './dungeon-shaft'

export interface MineRailCorner {
  ix: number
  iz: number
  xSide: -1 | 1
  zSide: -1 | 1
  xDist: number
  radius: number
  straightX: number
  arcLen: number
  totalLen: number
  beveled: boolean
}

export interface RailCurveSample {
  x: number
  z: number
  tx: number
  tz: number
}

interface MineRailTrackLeg {
  alongX: boolean
  lane: number
  start: number
  end: number
  forwardDir: -1 | 1
  arcStart: number
  arcEnd: number
}

interface MineRailTrackCorner {
  corner: MineRailCorner
  xToZ: boolean
  arcStart: number
  arcEnd: number
}

interface MineRailTrackStop {
  x: number
  z: number
  alongX: boolean
  legIdx: number
  arcS: number
}

export interface MineRailTrack {
  legs: MineRailTrackLeg[]
  corners: MineRailTrackCorner[]
  stops: MineRailTrackStop[]
  totalLen: number
}

export interface MineRailCartRef {
  track: MineRailTrack
  homeIdx: number
  sign: -1 | 1
}

interface RailRun {
  alongX: boolean
  lane: number
  start: number
  end: number
}

interface IndexedCorner {
  xRunIdx: number
  xEnd: 0 | 1
  zRunIdx: number
  zEnd: 0 | 1
  corner: MineRailCorner
}

interface RunEndMatch {
  side: -1 | 1
  dist: number
  end: 0 | 1
}

interface SliceVertex {
  x: number
  y: number
  z: number
  nx: number
  ny: number
  nz: number
  u: number
  v: number
}

interface RailBay {
  positions: Float32Array
  normals: Float32Array
  uvs: Float32Array
  indices: Uint16Array | Uint32Array
  vertexCount: number
}

interface FloorRailData {
  corners: MineRailCorner[]
  tracks: MineRailTrack[]
}

const RAIL_LENGTH = 2.0
const BAY_COUNT = 5
const BAY_LENGTH = RAIL_LENGTH / BAY_COUNT
const SUBSLICES_PER_BAY = 5
const SUBSLICE_STEP = BAY_LENGTH / SUBSLICES_PER_BAY
const CANDIDATE_RADII = [2.5, 2.0, 1.5, 1.0, 0.75, 0.5]
const MIN_CLEARANCE_SQ = 0.38 * 0.38
const MAX_CORNER_GAP = 4.0
const BEVEL_HANDLE_RATIO = 0.38
const BEVEL_LUT_STEPS = 64
const EPS = 1e-5

const bayCache = new WeakMap<THREE.BufferGeometry, RailBay[]>()
const floorRailCache = new WeakMap<DungeonFloorLayout, FloorRailData>()
const scratchSample: RailCurveSample = { x: 0, z: 0, tx: 0, tz: 0 }
const scratchBevel = { x: 0, z: 0, dx: 0, dz: 0 }

export const railAlongX = (prop: { rotation: number }) =>
  prop.rotation % 180 === 90

function evalUnitBevelPoint(t: number): [number, number] {
  const h = BEVEL_HANDLE_RATIO
  const u = 1 - t
  const u2 = u * u
  const t2 = t * t
  return [u2 * u + 3 * u2 * t * (1 - h), 3 * u * t2 * (1 - h) + t2 * t]
}

// Normalized arc-length LUT for a symmetric beveled-corner cubic Bezier on [0, 1]^2
// from (1, 0) tangent (-1, 0) to (0, 1) tangent (0, 1).
const BEVEL_ARC_LUT = (() => {
  const cumLen = new Float64Array(BEVEL_LUT_STEPS + 1)
  let [px, pz] = evalUnitBevelPoint(0)
  for (let i = 1; i <= BEVEL_LUT_STEPS; i++) {
    const [nx, nz] = evalUnitBevelPoint(i / BEVEL_LUT_STEPS)
    cumLen[i] = cumLen[i - 1] + Math.hypot(nx - px, nz - pz)
    px = nx
    pz = nz
  }
  return { cumLen, unitLen: cumLen[BEVEL_LUT_STEPS] }
})()

function sampleUnitBevel(uArc: number, out = scratchBevel) {
  const { cumLen, unitLen } = BEVEL_ARC_LUT
  const target = THREE.MathUtils.clamp(uArc, 0, unitLen)
  let lo = 0
  let hi = BEVEL_LUT_STEPS
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1
    if (cumLen[mid] <= target) lo = mid
    else hi = mid
  }
  const segLen = cumLen[hi] - cumLen[lo]
  const frac = segLen > 1e-12 ? (target - cumLen[lo]) / segLen : 0
  const t = (lo + frac) / BEVEL_LUT_STEPS

  const h = BEVEL_HANDLE_RATIO
  const u = 1 - t
  const u2 = u * u
  const t2 = t * t
  const dx = -3 * h * u2 - 6 * (1 - h) * u * t
  const dz = 6 * (1 - h) * u * t + 3 * h * t2
  const len = Math.hypot(dx, dz) || 1
  out.x = u2 * u + 3 * u2 * t * (1 - h)
  out.z = 3 * u * t2 * (1 - h) + t2 * t
  out.dx = dx / len
  out.dz = dz / len
  return out
}

function pointToCellDistSq(
  px: number,
  pz: number,
  cx: number,
  cz: number
): number {
  const dx = Math.max(cx - px, 0, px - (cx + 1))
  const dz = Math.max(cz - pz, 0, pz - (cz + 1))
  return dx * dx + dz * dz
}

function collectRuns(layout: DungeonFloorLayout): RailRun[] {
  const pieces: { alongX: boolean; lane: number; along: number }[] = []
  for (const p of layout.props) {
    if (p.kind !== 'mine_rail') continue
    if (railAlongX(p)) {
      pieces.push({ alongX: true, lane: p.z, along: p.x })
    } else {
      pieces.push({ alongX: false, lane: p.x, along: p.z })
    }
  }
  // Matches Rust `(bool, i32, i32)` sort order: Z runs (false) before X runs (true).
  pieces.sort(
    (a, b) =>
      Number(a.alongX) - Number(b.alongX) ||
      a.lane - b.lane ||
      a.along - b.along
  )
  const runs: RailRun[] = []
  for (const p of pieces) {
    const last = runs[runs.length - 1]
    if (
      last &&
      last.alongX === p.alongX &&
      last.lane === p.lane &&
      last.end === p.along
    ) {
      last.end += RAIL_LENGTH
    } else {
      runs.push({
        alongX: p.alongX,
        lane: p.lane,
        start: p.along,
        end: p.along + RAIL_LENGTH,
      })
    }
  }
  return runs
}

function matchRunEnd(run: RailRun, axis: number): RunEndMatch | null {
  if (run.end <= axis + 1) {
    const dist = axis + 0.5 - run.end
    return dist <= MAX_CORNER_GAP ? { side: -1, dist, end: 1 } : null
  }
  if (run.start >= axis) {
    const dist = run.start - (axis + 0.5)
    return dist <= MAX_CORNER_GAP ? { side: 1, dist, end: 0 } : null
  }
  return null
}

function spanCorridor(
  run: RailRun,
  side: -1 | 1,
  target: number,
  check: (c: number) => boolean
): boolean {
  const from = side === -1 ? run.end : target
  const to = side === -1 ? target : run.start - 1
  for (let c = from; c <= to; c++) {
    if (!check(c)) return false
  }
  return true
}

function minRockDistanceSq(
  corner: MineRailCorner,
  isCarved: (x: number, z: number) => boolean,
  floorSq: number
): number {
  let minD2 = Infinity
  const samples = 24
  for (let i = 0; i <= samples; i++) {
    const s = (i / samples) * corner.totalLen
    const { x, z } = sampleRailCorner(corner, s, scratchSample)
    const gx = Math.floor(x)
    const gz = Math.floor(z)
    for (let dz = -1; dz <= 1; dz++) {
      for (let dx = -1; dx <= 1; dx++) {
        const cx = gx + dx
        const cz = gz + dz
        if (!isCarved(cx, cz)) {
          const d2 = pointToCellDistSq(x, z, cx, cz)
          if (d2 < minD2) {
            minD2 = d2
            if (minD2 <= floorSq) return minD2
          }
        }
      }
    }
  }
  return minD2
}

function makeCorner(
  ix: number,
  iz: number,
  xSide: -1 | 1,
  zSide: -1 | 1,
  xDist: number,
  zDist: number,
  radius: number,
  beveled: boolean
): MineRailCorner {
  const straightX = Math.max(0, xDist - radius)
  const straightZ = Math.max(0, zDist - radius)
  const arcLen = (beveled ? BEVEL_ARC_LUT.unitLen : Math.PI / 2) * radius
  return {
    ix,
    iz,
    xSide,
    zSide,
    xDist,
    radius,
    straightX,
    arcLen,
    totalLen: straightX + arcLen + straightZ,
    beveled,
  }
}

function findIndexedCorners(
  layout: DungeonFloorLayout,
  grid: number,
  runs: RailRun[]
): IndexedCorner[] {
  const xIndices: number[] = []
  const zIndices: number[] = []
  for (let i = 0; i < runs.length; i++) {
    if (runs[i].alongX) xIndices.push(i)
    else zIndices.push(i)
  }
  if (xIndices.length === 0 || zIndices.length === 0) return []

  const inRoom = (x: number, z: number) =>
    layout.rooms.some((r) => rectContains(r, x, z))
  const isCarved = (x: number, z: number) =>
    x >= 0 && x < grid && z >= 0 && z < grid && layout.carved[x + z * grid]
  const isCorridor = (x: number, z: number) => isCarved(x, z) && !inRoom(x, z)

  const usedEnd = new Uint8Array(runs.length * 2)
  const corners: IndexedCorner[] = []

  for (const xi of xIndices) {
    const xr = runs[xi]
    for (const zi of zIndices) {
      const zr = runs[zi]
      const ix = zr.lane
      const iz = xr.lane

      const xMatch = matchRunEnd(xr, ix)
      if (!xMatch || usedEnd[xi * 2 + xMatch.end]) continue
      const zMatch = matchRunEnd(zr, iz)
      if (!zMatch || usedEnd[zi * 2 + zMatch.end]) continue

      const { side: xSide, dist: xDist } = xMatch
      const { side: zSide, dist: zDist } = zMatch

      const normalOk =
        spanCorridor(xr, xSide, ix, (x) => isCorridor(x, iz)) &&
        spanCorridor(zr, zSide, iz, (z) => isCorridor(ix, z))

      // Outer L-bends from corridor_legs can leave the single outer corner cell uncarved.
      const bevelOk =
        !normalOk &&
        !isCorridor(ix, iz) &&
        isCorridor(ix + xSide, iz + zSide) &&
        spanCorridor(xr, xSide, ix + xSide, (x) => isCorridor(x, iz)) &&
        spanCorridor(zr, zSide, iz + zSide, (z) => isCorridor(ix, z))

      if (!normalOk && !bevelOk) continue

      const maxR = Math.min(xDist, zDist)
      let chosen: MineRailCorner | null = null
      let bestDistSq = -1
      for (const r of CANDIDATE_RADII) {
        if (r > maxR + EPS) continue
        const candidate = makeCorner(
          ix,
          iz,
          xSide,
          zSide,
          xDist,
          zDist,
          r,
          bevelOk
        )
        const d2 = minRockDistanceSq(candidate, isCarved, bestDistSq)
        if (d2 >= MIN_CLEARANCE_SQ) {
          chosen = candidate
          break
        }
        if (d2 > bestDistSq) {
          bestDistSq = d2
          chosen = candidate
        }
      }
      if (!chosen) continue

      usedEnd[xi * 2 + xMatch.end] = 1
      usedEnd[zi * 2 + zMatch.end] = 1
      corners.push({
        xRunIdx: xi,
        xEnd: xMatch.end,
        zRunIdx: zi,
        zEnd: zMatch.end,
        corner: chosen,
      })
    }
  }

  return corners
}

export function buildFloorRailData(
  layout: DungeonFloorLayout,
  grid: number
): FloorRailData {
  const cached = floorRailCache.get(layout)
  if (cached) return cached

  const runs = collectRuns(layout)
  if (runs.length === 0) {
    const empty: FloorRailData = { corners: [], tracks: [] }
    floorRailCache.set(layout, empty)
    return empty
  }
  const indexed = findIndexedCorners(layout, grid, runs)
  const corners = indexed.map((c) => c.corner)

  interface AdjLink {
    cornerIdx: number
    nextRun: number
    nextEntry: 0 | 1
    xToZ: boolean
  }
  const adj: [AdjLink | null, AdjLink | null][] = runs.map(() => [null, null])
  for (let ci = 0; ci < indexed.length; ci++) {
    const c = indexed[ci]
    adj[c.xRunIdx][c.xEnd] = {
      cornerIdx: ci,
      nextRun: c.zRunIdx,
      nextEntry: c.zEnd,
      xToZ: true,
    }
    adj[c.zRunIdx][c.zEnd] = {
      cornerIdx: ci,
      nextRun: c.xRunIdx,
      nextEntry: c.xEnd,
      xToZ: false,
    }
  }

  const visited = new Uint8Array(runs.length)
  const tracks: MineRailTrack[] = []

  const buildChain = (startRun: number, entryEnd: 0 | 1): MineRailTrack => {
    const legs: MineRailTrackLeg[] = []
    const trackCorners: MineRailTrackCorner[] = []
    const stops: MineRailTrackStop[] = []
    let curRun = startRun
    let curEntry: 0 | 1 = entryEnd
    let arcCursor = 0

    for (;;) {
      visited[curRun] = 1
      const run = runs[curRun]
      const forwardDir: -1 | 1 = curEntry === 0 ? 1 : -1
      const legIdx = legs.length
      const runLen = run.end - run.start
      const arcStart = arcCursor
      const arcEnd = arcCursor + runLen
      legs.push({
        alongX: run.alongX,
        lane: run.lane,
        start: run.start,
        end: run.end,
        forwardDir,
        arcStart,
        arcEnd,
      })

      const stopCount = Math.max(0, runLen - 1)
      for (let k = 0; k < stopCount; k++) {
        const along = forwardDir === 1 ? run.start + k : run.end - 2 - k
        stops.push({
          x: run.alongX ? along : run.lane,
          z: run.alongX ? run.lane : along,
          alongX: run.alongX,
          legIdx,
          arcS: arcStart + 1 + k,
        })
      }
      arcCursor = arcEnd

      const exitEnd: 0 | 1 = curEntry === 0 ? 1 : 0
      const link = adj[curRun][exitEnd]
      if (!link || visited[link.nextRun]) break

      const corner = corners[link.cornerIdx]
      trackCorners.push({
        corner,
        xToZ: link.xToZ,
        arcStart: arcCursor,
        arcEnd: arcCursor + corner.totalLen,
      })
      arcCursor += corner.totalLen
      curRun = link.nextRun
      curEntry = link.nextEntry
    }

    return { legs, corners: trackCorners, stops, totalLen: arcCursor }
  }

  for (let start = 0; start < runs.length; start++) {
    if (visited[start]) continue
    const freeEnd: 0 | 1 | null =
      adj[start][0] === null ? 0 : adj[start][1] === null ? 1 : null
    if (freeEnd !== null) tracks.push(buildChain(start, freeEnd))
  }
  for (let start = 0; start < runs.length; start++) {
    if (!visited[start]) tracks.push(buildChain(start, 0))
  }

  const data: FloorRailData = { corners, tracks }
  floorRailCache.set(layout, data)
  return data
}

export function findMineRailCorners(
  layout: DungeonFloorLayout,
  grid: number
): MineRailCorner[] {
  return buildFloorRailData(layout, grid).corners
}

export function locateCartOnTracks(
  tracks: MineRailTrack[],
  prop: { x: number; z: number; rotation: number }
): MineRailCartRef | null {
  const alongX = railAlongX(prop)
  for (const track of tracks) {
    const homeIdx = track.stops.findIndex(
      (s) => s.x === prop.x && s.z === prop.z && s.alongX === alongX
    )
    if (homeIdx !== -1) {
      const leg = track.legs[track.stops[homeIdx].legIdx]
      return { track, homeIdx, sign: leg.forwardDir }
    }
  }
  return null
}

export function cartTrackArcS(ref: MineRailCartRef, offset: number): number {
  const idx = THREE.MathUtils.clamp(
    ref.homeIdx + offset * ref.sign,
    0,
    ref.track.stops.length - 1
  )
  return ref.track.stops[idx].arcS
}

export function cartRollDistance(
  layout: DungeonFloorLayout | null,
  grid: number,
  propId: number,
  fromOffset: number,
  toOffset: number
): number {
  const prop = layout?.props[propId]
  if (layout && prop && prop.kind === 'mine_rail_cart') {
    const ref = locateCartOnTracks(
      buildFloorRailData(layout, grid).tracks,
      prop
    )
    if (ref) {
      return Math.abs(
        cartTrackArcS(ref, toOffset) - cartTrackArcS(ref, fromOffset)
      )
    }
  }
  return Math.abs(toOffset - fromOffset)
}

export function sampleRailTrack(
  track: MineRailTrack,
  s: number,
  out: RailCurveSample = { x: 0, z: 0, tx: 0, tz: 0 }
): RailCurveSample {
  const clamped = THREE.MathUtils.clamp(s, 0, track.totalLen)
  for (let i = 0; i < track.legs.length; i++) {
    const leg = track.legs[i]
    if (clamped <= leg.arcEnd || i === track.legs.length - 1) {
      const local = clamped - leg.arcStart
      const along = leg.forwardDir === 1 ? leg.start + local : leg.end - local
      out.x = leg.alongX ? along : leg.lane + 0.5
      out.z = leg.alongX ? leg.lane + 0.5 : along
      out.tx = leg.alongX ? leg.forwardDir : 0
      out.tz = leg.alongX ? 0 : leg.forwardDir
      return out
    }
    const tc = track.corners[i]
    if (clamped <= tc.arcEnd) {
      const local = clamped - tc.arcStart
      if (tc.xToZ) {
        return sampleRailCorner(tc.corner, local, out)
      }
      sampleRailCorner(tc.corner, tc.corner.totalLen - local, out)
      out.tx = -out.tx
      out.tz = -out.tz
      return out
    }
  }
  return out
}

export function sampleRailCorner(
  corner: MineRailCorner,
  s: number,
  out: RailCurveSample = { x: 0, z: 0, tx: 0, tz: 0 }
): RailCurveSample {
  const { ix, iz, xSide, zSide, xDist, radius, straightX, arcLen, totalLen } =
    corner
  const cx0 = ix + 0.5
  const cz0 = iz + 0.5
  const clamped = THREE.MathUtils.clamp(s, 0, totalLen)

  if (clamped <= straightX) {
    out.x = cx0 + xSide * (xDist - clamped)
    out.z = cz0
    out.tx = -xSide
    out.tz = 0
    return out
  }

  const arcS = clamped - straightX
  if (arcS <= arcLen) {
    if (corner.beveled) {
      const b = sampleUnitBevel(arcS / radius)
      out.x = cx0 + xSide * radius * b.x
      out.z = cz0 + zSide * radius * b.z
      out.tx = xSide * b.dx
      out.tz = zSide * b.dz
      return out
    }
    const a = arcS / radius
    const sinA = Math.sin(a)
    const cosA = Math.cos(a)
    out.x = cx0 + xSide * radius * (1 - sinA)
    out.z = cz0 + zSide * radius * (1 - cosA)
    out.tx = -xSide * cosA
    out.tz = zSide * sinA
    return out
  }

  const zS = arcS - arcLen
  out.x = cx0
  out.z = cz0 + zSide * (radius + zS)
  out.tx = 0
  out.tz = zSide
  return out
}

function lerpVertex(a: SliceVertex, b: SliceVertex, t: number): SliceVertex {
  const nx = a.nx + (b.nx - a.nx) * t
  const ny = a.ny + (b.ny - a.ny) * t
  const nz = a.nz + (b.nz - a.nz) * t
  const len = Math.hypot(nx, ny, nz) || 1
  return {
    x: a.x + (b.x - a.x) * t,
    y: a.y + (b.y - a.y) * t,
    z: a.z + (b.z - a.z) * t,
    nx: nx / len,
    ny: ny / len,
    nz: nz / len,
    u: a.u + (b.u - a.u) * t,
    v: a.v + (b.v - a.v) * t,
  }
}

function clipPolyAgainstPlane(
  poly: SliceVertex[],
  planeZ: number,
  keepGreater: boolean
): SliceVertex[] {
  const out: SliceVertex[] = []
  const n = poly.length
  if (n < 3) return out
  const inside = (v: SliceVertex) =>
    keepGreater ? v.z >= planeZ - EPS : v.z <= planeZ + EPS

  for (let i = 0; i < n; i++) {
    const a = poly[i]
    const b = poly[(i + 1) % n]
    const aIn = inside(a)
    const bIn = inside(b)
    if (aIn !== bIn) {
      const dz = b.z - a.z
      const t = Math.abs(dz) > 1e-12 ? (planeZ - a.z) / dz : 0
      out.push(lerpVertex(a, b, THREE.MathUtils.clamp(t, 0, 1)))
    }
    if (bIn) out.push(b)
  }
  return out
}

function vertexDedupKey(v: SliceVertex, zLocal: number): string {
  const q = (n: number) => Math.round(n * 1e4)
  return `${q(v.x)},${q(v.y)},${q(zLocal)},${q(v.nx)},${q(v.ny)},${q(v.nz)},${q(v.u)},${q(v.v)}`
}

function sliceGeometryIntoBays(
  geo: THREE.BufferGeometry,
  worldMatrix: THREE.Matrix4
): RailBay[] {
  const cached = bayCache.get(geo)
  if (cached) return cached

  const posAttr = geo.getAttribute('position')
  const normAttr = geo.getAttribute('normal')
  const uvAttr = geo.getAttribute('uv')
  const index = geo.getIndex()
  const triCount = index ? index.count / 3 : posAttr.count / 3

  const normalMatrix = new THREE.Matrix3().getNormalMatrix(worldMatrix)
  const tmpPos = new THREE.Vector3()
  const tmpNorm = new THREE.Vector3()

  const readVert = (idx: number): SliceVertex => {
    tmpPos.fromBufferAttribute(posAttr, idx).applyMatrix4(worldMatrix)
    if (normAttr) {
      tmpNorm
        .fromBufferAttribute(normAttr, idx)
        .applyMatrix3(normalMatrix)
        .normalize()
    } else {
      tmpNorm.set(0, 1, 0)
    }
    return {
      x: tmpPos.x,
      y: tmpPos.y,
      z: tmpPos.z,
      nx: tmpNorm.x,
      ny: tmpNorm.y,
      nz: tmpNorm.z,
      u: uvAttr ? uvAttr.getX(idx) : 0,
      v: uvAttr ? uvAttr.getY(idx) : 0,
    }
  }

  const bayPos: number[][] = Array.from({ length: BAY_COUNT }, () => [])
  const bayNorm: number[][] = Array.from({ length: BAY_COUNT }, () => [])
  const bayUv: number[][] = Array.from({ length: BAY_COUNT }, () => [])
  const bayIdx: number[][] = Array.from({ length: BAY_COUNT }, () => [])
  const bayVertMap = Array.from(
    { length: BAY_COUNT },
    () => new Map<string, number>()
  )

  const internVert = (
    bayIdxNum: number,
    bayStartZ: number,
    v: SliceVertex
  ): number => {
    const zLocal = v.z - bayStartZ
    const key = vertexDedupKey(v, zLocal)
    const map = bayVertMap[bayIdxNum]
    const existing = map.get(key)
    if (existing !== undefined) return existing
    const id = bayPos[bayIdxNum].length / 3
    map.set(key, id)
    bayPos[bayIdxNum].push(v.x, v.y, zLocal)
    bayNorm[bayIdxNum].push(v.nx, v.ny, v.nz)
    bayUv[bayIdxNum].push(v.u, v.v)
    return id
  }

  const pushTri = (
    bayIdxNum: number,
    bayStartZ: number,
    a: SliceVertex,
    b: SliceVertex,
    c: SliceVertex
  ) => {
    const abx = b.x - a.x
    const aby = b.y - a.y
    const abz = b.z - a.z
    const acx = c.x - a.x
    const acy = c.y - a.y
    const acz = c.z - a.z
    const cx = aby * acz - abz * acy
    const cy = abz * acx - abx * acz
    const cz = abx * acy - aby * acx
    if (cx * cx + cy * cy + cz * cz < 1e-12) return

    bayIdx[bayIdxNum].push(
      internVert(bayIdxNum, bayStartZ, a),
      internVert(bayIdxNum, bayStartZ, b),
      internVert(bayIdxNum, bayStartZ, c)
    )
  }

  const zStart = -RAIL_LENGTH / 2
  const zEnd = RAIL_LENGTH / 2

  for (let t = 0; t < triCount; t++) {
    const i0 = index ? index.getX(t * 3) : t * 3
    const i1 = index ? index.getX(t * 3 + 1) : t * 3 + 1
    const i2 = index ? index.getX(t * 3 + 2) : t * 3 + 2
    const v0 = readVert(i0)
    const v1 = readVert(i1)
    const v2 = readVert(i2)
    const minZ = Math.min(v0.z, v1.z, v2.z)
    const maxZ = Math.max(v0.z, v1.z, v2.z)

    // Skip flat end-cap triangles at the rail seam planes.
    if (maxZ <= zStart + EPS || minZ >= zEnd - EPS) continue

    const isFlatZ = maxZ - minZ < EPS
    const firstSlice = Math.max(0, Math.floor((minZ - zStart) / SUBSLICE_STEP))
    const lastSlice = Math.min(
      BAY_COUNT * SUBSLICES_PER_BAY - 1,
      Math.floor((maxZ - zStart) / SUBSLICE_STEP)
    )

    for (let sIdx = firstSlice; sIdx <= lastSlice; sIdx++) {
      const zLo = zStart + sIdx * SUBSLICE_STEP
      const zHi = zLo + SUBSLICE_STEP
      if (isFlatZ) {
        const zMid = (minZ + maxZ) * 0.5
        if (zMid < zLo - EPS || zMid >= zHi - EPS) continue
      } else if (maxZ <= zLo + EPS || minZ >= zHi - EPS) {
        continue
      }

      const bayIdxNum = Math.floor(sIdx / SUBSLICES_PER_BAY)
      const bayStartZ = zStart + bayIdxNum * BAY_LENGTH

      let poly: SliceVertex[] = [v0, v1, v2]
      if (minZ < zLo - EPS) poly = clipPolyAgainstPlane(poly, zLo, true)
      if (poly.length >= 3 && maxZ > zHi + EPS) {
        poly = clipPolyAgainstPlane(poly, zHi, false)
      }
      for (let k = 1; k + 1 < poly.length; k++) {
        pushTri(bayIdxNum, bayStartZ, poly[0], poly[k], poly[k + 1])
      }
    }
  }

  const bays: RailBay[] = bayPos.map((p, i) => {
    const vertexCount = p.length / 3
    return {
      positions: new Float32Array(p),
      normals: new Float32Array(bayNorm[i]),
      uvs: new Float32Array(bayUv[i]),
      indices:
        vertexCount <= 65535
          ? new Uint16Array(bayIdx[i])
          : new Uint32Array(bayIdx[i]),
      vertexCount,
    }
  })
  bayCache.set(geo, bays)
  return bays
}

export function buildMineRailCurvesMesh(
  template: THREE.Object3D,
  corners: MineRailCorner[]
): THREE.Mesh | null {
  if (corners.length === 0) return null

  template.updateMatrixWorld(true)
  let sourceMesh: THREE.Mesh | null = null
  template.traverse((obj) => {
    if (!sourceMesh && obj instanceof THREE.Mesh) sourceMesh = obj
  })
  if (!sourceMesh) return null

  const mesh = sourceMesh as THREE.Mesh
  const rootInverse = template.matrixWorld.clone().invert()
  const localMatrix = rootInverse.multiply(mesh.matrixWorld)
  const bays = sliceGeometryIntoBays(mesh.geometry, localMatrix)

  let totalVertices = 0
  let totalIndices = 0
  const cornerBayCounts = corners.map((c) => {
    const nBays = Math.max(2, Math.round(c.totalLen / BAY_LENGTH))
    for (let b = 0; b < nBays; b++) {
      const bay = bays[b % BAY_COUNT]
      totalVertices += bay.vertexCount
      totalIndices += bay.indices.length
    }
    return nBays
  })
  if (totalVertices === 0) return null

  const positions = new Float32Array(totalVertices * 3)
  const normals = new Float32Array(totalVertices * 3)
  const uvs = new Float32Array(totalVertices * 2)
  const indices =
    totalVertices <= 65535
      ? new Uint16Array(totalIndices)
      : new Uint32Array(totalIndices)

  let vOffset = 0
  let iOffset = 0
  for (let ci = 0; ci < corners.length; ci++) {
    const corner = corners[ci]
    const nBays = cornerBayCounts[ci]
    const bayScale = corner.totalLen / nBays

    for (let b = 0; b < nBays; b++) {
      const bay = bays[b % BAY_COUNT]
      const bPos = bay.positions
      const bNorm = bay.normals
      const bIdx = bay.indices
      const count = bay.vertexCount

      uvs.set(bay.uvs, vOffset * 2)
      for (let i = 0; i < bIdx.length; i++) {
        indices[iOffset + i] = bIdx[i] + vOffset
      }
      iOffset += bIdx.length

      for (let i = 0; i < count; i++) {
        const vx = bPos[i * 3]
        const vy = bPos[i * 3 + 1]
        const vzLocal = bPos[i * 3 + 2]

        const s = (b + vzLocal / BAY_LENGTH) * bayScale
        const { x, z, tx, tz } = sampleRailCorner(corner, s, scratchSample)
        // Right-handed local +X perpendicular to tangent T = (tx, 0, tz): R × Y = T.
        const rx = tz
        const rz = -tx

        const out3 = (vOffset + i) * 3
        positions[out3] = x + vx * rx
        positions[out3 + 1] = vy
        positions[out3 + 2] = z + vx * rz

        const nx = bNorm[i * 3]
        const ny = bNorm[i * 3 + 1]
        const nz = bNorm[i * 3 + 2]
        normals[out3] = nx * rx + nz * tx
        normals[out3 + 1] = ny
        normals[out3 + 2] = nx * rz + nz * tz
      }
      vOffset += count
    }
  }

  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute('position', new THREE.BufferAttribute(positions, 3))
  geometry.setAttribute('normal', new THREE.BufferAttribute(normals, 3))
  geometry.setAttribute('uv', new THREE.BufferAttribute(uvs, 2))
  geometry.setIndex(new THREE.BufferAttribute(indices, 1))
  geometry.computeBoundingSphere()
  geometry.computeBoundingBox()

  return new THREE.Mesh(geometry, mesh.material)
}

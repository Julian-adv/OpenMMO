import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import type { DungeonFloorLayout } from '../managers/dungeonManager'
import {
  dungeon_add_passability,
  dungeon_constants,
  dungeon_floor_level_for_passability,
  dungeon_layout,
  dungeon_passability_floor_cells,
  dungeon_rebuild_floor,
  dungeon_remove_passability,
  dungeon_set_layout_variants,
} from '../wasm/onlinerpg_shared'
import { initSharedWasm } from './ability.fixture'
import {
  buildFloorRailData,
  buildMineRailCurvesMesh,
  cartRollDistance,
  cartTrackArcS,
  findMineRailCorners,
  locateCartOnTracks,
  railAlongX,
  sampleRailCorner,
  sampleRailTrack,
} from './dungeon-mine-rail'

function mockRailTemplate(): THREE.Group {
  const group = new THREE.Group()
  const geo = new THREE.BoxGeometry(0.4, 0.1, 2.0, 1, 1, 1)
  geo.translate(0, 0.05, 0)
  const mat = new THREE.MeshStandardMaterial()
  group.add(new THREE.Mesh(geo, mat))
  return group
}

function pointToCellDist(px: number, pz: number, cx: number, cz: number) {
  const dx = Math.max(cx - px, 0, px - (cx + 1))
  const dz = Math.max(cz - pz, 0, pz - (cz + 1))
  return Math.hypot(dx, dz)
}

describe('mine rail corner curves', () => {
  it('connects Blackvein Mine corridor bends cleanly across variants', () => {
    initSharedWasm()
    const grid = dungeon_constants().grid
    let totalCorners = 0
    let beveledCorners = 0

    try {
      for (let variant = 0; variant < 5; variant++) {
        dungeon_set_layout_variants(
          ['blackvein_mine'],
          Uint32Array.from([variant])
        )
        const floors = dungeon_layout('blackvein_mine') as DungeonFloorLayout[]
        for (const layout of floors) {
          const corners = findMineRailCorners(layout, grid)
          if (layout.depth < 6 || layout.depth > 15) {
            expect(corners).toHaveLength(0)
            continue
          }
          const rails = layout.props.filter((p) => p.kind === 'mine_rail')
          const isCarved = (x: number, z: number) =>
            x >= 0 &&
            x < grid &&
            z >= 0 &&
            z < grid &&
            layout.carved[x + z * grid]

          for (const c of corners) {
            totalCorners++
            if (c.beveled) beveledCorners++

            const p0 = sampleRailCorner(c, 0)
            const p1 = sampleRailCorner(c, c.totalLen)
            expect(p0.tx).toBeCloseTo(-c.xSide, 6)
            expect(p0.tz).toBeCloseTo(0, 6)
            expect(p1.tx).toBeCloseTo(0, 6)
            expect(p1.tz).toBeCloseTo(c.zSide, 6)

            const matchesXEnd = rails.some(
              (r) =>
                railAlongX(r) &&
                Math.abs(r.z + 0.5 - p0.z) < 1e-6 &&
                (Math.abs(r.x - p0.x) < 1e-6 || Math.abs(r.x + 2 - p0.x) < 1e-6)
            )
            const matchesZEnd = rails.some(
              (r) =>
                !railAlongX(r) &&
                Math.abs(r.x + 0.5 - p1.x) < 1e-6 &&
                (Math.abs(r.z - p1.z) < 1e-6 || Math.abs(r.z + 2 - p1.z) < 1e-6)
            )
            expect(matchesXEnd).toBe(true)
            expect(matchesZEnd).toBe(true)

            let minRock = Infinity
            for (let i = 0; i <= 24; i++) {
              const pt = sampleRailCorner(c, (i / 24) * c.totalLen)
              const gx = Math.floor(pt.x)
              const gz = Math.floor(pt.z)
              for (let dz = -2; dz <= 2; dz++) {
                for (let dx = -2; dx <= 2; dx++) {
                  if (!isCarved(gx + dx, gz + dz)) {
                    minRock = Math.min(
                      minRock,
                      pointToCellDist(pt.x, pt.z, gx + dx, gz + dz)
                    )
                  }
                }
              }
            }
            expect(minRock).toBeGreaterThan(0.38)
          }
        }
      }
    } finally {
      dungeon_set_layout_variants([], new Uint32Array())
    }

    expect(totalCorners).toBeGreaterThan(50)
    expect(beveledCorners).toBeGreaterThan(0)
  })

  it.each([
    [-1, -1],
    [-1, 1],
    [1, -1],
    [1, 1],
  ] as const)(
    'is C1 continuous across straight and arc joins (xSide=%i, zSide=%i)',
    (xSide, zSide) => {
      const corner = {
        ix: 20,
        iz: 30,
        xSide,
        zSide,
        xDist: 2.5,
        radius: 1.5,
        straightX: 1.0,
        arcLen: (Math.PI / 2) * 1.5,
        totalLen: 3.0 + (Math.PI / 2) * 1.5,
        beveled: false,
      }
      const eps = 1e-5
      for (const seam of [corner.straightX, corner.straightX + corner.arcLen]) {
        const before = sampleRailCorner(corner, seam - eps)
        const after = sampleRailCorner(corner, seam + eps)
        expect(Math.hypot(after.x - before.x, after.z - before.z)).toBeLessThan(
          1e-4
        )
        expect(
          Math.hypot(after.tx - before.tx, after.tz - before.tz)
        ).toBeLessThan(1e-4)
        expect(Math.hypot(after.tx, after.tz)).toBeCloseTo(1, 6)
      }
    }
  )

  it('subdivides and bends indexed rail geometry with valid normals and bounds', () => {
    const template = mockRailTemplate()
    const corner = {
      ix: 10,
      iz: 10,
      xSide: -1 as const,
      zSide: 1 as const,
      xDist: 2.5,
      radius: 1.5,
      straightX: 1.0,
      arcLen: (Math.PI / 2) * 1.5,
      totalLen: 2.0 + (Math.PI / 2) * 1.5,
      beveled: false,
    }
    const mesh = buildMineRailCurvesMesh(template, [corner])
    expect(mesh).not.toBeNull()

    const geo = mesh!.geometry
    const pos = geo.getAttribute('position')
    const norm = geo.getAttribute('normal')
    const idx = geo.getIndex()
    expect(idx).not.toBeNull()
    expect(pos.count).toBeGreaterThan(100)
    expect(idx!.count).toBeGreaterThan(pos.count)

    for (let i = 0; i < pos.count; i++) {
      expect(Number.isFinite(pos.getX(i))).toBe(true)
      expect(Number.isFinite(pos.getY(i))).toBe(true)
      expect(Number.isFinite(pos.getZ(i))).toBe(true)
      expect(Math.hypot(norm.getX(i), norm.getY(i), norm.getZ(i))).toBeCloseTo(
        1,
        4
      )
    }

    const box = geo.boundingBox!
    expect(box.min.x).toBeCloseTo(8.0, 2)
    expect(box.max.x).toBeCloseTo(10.7, 2)
    expect(box.min.z).toBeCloseTo(10.3, 2)
    expect(box.max.z).toBeCloseTo(13.0, 2)
    expect(box.min.y).toBeCloseTo(0, 4)
    expect(box.max.y).toBeCloseTo(0.1, 4)

    geo.dispose()
  })

  it('samples multi-leg rail tracks continuously and matches WASM cart passability past corners', () => {
    initSharedWasm()
    const grid = dungeon_constants().grid
    const floors = dungeon_layout('blackvein_mine') as DungeonFloorLayout[]
    dungeon_add_passability('blackvein_mine', 0, 0, 0)
    let verifiedCrossCorner = false

    try {
      for (const layout of floors) {
        if (layout.depth < 6 || layout.depth > 15) continue
        const { tracks } = buildFloorRailData(layout, grid)

        for (const track of tracks) {
          for (let i = 0; i < track.corners.length; i++) {
            const tc = track.corners[i]
            for (const seam of [tc.arcStart, tc.arcEnd]) {
              const before = sampleRailTrack(track, seam - 1e-4)
              const after = sampleRailTrack(track, seam + 1e-4)
              expect(
                Math.hypot(after.x - before.x, after.z - before.z)
              ).toBeLessThan(1e-3)
              expect(
                Math.hypot(after.tx - before.tx, after.tz - before.tz)
              ).toBeLessThan(1e-3)
            }
          }
        }

        for (let propId = 0; propId < layout.props.length; propId++) {
          const prop = layout.props[propId]
          if (prop.kind !== 'mine_rail_cart') continue
          const ref = locateCartOnTracks(tracks, prop)
          expect(ref).not.toBeNull()
          if (!ref || ref.track.legs.length < 2) continue

          const homeLeg = ref.track.stops[ref.homeIdx].legIdx
          const otherIdx = ref.track.stops.findIndex(
            (s) => s.legIdx !== homeLeg
          )
          if (otherIdx === -1) continue

          const offset = (otherIdx - ref.homeIdx) * ref.sign
          const targetStop = ref.track.stops[otherIdx]
          const s = cartTrackArcS(ref, offset)
          const pt = sampleRailTrack(ref.track, s)

          expect(Math.abs(pt.tx) > Math.abs(pt.tz)).toBe(targetStop.alongX)
          expect(pt.x).toBeCloseTo(
            targetStop.x + (targetStop.alongX ? 1 : 0.5),
            5
          )
          expect(pt.z).toBeCloseTo(
            targetStop.z + (targetStop.alongX ? 0.5 : 1),
            5
          )
          expect(
            cartRollDistance(layout, grid, propId, 0, offset)
          ).toBeGreaterThan(Math.abs(offset))

          dungeon_rebuild_floor(
            'blackvein_mine',
            layout.depth,
            new Uint32Array(),
            new Uint32Array(),
            Uint32Array.from([propId]),
            Int32Array.from([offset]),
            'Upper',
            'Upper'
          )
          const floorCells = dungeon_passability_floor_cells(
            'blackvein_mine',
            dungeon_floor_level_for_passability(-layout.depth)
          ) as { cells: Uint8Array; originX: number; originZ: number } | null
          expect(floorCells).not.toBeNull()
          const c0 = targetStop.x + targetStop.z * grid
          const c1 = targetStop.alongX
            ? targetStop.x + 1 + targetStop.z * grid
            : targetStop.x + (targetStop.z + 1) * grid
          expect(floorCells!.cells[c0] & 0x0f).toBe(0x0f)
          expect(floorCells!.cells[c1] & 0x0f).toBe(0x0f)
          verifiedCrossCorner = true
          break
        }
      }
    } finally {
      dungeon_remove_passability('blackvein_mine')
    }

    expect(verifiedCrossCorner).toBe(true)
  })
})

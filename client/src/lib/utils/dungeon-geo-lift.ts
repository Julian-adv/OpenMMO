/**
 * dungeon-geo-lift.ts — the mine lift that joins two floors: a plank car under
 * a timber frame, the fenced shaft it runs in, its swing gates and its lever.
 */
import * as THREE from 'three'
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js'
import type { DungeonShaft } from '../managers/dungeonManager'
import {
  addMergedMeshes,
  HOUSING_TEXTURES,
  type GeoEntry,
} from './house-geo-utils'
import { addBox, quadMeshBuilder } from './dungeon-geo-primitives'
import {
  DUNGEON_FLOOR_TEXTURE_IDX,
  DUNGEON_FLOOR_UV_SCALE,
  SHADOW_CONTACT_LIFT,
  SLAB_THICKNESS,
  type DungeonGeoCtx,
} from './dungeon-geo-constants'

const texture = (label: string) =>
  HOUSING_TEXTURES.findIndex((e) => e.label === label)
const DECK_TEXTURE = texture('Weathered')
const BEAM_TEXTURE = texture('Timber')

const iron = new THREE.MeshStandardMaterial({
  color: 0x57504a,
  metalness: 0.55,
  roughness: 0.55,
})
const ROPE_STRANDS = 3

function once<T>(make: () => T) {
  let made: T | undefined
  return () => (made ??= make())
}

/** A repeating tile painted by `shade(u, v)`, which returns sRGB 0–255. */
function paintedTile(shade: (u: number, v: number) => number[]) {
  const size = 64
  const data = new Uint8Array(size * size * 4)
  for (let y = 0; y < size; y++)
    for (let x = 0; x < size; x++)
      data.set(
        [...shade((x + 0.5) / size, (y + 0.5) / size), 255],
        (x + y * size) * 4
      )
  const tile = new THREE.DataTexture(data, size, size)
  tile.wrapS = tile.wrapT = THREE.RepeatWrapping
  tile.colorSpace = THREE.SRGBColorSpace
  tile.magFilter = THREE.LinearFilter
  tile.minFilter = THREE.LinearMipmapLinearFilter
  tile.generateMipmaps = true
  tile.anisotropy = 4
  tile.needsUpdate = true
  return tile
}

/** Painted on the first lift built. */
const paintedMaterials = once(() => ({
  hazardStripes: new THREE.MeshStandardMaterial({
    map: paintedTile((u, v) =>
      (u + v) % 1 < 0.5 ? [226, 172, 28] : [30, 27, 24]
    ),
    roughness: 0.65,
  }),
  rope: new THREE.MeshStandardMaterial({
    map: paintedTile((u, v) => {
      const across = (u * ROPE_STRANDS + v) % 1
      const light = 0.3 + 0.7 * Math.sin(across * Math.PI) ** 0.7
      return [196 * light, 160 * light, 104 * light]
    }),
    roughness: 0.95,
  }),
}))
const leverMetal = new THREE.MeshStandardMaterial({
  color: 0xb9ad98,
  metalness: 0.35,
  roughness: 0.45,
})
const leverGrip = new THREE.MeshStandardMaterial({
  color: 0xb5341f,
  roughness: 0.5,
})
/** Hides the shaft from outside, where nothing but dark is drawn. */
const voidMaterial = new THREE.MeshBasicMaterial({ color: 0x000000 })
const hitboxMaterial = new THREE.MeshBasicMaterial({ visible: false })
const noRaycast = () => {}

const DECK_THICKNESS = 0.12
const FRAME_HEIGHT = 2.6
const ROPE_TOP = 6
const ROPE_RADIUS = 0.055
/** Rope length one strand moves over by a strand. */
const ROPE_LAY = 0.13
const GATE_THICKNESS = 0.1
const STRIPE_PERIOD = 0.4
const RAIL_HEIGHT = 0.95
const GATE_OPEN_ANGLE = 1.45
const LEVER_ANGLE = 0.42
const LEVER_LENGTH = 1.1
const GRIP_LENGTH = 0.24
export const LEVER_LABEL_Y = 1.4

export interface DungeonLift {
  /** Upper floor of the lift. */
  depth: number
  onUpperFloor: boolean
  /** Child of the floor group; its y is the car's height over this floor. */
  car: THREE.Group
  gates: { pivot: THREE.Group; openAngle: number }[]
  gateOpen: number
  /** Its running sound has started. */
  sounding: boolean
  /** Sits in the floor's frame but apart from its group, for clicks. */
  lever: THREE.Group
  handle: THREE.Group
}

/** One mesh of iron boxes, each `[w, h, d, x, y, z]`. */
function ironBoxes(
  ...boxes: [number, number, number, number, number, number][]
) {
  const parts = boxes.map(([w, h, d, x, y, z]) =>
    new THREE.BoxGeometry(w, h, d).translate(x, y, z)
  )
  const mesh = new THREE.Mesh(mergeGeometries(parts), iron)
  for (const part of parts) part.dispose()
  mesh.castShadow = true
  mesh.receiveShadow = true
  return mesh
}

function ropeUp(from: number) {
  const length = ROPE_TOP - from
  const geometry = new THREE.CylinderGeometry(
    ROPE_RADIUS,
    ROPE_RADIUS,
    length,
    12,
    1,
    true
  )
  const uv = geometry.getAttribute('uv')
  for (let i = 0; i < uv.count; i++)
    uv.setY(i, (uv.getY(i) * length) / ROPE_LAY)
  const mesh = new THREE.Mesh(geometry, paintedMaterials().rope)
  mesh.position.y = from + length / 2
  mesh.castShadow = true
  mesh.receiveShadow = true
  return mesh
}

/** A striped bar along X; the stripes run at 45° on every long face. */
function gateBar(length: number, x: number) {
  const bar = new THREE.Mesh(
    new THREE.BoxGeometry(length, GATE_THICKNESS, GATE_THICKNESS),
    paintedMaterials().hazardStripes
  )
  bar.position.x = x
  bar.castShadow = true
  bar.receiveShadow = true
  const at = bar.geometry.getAttribute('position')
  const uv = bar.geometry.getAttribute('uv')
  for (let i = 0; i < uv.count; i++)
    uv.setXY(
      i,
      (at.getX(i) + at.getZ(i)) / STRIPE_PERIOD,
      at.getY(i) / STRIPE_PERIOD
    )
  return bar
}

function silence(group: THREE.Object3D) {
  group.traverse((o) => {
    if (o instanceof THREE.Mesh) o.raycast = noRaycast
  })
}

function buildCar(size: number) {
  const half = size / 2
  const car = new THREE.Group()
  const deck: GeoEntry[] = []
  addBox(
    deck,
    DECK_TEXTURE,
    size - 0.08,
    DECK_THICKNESS,
    size - 0.08,
    0,
    SHADOW_CONTACT_LIFT - DECK_THICKNESS / 2,
    0
  )
  addMergedMeshes(car, deck)

  const frame = new THREE.Group()
  const beams: GeoEntry[] = []
  const post = half - 0.16
  for (const x of [-post, post])
    for (const z of [-post, post])
      addBox(
        beams,
        BEAM_TEXTURE,
        0.1,
        FRAME_HEIGHT,
        0.1,
        x,
        FRAME_HEIGHT / 2,
        z
      )
  const top = FRAME_HEIGHT - 0.07
  for (const s of [-post, post]) {
    addBox(beams, BEAM_TEXTURE, post * 2, 0.14, 0.12, 0, top, s)
    addBox(beams, BEAM_TEXTURE, 0.12, 0.14, post * 2, s, top, 0)
  }
  addBox(beams, BEAM_TEXTURE, post * 2, 0.18, 0.18, 0, top + 0.12, 0)
  addMergedMeshes(frame, beams)
  const edge = half - 0.07
  const rim = size - 0.08
  frame.add(
    ropeUp(top),
    ironBoxes(
      [rim, 0.03, 0.08, 0, 0.03, -edge],
      [rim, 0.03, 0.08, 0, 0.03, edge],
      [0.08, 0.03, rim, -edge, 0.03, 0],
      [0.08, 0.03, rim, edge, 0.03, 0],
      [0.3, 0.2, 0.3, 0, top + 0.28, 0]
    )
  )
  silence(frame)
  car.add(frame)
  return car
}

/** Rock faces and floor of the shaft under an upper floor. */
function buildPit(size: number, ctx: DungeonGeoCtx, wallTexture: number) {
  const half = size / 2
  const entries: GeoEntry[] = []
  const wall = quadMeshBuilder(1)
  const v = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z)
  const top = -SLAB_THICKNESS
  const bottom = -ctx.floorHeight
  for (const s of [-half, half]) {
    wall.addQuad(
      v(-half, bottom, s),
      v(half, bottom, s),
      v(half, top, s),
      v(-half, top, s),
      v(0, 0, -Math.sign(s))
    )
    wall.addQuad(
      v(s, bottom, -half),
      v(s, bottom, half),
      v(s, top, half),
      v(s, top, -half),
      v(-Math.sign(s), 0, 0)
    )
  }
  wall.finish(entries, wallTexture)
  const ground = quadMeshBuilder(DUNGEON_FLOOR_UV_SCALE)
  const y = bottom - SHADOW_CONTACT_LIFT
  ground.addQuad(
    v(-half, y, -half),
    v(half, y, -half),
    v(half, y, half),
    v(-half, y, half),
    v(0, 1, 0)
  )
  ground.finish(entries, DUNGEON_FLOOR_TEXTURE_IDX)
  const pit = new THREE.Group()
  addMergedMeshes(pit, entries)
  const depth = top - y
  const shell = new THREE.CylinderGeometry(
    (half + 0.02) * Math.SQRT2,
    (half + 0.02) * Math.SQRT2,
    depth,
    4,
    1,
    true,
    Math.PI / 4
  )
  const outside = new THREE.Mesh(shell, voidMaterial)
  outside.position.y = top - depth / 2
  pit.add(outside)
  for (const child of pit.children) child.castShadow = false
  silence(pit)
  return pit
}

/** Rails on the two closed sides; the car opens along local Z. */
function buildFence(size: number) {
  const half = size / 2
  const entries: GeoEntry[] = []
  const posts = [-half, -half / 3, half / 3, half]
  const beam = (
    w: number,
    h: number,
    d: number,
    x: number,
    y: number,
    z: number
  ) => addBox(entries, BEAM_TEXTURE, w, h, d, x, y, z)
  for (const p of posts) {
    beam(0.1, RAIL_HEIGHT, 0.1, -half, RAIL_HEIGHT / 2, p)
    beam(0.1, RAIL_HEIGHT, 0.1, half, RAIL_HEIGHT / 2, p)
  }
  for (const y of [0.45, RAIL_HEIGHT]) {
    beam(0.06, 0.08, size, -half, y, 0)
    beam(0.06, 0.08, size, half, y, 0)
  }
  const fence = new THREE.Group()
  addMergedMeshes(fence, entries)
  silence(fence)
  return fence
}

function buildGates(size: number): DungeonLift['gates'] {
  const half = size / 2
  return [-half, half].flatMap((end) =>
    [-1, 1].map((side) => {
      const pivot = new THREE.Group()
      pivot.position.set(side * half, RAIL_HEIGHT - 0.1, end)
      const length = half - 0.05
      pivot.add(gateBar(length, (-side * length) / 2))
      silence(pivot)
      return { pivot, openAngle: -side * GATE_OPEN_ANGLE }
    })
  )
}

function buildLever() {
  const lever = new THREE.Group()
  lever.add(
    ironBoxes(
      [0.34, 0.04, 0.6, 0, 0.02, 0],
      [0.05, 0.08, 0.5, -0.07, 0.06, 0],
      [0.05, 0.08, 0.5, 0.07, 0.06, 0]
    )
  )
  // Pivots at the floor, so the whole rod tilts.
  const handle = new THREE.Group()
  const rod = new THREE.Mesh(
    new THREE.CylinderGeometry(0.028, 0.034, LEVER_LENGTH, 10),
    leverMetal
  )
  rod.position.y = LEVER_LENGTH / 2
  const grip = new THREE.Mesh(
    new THREE.CylinderGeometry(0.05, 0.045, GRIP_LENGTH, 14),
    leverGrip
  )
  grip.position.y = LEVER_LENGTH - GRIP_LENGTH / 2 + 0.02
  for (const mesh of [rod, grip]) mesh.castShadow = true
  handle.add(rod, grip)
  lever.add(handle)
  silence(lever)
  const hitbox = new THREE.Mesh(
    new THREE.BoxGeometry(0.9, LEVER_LABEL_Y, 0.9),
    hitboxMaterial
  )
  hitbox.position.y = LEVER_LABEL_Y / 2
  lever.add(hitbox)
  return { lever, handle }
}

/** Build one floor's view of a lift into `group`; null for stairs. */
export function buildDungeonLift(
  group: THREE.Group,
  shaft: DungeonShaft,
  depth: number,
  onUpperFloor: boolean,
  ctx: DungeonGeoCtx,
  wallTexture: number
): DungeonLift | null {
  if (!shaft.lift) return null
  const { size, lever: leverCell } = shaft.lift
  const frame = new THREE.Group()
  frame.position.set(shaft.x + size / 2, 0, shaft.z + size / 2)
  // Local +Z faces the lever's end: south, or west for a lift along X.
  frame.rotation.y = shaft.alongZ ? 0 : -Math.PI / 2
  const car = buildCar(size)
  const gates = buildGates(size)
  frame.add(car, buildFence(size), ...gates.map((g) => g.pivot))
  if (onUpperFloor) frame.add(buildPit(size, ctx, wallTexture))
  group.add(frame)

  const { lever, handle } = buildLever()
  lever.position.set(leverCell[0] + 0.5, 0, leverCell[1] + 0.5)
  lever.rotation.y = frame.rotation.y
  return {
    depth,
    onUpperFloor,
    car,
    gates,
    gateOpen: 0,
    sounding: false,
    lever,
    handle,
  }
}

/** Pose a lift for a car `height` above its lower floor. */
export function poseDungeonLift(
  lift: DungeonLift,
  height: number,
  open: boolean,
  headingDown: boolean,
  ease: number
) {
  lift.car.position.y = height
  const target = open ? 1 : 0
  lift.gateOpen += (target - lift.gateOpen) * ease
  for (const g of lift.gates) g.pivot.rotation.z = g.openAngle * lift.gateOpen
  const angle = headingDown ? LEVER_ANGLE : -LEVER_ANGLE
  lift.handle.rotation.x += (angle - lift.handle.rotation.x) * ease
}

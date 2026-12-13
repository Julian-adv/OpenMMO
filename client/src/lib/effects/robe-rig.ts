import * as THREE from 'three'

export interface RobePhysics {
  waist_height_m: number
  hem_height_m: number
  center_z_m: number
  waist_radii_m: [number, number]
  vertices?: number[]
  // Without `vertices`, vertices below this height that are not fixed follow the hem.
  driven_below_m?: number
  fixed_vertices?: number[]
  // Fraction of the clearance angle to apply; a short skirt reads better grazing the thigh than flaring.
  lift?: number
  longSkirt?: boolean
  // With colliders, moving legs still drive the hem by this much so running keeps its bounce.
  follow?: number
  blend_m?: number
  max_angle?: number
  // Limits which hem columns drive this mesh, so a flap moves as one piece instead of splaying sideways.
  columns_deg?: [number, number]
  // With colliders, each hem column lifts only until it clears them instead of following the thigh axis.
  colliders?: {
    bone: string
    center: [number, number, number]
    radii: [number, number, number]
  }[]
}

const COLUMNS = 4
// Front and back columns sit on the centerline, so both legs share one control there.
const CONTROLS = [
  { sides: [0, 1], column: 0 },
  { sides: [0, 1], column: COLUMNS - 1 },
  ...[0, 1].flatMap((side) =>
    Array.from({ length: COLUMNS - 2 }, (_, i) => ({
      sides: [side],
      column: i + 1,
    }))
  ),
]
const controlIndex = (side: number, column: number) =>
  column === 0
    ? 0
    : column === COLUMNS - 1
      ? 1
      : 1 + side * (COLUMNS - 2) + column
const FRONT_NEIGHBORS = [controlIndex(0, 1), controlIndex(1, 1)]
function controlFrame(config: RobePhysics, index: number) {
  const { sides, column } = CONTROLS[index]
  const angle = (column / (COLUMNS - 1)) * Math.PI
  const outward = new THREE.Vector3(
    (sides[0] === 0 ? 1 : -1) * Math.sin(angle),
    0,
    Math.cos(angle)
  )
  const pivot = new THREE.Vector3(
    outward.x * config.waist_radii_m[0],
    config.waist_height_m,
    config.center_z_m + outward.z * config.waist_radii_m[1]
  )
  return { outward, pivot }
}
const STEP = 1 / 30
const MAX_ANGLE = 1.65
const SWEEP = 0.05
// Thigh swing (rad/s) at which `follow` applies in full; standing poses hang on clearance alone.
const ACTIVE_SPEED = 3
const CLEARANCE = 1.3
// A flared panel bows toward the body between waist and hem, so each control tests the innermost
// point of every slice and band it drives, not just the hem.
const SLICE_DEG = 20
const BAND_M = 0.15
// A hem point follows its own control by `own` and the neighbouring control by `shared`.
interface HemPoint {
  hem: THREE.Vector3
  neighbor: number
  own: number
  shared: number
}
const baseSkeletons = new WeakMap<THREE.SkinnedMesh, THREE.Skeleton>()
const geometries = new WeakMap<
  THREE.BufferGeometry,
  {
    geometry: THREE.BufferGeometry
    users: number
    hems: HemPoint[][]
  }
>()
const hinges = new WeakMap<THREE.Skeleton, Hinge[]>()

export function robeBaseSkeleton(mesh: THREE.SkinnedMesh) {
  return baseSkeletons.get(mesh) ?? mesh.skeleton
}

function bindSkeleton(mesh: THREE.SkinnedMesh, skeleton: THREE.Skeleton) {
  mesh.bind(skeleton, mesh.bindMatrix.clone())
  // Rebuild main and shadow passes for the new bone-buffer size.
  mesh.dispose()
}

function drivenVertices(
  positions: THREE.BufferAttribute | THREE.InterleavedBufferAttribute,
  config: RobePhysics
) {
  if (config.vertices) return config.vertices
  const fixed = new Set(config.fixed_vertices)
  const below = config.driven_below_m ?? config.waist_height_m
  const vertices: number[] = []
  for (let i = 0; i < positions.count; i++)
    if (!fixed.has(i) && positions.getY(i) < below) vertices.push(i)
  return vertices
}

// Front and back of the lap, knee and hem, in pairs. The ankle can swing behind a raised knee.
function weightLongSkirt(
  geometry: THREE.BufferGeometry,
  config: RobePhysics,
  hips: number,
  first: number
) {
  const positions = geometry.getAttribute('position')
  const joints = geometry.getAttribute('skinIndex')
  const weights = geometry.getAttribute('skinWeight')
  const levels = [
    config.driven_below_m ?? config.waist_height_m,
    0.81,
    0.58,
    config.hem_height_m,
  ]
  for (const i of drivenVertices(positions, config)) {
    const y = positions.getY(i)
    const band = y > levels[1] ? 0 : y > levels[2] ? 1 : 2
    const below = THREE.MathUtils.clamp(
      (levels[band] - y) / (levels[band] - levels[band + 1]),
      0,
      1
    )
    const front = THREE.MathUtils.smoothstep(
      positions.getZ(i) - config.center_z_m,
      -0.18,
      0.16
    )
    const bone = first + band * 2
    joints.setXYZW(
      i,
      band ? bone - 2 : hips,
      band ? bone - 1 : hips,
      bone,
      bone + 1
    )
    weights.setXYZW(
      i,
      (1 - below) * front,
      (1 - below) * (1 - front),
      below * front,
      below * (1 - front)
    )
  }
}

function longSkirtMotion(
  base: THREE.Skeleton,
  hips: number,
  toHip: THREE.Matrix4,
  bones: THREE.Bone[]
) {
  const hip = base.bones[hips]
  const toRest = toHip.clone().invert()
  const local = new THREE.Matrix4()
  const points = ['LeftLeg', 'RightLeg', 'LeftFoot', 'RightFoot'].map(
    (name) => {
      const bone = base.bones.find((b) => b.name === name)
      if (!bone) throw new Error('Missing long skirt bone ' + name)
      return { bone, point: new THREE.Vector3() }
    }
  )
  const [left, right, leftFoot, rightFoot] = points.map((entry) => entry.point)
  const origin = new THREE.Vector3().applyMatrix4(toRest)
  const pivot = bones.map((bone) => bone.position.clone())
  const delta = new THREE.Vector3()
  const axes = new THREE.Matrix3().setFromMatrix4(toHip)
  function move(i: number, up: number, forward: number) {
    bones[i].position
      .copy(pivot[i])
      .add(delta.set(0, up, forward).applyMatrix3(axes))
    bones[i].updateMatrixWorld(true)
  }
  return () => {
    local.copy(hip.matrixWorld).invert().premultiply(toRest)
    for (const { bone, point } of points)
      point
        .setFromMatrixPosition(bone.matrixWorld)
        .applyMatrix4(local)
        .sub(origin)
    const sit = THREE.MathUtils.smoothstep(
      Math.min(left.z, right.z),
      0.12,
      0.36
    )
    const knee = Math.max(0, Math.max(left.z, right.z) - 0.045)
    const back = Math.min(0, Math.min(left.z, right.z) + 0.09)
    const toe = Math.max(knee * 0.72, Math.max(leftFoot.z, rightFoot.z) - 0.035)
    const heel = Math.min(0, Math.min(leftFoot.z, rightFoot.z) + 0.105)
    const rise = Math.max(0, Math.max(left.y, right.y) + 0.43)
    const kick =
      THREE.MathUtils.smoothstep(
        Math.max(leftFoot.y, rightFoot.y),
        -0.74,
        -0.22
      ) * THREE.MathUtils.smoothstep(-heel, 0.03, 0.18)
    const trail = heel - kick * 0.14
    const mix = THREE.MathUtils.lerp
    move(0, mix(rise * 0.42, 0.14, sit), knee * 0.59)
    move(1, sit * 0.045 + kick * 0.255, back * 0.55 + trail * kick * 0.78)
    move(2, mix(rise * 0.55, 0.34, sit), knee)
    move(
      3,
      mix(kick * 0.33, 0.22, sit),
      mix(Math.min(back, trail * (0.34 + 0.61 * kick)), 0.33, sit)
    )
    move(4, mix(toe * 0.31, 0.3, sit), mix(toe, 0.34, sit))
    move(
      5,
      mix(kick * 0.29 - heel * 0.17, 0.25, sit),
      mix(heel - kick * 0.055, 0.5, sit)
    )
  }
}

function sharedGeometry(
  original: THREE.BufferGeometry,
  config: RobePhysics,
  hips: number,
  boneCount: number
) {
  let shared = geometries.get(original)
  if (shared) {
    shared.users++
    return shared
  }
  const geometry = original.clone()
  if (config.longSkirt) {
    weightLongSkirt(geometry, config, hips, boneCount)
    geometry.computeBoundingSphere()
    shared = { geometry, users: 1, hems: [] }
    geometries.set(original, shared)
    return shared
  }
  const positions = geometry.getAttribute('position')
  const joints = geometry.getAttribute('skinIndex') as THREE.BufferAttribute
  const weights = geometry.getAttribute('skinWeight') as THREE.BufferAttribute
  const slices = CONTROLS.map(
    () => new Map<number, HemPoint & { tilt: number }>()
  )
  const frames = CONTROLS.map((_, i) => controlFrame(config, i))
  const blendWidth = config.blend_m ?? 0.06
  const anchors = (config.fixed_vertices ?? []).map((i) =>
    new THREE.Vector3().fromBufferAttribute(positions, i)
  )
  const point = new THREE.Vector3()
  for (const i of drivenVertices(positions, config)) {
    const x = positions.getX(i)
    const theta = THREE.MathUtils.clamp(
      Math.atan2(Math.abs(x), positions.getZ(i) - config.center_z_m),
      THREE.MathUtils.degToRad(config.columns_deg?.[0] ?? 0),
      THREE.MathUtils.degToRad(config.columns_deg?.[1] ?? 180)
    )
    const across = (theta / Math.PI) * (COLUMNS - 1)
    const column = Math.min(Math.floor(across), COLUMNS - 2)
    const blend = across - column
    point.fromBufferAttribute(positions, i)
    let nearest = Infinity
    for (const anchor of anchors)
      nearest = Math.min(nearest, anchor.distanceToSquared(point))
    // Fixed belt anchors can sit below driven vertices, so fade in by distance too.
    const near =
      1 - THREE.MathUtils.smoothstep(Math.sqrt(nearest), 0, blendWidth)
    const amount = Math.min(
      THREE.MathUtils.smoothstep(
        (config.driven_below_m ?? config.waist_height_m) - point.y,
        0,
        blendWidth
      ),
      1 - near
    )
    const side = x >= 0 ? 0 : 1
    // Near fixed anchors keep their skin weights so the seam stays closed; elsewhere the hips carry the rest.
    const influences = new Map<number, number>()
    const add = (bone: number, weight: number) =>
      influences.set(bone, (influences.get(bone) ?? 0) + weight)
    for (let k = 0; k < 4; k++)
      add(
        joints.getComponent(i, k),
        weights.getComponent(i, k) * (1 - amount) * near
      )
    add(hips, (1 - amount) * (1 - near))
    add(boneCount + controlIndex(side, column), amount * (1 - blend))
    add(boneCount + controlIndex(side, column + 1), amount * blend)
    const strongest = [...influences].sort((p, q) => q[1] - p[1]).slice(0, 4)
    const total = strongest.reduce((sum, [, weight]) => sum + weight, 0)
    while (strongest.length < 4) strongest.push([0, 0])
    const [j0, j1, j2, j3] = strongest.map(([bone]) => bone)
    const [w0, w1, w2, w3] = strongest.map(([, weight]) => weight / total)
    joints.setXYZW(i, j0, j1, j2, j3)
    weights.setXYZW(i, w0, w1, w2, w3)
    if (amount < 1) continue
    const leading = blend < 0.5
    const dominant = controlIndex(side, leading ? column : column + 1)
    const neighbor = controlIndex(side, leading ? column + 1 : column)
    const { outward, pivot } = frames[dominant]
    const hem = point.clone().sub(pivot)
    const tilt = Math.atan2(hem.dot(outward), -hem.y)
    const slice =
      side * 1000 +
      Math.floor(THREE.MathUtils.radToDeg(theta) / SLICE_DEG) * 10 +
      Math.floor(hem.length() / BAND_M)
    const inner = slices[dominant].get(slice)
    const share = leading ? blend : 1 - blend
    if (!inner || tilt < inner.tilt)
      slices[dominant].set(slice, {
        hem,
        tilt,
        neighbor,
        own: 1 - share,
        shared: share,
      })
  }
  geometry.computeBoundingSphere()
  const hems = slices.map((slice) =>
    [...slice.values()].map(({ tilt: _, ...point }) => point)
  )
  shared = { geometry, users: 1, hems }
  geometries.set(original, shared)
  return shared
}

// Meshes with the same base skeleton, bind matrix and waist share one set of hem bones.
type Hinge = ReturnType<typeof createHinge>

function createHinge(
  base: THREE.Skeleton,
  bindMatrix: THREE.Matrix4,
  config: RobePhysics,
  key: string
) {
  const hips = base.bones.findIndex((bone) => bone.name === 'Hips')
  const legs = ['Left', 'Right'].map((side) => {
    const upper = base.bones.find((bone) => bone.name === side + 'UpLeg')
    const lower = base.bones.find((bone) => bone.name === side + 'Leg')
    if (!upper || !lower) throw new Error('Missing robe leg bones')
    return {
      upper,
      lower,
      direction: new THREE.Vector3(),
      previous: new THREE.Vector3(),
      activity: 0,
    }
  })
  if (hips < 0) throw new Error('Missing robe hip bone')
  const hip = base.bones[hips]
  const toHip = base.boneInverses[hips].clone().multiply(bindMatrix)
  const down = new THREE.Vector3(0, -1, 0).transformDirection(toHip)
  const controls = CONTROLS.map(({ sides }, i) => {
    const { outward, pivot: rest } = controlFrame(config, i)
    const pivot = rest.clone().applyMatrix4(toHip)
    const restAxis = new THREE.Vector3(0, -1, 0).cross(outward).normalize()
    outward.transformDirection(toHip)
    const bone = new THREE.Bone()
    bone.name = `RobeHem${i}`
    bone.position.copy(pivot)
    hip.add(bone)
    const inverse = new THREE.Matrix4()
      .makeTranslation(pivot.clone().negate())
      .multiply(base.boneInverses[hips])
    return {
      bone,
      inverse,
      outward,
      axis: new THREE.Vector3().crossVectors(down, outward).normalize(),
      sides,
      rest,
      restAxis,
      hems: [] as (HemPoint & { limits: number[] })[],
      reach: 0,
      starts: [] as THREE.Vector3[],
      near: [] as boolean[],
      angle: 0,
      velocity: 0,
    }
  })
  const shields = (config.colliders ?? []).map((collider) => ({
    bone: base.bones.findIndex((bone) => bone.name === collider.bone),
    rest: new THREE.Matrix4()
      .makeScale(...collider.radii)
      .setPosition(...collider.center),
    toUnit: new THREE.Matrix4(),
    linear: new THREE.Matrix3(),
    stretch: 0,
  }))
  if (shields.some((shield) => shield.bone < 0))
    throw new Error('Missing robe collider bone')
  const skin = (target: THREE.Matrix4, index: number) =>
    target
      .multiplyMatrices(base.bones[index].matrixWorld, base.boneInverses[index])
      .multiply(bindMatrix)
  const hipSkin = new THREE.Matrix4()
  const end = new THREE.Vector3()
  const swing = new THREE.Quaternion()
  const rotated = new THREE.Vector3()
  const skeleton = new THREE.Skeleton(
    [...base.bones, ...controls.map((control) => control.bone)],
    [...base.boneInverses, ...controls.map((control) => control.inverse)]
  )
  const inverseHip = new THREE.Matrix4()
  const point = new THREE.Vector3()
  const anchor = new THREE.Vector3()
  const previousAnchor = new THREE.Vector3()
  const lift = config.lift ?? 1
  const maxAngle = config.max_angle ?? MAX_ANGLE
  const follow = config.follow ?? 0
  let accumulator = 0
  let initialized = false

  const drape = config.longSkirt
    ? longSkirtMotion(
        base,
        hips,
        toHip,
        controls.map((c) => c.bone)
      )
    : null
  function refresh() {
    inverseHip.copy(hip.matrixWorld).invert()
    anchor.setFromMatrixPosition(hip.matrixWorld)
    for (const leg of legs) {
      leg.direction
        .setFromMatrixPosition(leg.lower.matrixWorld)
        .sub(point.setFromMatrixPosition(leg.upper.matrixWorld))
        .transformDirection(inverseHip)
    }
    if (!shields.length) return
    skin(hipSkin, hips)
    for (const shield of shields) {
      skin(shield.toUnit, shield.bone)
        .multiply(shield.rest)
        .invert()
        .multiply(hipSkin)
      shield.linear.setFromMatrix4(shield.toUnit)
      let squares = 0
      for (const value of shield.linear.elements) squares += value * value
      shield.stretch = Math.sqrt(squares)
    }
    // A collider farther than the longest hem point can reach is skipped for this tick.
    for (const control of controls)
      for (const [i, shield] of shields.entries()) {
        const start = (control.starts[i] ??= new THREE.Vector3())
          .copy(control.rest)
          .applyMatrix4(shield.toUnit)
        control.near[i] =
          start.length() - shield.stretch * control.reach < Math.sqrt(CLEARANCE)
      }
  }

  const extended = new WeakSet<HemPoint[][]>()
  // Contact already present in the bind pose is accepted so the rest shape stays put.
  function extend(hems: HemPoint[][]) {
    if (drape || extended.has(hems)) return
    extended.add(hems)
    const bind = shields.map((shield) => {
      const toUnit = new THREE.Matrix4()
        .multiplyMatrices(bindMatrix, shield.rest)
        .invert()
        .multiply(bindMatrix)
      return { toUnit, linear: new THREE.Matrix3().setFromMatrix4(toUnit) }
    })
    for (const [i, control] of controls.entries()) {
      const starts = bind.map(({ toUnit }) =>
        control.rest.clone().applyMatrix4(toUnit)
      )
      for (const point of hems[i]) {
        control.reach = Math.max(control.reach, point.hem.length())
        control.hems.push({
          ...point,
          limits: bind.map(({ linear }, s) => {
            end.copy(point.hem).applyMatrix3(linear)
            return Math.min(CLEARANCE, distance(starts[s], end))
          }),
        })
      }
    }
  }

  // Squared distance from the unit sphere's centre to the segment start..start+end.
  function distance(start: THREE.Vector3, end: THREE.Vector3) {
    const t = THREE.MathUtils.clamp(
      -start.dot(end) / Math.max(end.lengthSq(), 1e-12),
      0,
      1
    )
    return point.copy(start).addScaledVector(end, t).lengthSq()
  }

  function clear(
    control: (typeof controls)[number],
    { hem, limits }: (typeof controls)[number]['hems'][number],
    angle: number
  ) {
    rotated
      .copy(hem)
      .applyQuaternion(swing.setFromAxisAngle(control.restAxis, angle))
    for (let i = 0; i < shields.length; i++) {
      if (!control.near[i]) continue
      end.copy(rotated).applyMatrix3(shields[i].linear)
      if (distance(control.starts[i], end) < limits[i]) return false
    }
    return true
  }

  // The highest angle any hem point needs, counting the share its neighbouring control already lifts.
  function contact(
    control: (typeof controls)[number],
    angles: readonly number[] | null
  ) {
    let angle = 0
    for (const point of control.hems) {
      const own = angles ? point.own : 1
      const lean = angles ? point.shared * angles[point.neighbor] : 0
      let low = own * angle + lean
      if (clear(control, point, low)) continue
      let high = low + SWEEP
      while (high < maxAngle && !clear(control, point, high)) {
        low = high
        high += SWEEP
      }
      if (high >= maxAngle && !clear(control, point, maxAngle)) return maxAngle
      high = Math.min(high, maxAngle)
      for (let i = 0; i < 4; i++) {
        const middle = (low + high) / 2
        if (clear(control, point, middle)) high = middle
        else low = middle
      }
      angle = Math.min(maxAngle, Math.max(angle, (high - lean) / own))
    }
    return angle
  }

  function stride(control: (typeof controls)[number]) {
    let angle = 0
    for (const side of control.sides) {
      const leg = legs[side].direction
      const forward = Math.max(0, leg.dot(control.outward))
      if (forward < 0.005) continue
      const margin = 0.12 * THREE.MathUtils.smoothstep(forward, 0, 0.3)
      angle = Math.max(angle, Math.atan2(forward, leg.dot(down)) + margin)
    }
    return angle
  }

  function activity(control: (typeof controls)[number]) {
    let value = 0
    for (const side of control.sides)
      value = Math.max(value, legs[side].activity)
    return value
  }

  function minimum(
    control: (typeof controls)[number],
    angles: readonly number[] | null
  ) {
    const target = shields.length
      ? Math.max(
          contact(control, angles) * lift,
          stride(control) * follow * activity(control)
        )
      : stride(control) * lift
    return THREE.MathUtils.clamp(target, 0, maxAngle)
  }

  // Raising a control only helps the points it shares, so a second pass that only raises settles them.
  function targets() {
    const even = controls.map((control) => minimum(control, null))
    if (even.every((angle) => angle === 0)) return even
    const solved = controls.map((control, i) =>
      Math.max(even[i], minimum(control, even))
    )
    // A lifted front center carries its neighbours partway up.
    const carry = solved[0] * 0.55
    for (const i of FRONT_NEIGHBORS) solved[i] = Math.max(solved[i], carry)
    return solved
  }

  function draw() {
    for (const control of controls) {
      control.bone.quaternion.setFromAxisAngle(control.axis, control.angle)
      control.bone.updateMatrixWorld(true)
    }
  }

  function reset() {
    if (drape) {
      initialized = true
      accumulator = 0
      return drape()
    }
    refresh()
    for (const leg of legs) {
      leg.previous.copy(leg.direction)
      leg.activity = 0
    }
    const values = targets()
    for (const [i, control] of controls.entries()) {
      control.angle = values[i]
      control.velocity = 0
    }
    previousAnchor.copy(anchor)
    accumulator = 0
    initialized = true
    draw()
  }

  function update(visible: boolean, dt: number, requestedStep: number) {
    if (!visible) {
      initialized = false
      return
    }
    if (!initialized || dt > 0.25) {
      reset()
      return
    }
    const step = Math.max(STEP, Math.min(requestedStep, 1 / 15))
    accumulator += Math.max(0, dt)
    if (accumulator + 1e-10 < step) return
    accumulator %= step
    if (drape) return drape()
    refresh()
    if (
      anchor.distanceToSquared(previousAnchor) >
      2.25 * hip.matrixWorld.getMaxScaleOnAxis() ** 2
    ) {
      reset()
      return
    }
    previousAnchor.copy(anchor)
    const settle = 1 - Math.exp(-8 * step)
    for (const leg of legs) {
      const speed = leg.direction.angleTo(leg.previous) / step
      leg.previous.copy(leg.direction)
      leg.activity +=
        (Math.min(1, speed / ACTIVE_SPEED) - leg.activity) * settle
    }
    const values = targets()
    for (const [i, control] of controls.entries()) {
      const target = values[i]
      control.velocity =
        (control.velocity + (target - control.angle) * 65 * step) *
        Math.exp(-12 * step)
      control.angle = THREE.MathUtils.clamp(
        control.angle + control.velocity * step,
        target,
        maxAngle
      )
      if (
        (control.angle === target && control.velocity < 0) ||
        control.angle === maxAngle
      )
        control.velocity = 0
    }
    draw()
  }

  function dispose() {
    for (const control of controls) control.bone.removeFromParent()
    skeleton.dispose()
  }

  return {
    key,
    bindMatrix: bindMatrix.clone(),
    hips,
    skeleton,
    users: new Set<THREE.SkinnedMesh>(),
    lead: null as THREE.SkinnedMesh | null,
    extend,
    update,
    reset,
    dispose,
  }
}

function acquireHinge(mesh: THREE.SkinnedMesh, config: RobePhysics) {
  const base = mesh.skeleton
  const key = [
    config.waist_height_m,
    config.center_z_m,
    ...config.waist_radii_m,
    config.longSkirt,
    config.lift ?? 1,
    config.max_angle ?? MAX_ANGLE,
    config.follow ?? 0,
    JSON.stringify(config.colliders ?? null),
  ].join()
  let list = hinges.get(base)
  if (!list) hinges.set(base, (list = []))
  let hinge = list.find(
    (candidate) =>
      candidate.key === key && candidate.bindMatrix.equals(mesh.bindMatrix)
  )
  if (!hinge) {
    hinge = createHinge(base, mesh.bindMatrix, config, key)
    list.push(hinge)
  }
  hinge.users.add(mesh)
  hinge.lead ??= mesh
  return hinge
}

function releaseHinge(
  base: THREE.Skeleton,
  hinge: Hinge,
  mesh: THREE.SkinnedMesh
) {
  hinge.users.delete(mesh)
  if (hinge.lead === mesh)
    hinge.lead = hinge.users.values().next().value ?? null
  if (hinge.users.size) return
  hinge.dispose()
  const list = hinges.get(base)!
  list.splice(list.indexOf(hinge), 1)
  if (!list.length) hinges.delete(base)
}

export function createRobeRig(
  mesh: THREE.SkinnedMesh,
  config: RobePhysics,
  onDispose?: () => void
) {
  if (
    ['bottom_female_shopkeeper', 'bottom_female_innkeeper'].includes(
      mesh.userData.part_id
    )
  )
    config = { ...config, longSkirt: true }
  const original = mesh.geometry
  const originalSkeleton = mesh.skeleton
  const hinge = acquireHinge(mesh, config)
  const shared = sharedGeometry(
    original,
    config,
    hinge.hips,
    originalSkeleton.bones.length
  )
  const geometry = shared.geometry
  hinge.extend(shared.hems)
  const originalBounds = mesh.boundingSphere
  mesh.boundingSphere = geometry.boundingSphere!.clone()
  mesh.boundingSphere.radius +=
    2 * (config.waist_height_m - config.hem_height_m)
  mesh.geometry = geometry
  bindSkeleton(mesh, hinge.skeleton)
  baseSkeletons.set(mesh, originalSkeleton)
  let active = true

  function reset() {
    if (active) hinge.reset()
  }

  function update(dt: number, _wind: unknown = null, requestedStep = STEP) {
    if (active && hinge.lead === mesh)
      hinge.update(mesh.visible, dt, requestedStep)
  }

  function dispose() {
    if (!active) return
    active = false
    mesh.geometry = original
    bindSkeleton(mesh, originalSkeleton)
    baseSkeletons.delete(mesh)
    mesh.boundingSphere = originalBounds
    releaseHinge(originalSkeleton, hinge, mesh)
    if (--shared.users === 0) {
      geometry.dispose()
      geometries.delete(original)
    }
    mesh.removeEventListener('removed', dispose)
    onDispose?.()
  }
  mesh.addEventListener('removed', dispose)
  return { update, reset, dispose }
}

export type RobeRig = ReturnType<typeof createRobeRig>

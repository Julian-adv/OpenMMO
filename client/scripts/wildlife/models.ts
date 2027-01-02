import { isDeer, isHoofed } from '../../src/lib/types/Monster'
import { crocodileLegs, crocodileRig } from './crocodileMotion'
import { bear, shapeBear } from './bearModel'
import { bearCoat } from './bearCoat'
import * as THREE from 'three'
import { foxLegs, wristFraction } from './foxMotion'
import { joinShoulder, torsoSections } from './shoulder'
import { wolf } from './wolfModel'
import { eyeProjector, type EyeKind } from './eyes'
import { foxUnit, mammalCoat } from './mammalCoat'
import { crocodileSkin } from './crocodileSkin'
import { boar, deer } from './hoofedModel'
import { deerCoat } from './hoofedCoat'
import { boarCoat } from './boarCoat'
import { foreleg, hindleg, toeOffset } from './rabbitHop'

export const species = [
  'rabbit',
  'doe',
  'stag',
  'boar',
  'fox',
  'wolf',
  'bear',
  'crocodile',
] as const
export type Species = (typeof species)[number]

// Cross sections in cm, along +Z (or +Y for limbs and ears).
export type Ring = [
  axis: number,
  center: number,
  width: number,
  depth: number,
  color?: number,
  lowerDepth?: number,
]
type Pivot = [x: number, y: number, z: number]
type JointBinding =
  | number
  | ((axis: number) => [primary: number, secondary: number, weight: number])
const ink = 0x211c1c
const cream = 0xffedd1
const tau = Math.PI * 2

export class Sculpt {
  coatEnd = 0
  readonly flank: number[] = []
  private readonly details: [start: number, end: number, v: number][] = []
  private readonly colorScale: number

  constructor(kind: Species) {
    // Mid-gray maps multiply the linear vertex color by half.
    this.colorScale = kind === 'wolf' || kind === 'boar' ? 1 : 2
  }

  bare(start: number, type: 'wet' | 'horn') {
    this.details.push([start, this.vertexCount, type === 'wet' ? 0.25 : 0.75])
  }

  mapDetails(geometry: THREE.BufferGeometry) {
    for (const [start, end, v] of this.details)
      for (let i = start; i < end; i++)
        geometry.attributes.uv.setXY(i, 0.018, v)
  }

  get vertexCount() {
    return this.positions.length / 3
  }

  pivots: Pivot[] = [[0, 0, 0]]
  parents = [-1]
  readonly positions: number[] = []
  private colors: number[] = []
  private joints: number[] = []
  private weights: number[] = []
  private indices: number[] = []

  joint(x: number, y: number, z: number, parent = 0) {
    this.parents.push(parent)
    return this.pivots.push([x, y, z]) - 1
  }

  loft(
    rings: Ring[],
    coat: number,
    belly: number | ((axis: number, tint: number) => number) = coat,
    joint: JointBinding = 0,
    x: number | number[] = 0,
    upright = false,
    sides = 16,
    blend?: [start: number, end: number]
  ) {
    const underside = new THREE.Color(typeof belly === 'number' ? belly : coat)
    const color = new THREE.Color()
    const vertex = new THREE.Color()
    for (const [row, ring] of rings.entries()) {
      const [axis, center, width, depth, tint, lowerDepth = depth] = ring
      const base = tint ?? coat
      color.setHex(base)
      if (typeof belly === 'function') underside.setHex(belly(axis, base))
      const centerX = typeof x === 'number' ? x : x[row]
      const start = this.positions.length / 3
      const [primary, secondary, influence] =
        typeof joint === 'function'
          ? joint(axis)
          : [joint, 0, blend ? THREE.MathUtils.smoothstep(axis, ...blend) : 1]
      for (let i = 0; i < sides; i++) {
        // Mirrored distance around a cross section, from belly to spine.
        this.flank.push(1 - Math.abs(((i / sides + 0.25) % 1) * 2 - 1))
        const a = (tau * i) / sides
        const u = centerX + width * Math.cos(a)
        const v = Math.sin(a)
        const y = upright ? axis : center + v * (v < 0 ? lowerDepth : depth)
        const z = upright ? center - v * depth : axis
        this.positions.push(u / 100, y / 100, z / 100)
        vertex.copy(color)
        if (belly !== coat)
          vertex.lerp(underside, THREE.MathUtils.smoothstep(-v, 0.28, 0.85))
        vertex.multiplyScalar(
          this.colorScale * (0.94 + 0.09 * Math.sin(u * 9 + y * 7 + z * 5))
        )
        this.colors.push(vertex.r, vertex.g, vertex.b)
        this.joints.push(primary, secondary, 0, 0)
        this.weights.push(influence, 1 - influence, 0, 0)
        if (!row) continue
        const p = start + i
        const q = start + ((i + 1) % sides)
        this.indices.push(p - sides, q - sides, p, p, q - sides, q)
      }
    }
  }

  stitch(patch: Set<number>, rim: number[], steps: number, colorPower = 1) {
    const faces: number[] = []
    for (let i = 0; i < this.indices.length; i += 3) {
      const a = this.indices[i]
      const b = this.indices[i + 1]
      const c = this.indices[i + 2]
      if (!patch.has(a) || !patch.has(b) || !patch.has(c)) faces.push(a, b, c)
    }

    const start = this.vertexCount - rim.length
    let previous = rim.map((_, i) => start + i)
    for (let j = 1; j <= steps; j++) {
      const t = j / steps
      const tint = t ** colorPower
      const next =
        j === steps
          ? rim
          : rim.map((end, i) => this.bridgeVertex(start + i, end, t, tint))
      for (let i = 0; i < rim.length; i++) {
        const k = (i + 1) % rim.length
        faces.push(
          previous[i],
          previous[k],
          next[i],
          next[i],
          previous[k],
          next[k]
        )
      }
      previous = next
    }
    this.indices = faces
  }

  private bridgeVertex(base: number, end: number, t: number, tint: number) {
    const vertex = this.vertexCount
    for (let axis = 0; axis < 3; axis++) {
      const a = 3 * base + axis
      const b = 3 * end + axis
      this.positions.push(
        THREE.MathUtils.lerp(this.positions[a], this.positions[b], t)
      )
      this.colors.push(
        THREE.MathUtils.lerp(this.colors[a], this.colors[b], tint)
      )
    }
    this.flank.push(this.flank[base])
    this.joints.push(0, 0, 0, 0)
    this.weights.push(1, 0, 0, 0)
    return vertex
  }

  bindVertex(i: number, first: number, second: number, weight: number) {
    this.joints[i * 4] = first
    this.joints[i * 4 + 1] = second
    this.weights[i * 4] = weight
    this.weights[i * 4 + 1] = 1 - weight
  }

  oval(
    joint: JointBinding,
    color: number,
    x: number,
    y: number,
    z: number,
    w: number,
    h: number,
    d: number,
    sides = 10,
    rows = 7
  ) {
    const rings: Ring[] = []
    for (let i = 0; i <= rows; i++) {
      const angle = (Math.PI * i) / rows
      rings.push([
        z - d * Math.cos(angle),
        y,
        w * Math.sin(angle),
        h * Math.sin(angle),
      ])
    }
    this.loft(rings, color, color, joint, x, false, sides)
  }

  eyes(kind: EyeKind, joint: number) {
    const start = this.vertexCount
    const { rings, project } = eyeProjector(
      kind,
      this.positions,
      this.indices.filter((i) => i < this.coatEnd),
      this.colors
    )
    for (const side of [-1, 1]) {
      const offset = this.positions.length
      this.loft(rings, ink, ink, joint, 0, false, 24)
      for (let i = offset; i < this.positions.length; i += 3) project(i, side)
    }
    this.bare(start, 'wet')
  }

  finish() {
    const geometry = new THREE.BufferGeometry()
    geometry.setAttribute(
      'position',
      new THREE.Float32BufferAttribute(this.positions, 3)
    )
    geometry.setAttribute(
      'color',
      new THREE.Float32BufferAttribute(this.colors, 3)
    )
    geometry.setAttribute(
      'skinIndex',
      new THREE.Uint16BufferAttribute(this.joints, 4)
    )
    geometry.setAttribute(
      'skinWeight',
      new THREE.Float32BufferAttribute(this.weights, 4)
    )
    geometry.setAttribute(
      'uv',
      new THREE.Float32BufferAttribute(this.vertexCount * 2, 2)
    )
    geometry.setIndex(this.indices)
    return {
      geometry,
      pivots: this.pivots,
      parents: this.parents,
    }
  }
}

function rabbit(m: Sculpt) {
  const fur = 0xad8766
  m.joint(0, 23, 10)
  m.joint(0, 16, -19)
  for (const leg of [foreleg, hindleg]) {
    m.joint(0, leg.y, leg.z)
    m.joint(0, leg.kneeY, leg.kneeZ)
    m.joint(0, leg.footY, leg.footZ)
  }
  const toeZ = hindleg.footZ + toeOffset
  const toes = m.joint(0, hindleg.footY, toeZ)
  m.loft(
    [
      [-22, 16, 0, 0],
      [-20, 16, 6, 7],
      [-16, 17, 10, 11],
      [-10, 17, 11, 13],
      [-3, 16, 10, 12],
      [5, 16, 8, 11],
      [10, 19, 7, 11],
      [13, 24, 7, 10],
      [16, 27, 8, 9],
      [20, 27, 8, 8],
      [24, 26, 6, 6],
      [27, 25, 4, 3],
      [29, 25, 0, 0],
    ],
    fur,
    cream,
    1,
    0,
    false,
    24,
    [8, 16]
  )
  m.coatEnd = m.vertexCount
  m.eyes('rabbit', m.joint(0, 4.7, 12.5, 1))
  m.oval(2, cream, 0, 17, -23, 4, 4.5, 4)
  for (const s of [-1, 1]) {
    m.loft(
      [
        [31, 17, 2, 1],
        [36, 15, 2.7, 1.7],
        [43, 12, 3, 1.5],
        [49, 10, 2, 1.2],
        [51, 10, 0, 0, ink],
      ],
      0x876246,
      0xe89c91,
      m.joint(s * 4, 8, 7, 1),
      s * 4,
      true
    )
    m.oval(1, cream, s * 2, 23.8, 26, 2.8, 2.6, 3)
    m.loft(
      [
        [7, 3, 0, 0],
        [8, 3, 2, 2],
        [10, 3, 2.9, 3.8],
        [13, 6, 3.4, 5],
        [16, 9, 3.6, 4],
        [19, 9, 2.5, 3],
        [20, 9, 0, 0],
      ],
      fur,
      fur,
      foreleg.index,
      s * 5,
      true
    )
    m.loft(
      [
        [1, 10, 0, 0],
        [2, 10, 2, 2],
        [5, 8, 2.1, 2.8],
        [10, 3, 2.5, 2.8],
        [11, 3, 2, 2],
        [12, 3, 0, 0],
      ],
      fur,
      fur,
      foreleg.index + 1,
      s * 5,
      true
    )
    m.oval(foreleg.index + 2, cream, s * 5, 2, 12, 2.7, 2, 4.4)
    m.loft(
      [
        [5, -4, 0, 0],
        [7, -5, 4, 6],
        [10, -7, 5.5, 8],
        [14, -10, 6, 9],
        [18, -11, 5.6, 8],
        [22, -11, 4, 5],
        [24, -11, 0, 0],
      ],
      fur,
      fur,
      hindleg.index,
      s * 7.5,
      true
    )
    m.loft(
      [
        [1, -12, 0, 0],
        [2.4, -12, 2.6, 2.5],
        [5, -9, 3, 4.7],
        [10, -4, 3, 3.8],
        [12, -4, 0, 0],
      ],
      fur,
      fur,
      hindleg.index + 1,
      s * 7.5,
      true
    )
    m.oval(
      (z) => [
        toes,
        hindleg.index + 2,
        THREE.MathUtils.smoothstep(z, hindleg.footZ, toeZ),
      ],
      cream,
      s * 7.5,
      2.4,
      -6,
      3.6,
      2.4,
      9
    )
  }
  const nose = m.vertexCount
  m.oval(1, 0x643737, 0, 25.4, 29, 1.45, 1, 0.9)
  m.bare(nose, 'wet')
}

function fox(m: Sculpt) {
  const fur = 0xc9501b
  const back = 0xb74113
  const muzzle = 0xe27a32
  const { smoothstep } = THREE.MathUtils
  const unit = foxUnit
  const bulk = 0.91
  const headY = 84
  const headZ = 56
  const at = (x: number, y: number, z: number): Pivot => [
    x * unit,
    y * unit,
    z * unit,
  ]
  const neck = m.joint(...at(0, headY - 11, 39))
  const tail = m.joint(...at(0, 60, -42))
  for (const limb of foxLegs) {
    const thigh = m.joint(limb.x, limb.y, limb.z)
    const knee = m.joint(0, limb.kneeY - limb.y, limb.kneeZ - limb.z, thigh)
    m.joint(0, limb.footY - limb.kneeY, limb.footZ - limb.kneeZ, knee)
  }
  const trunk = m.joint(...at(0, 57, 0))
  const tip = m.joint(...at(0, -28, -30), tail)
  const backJoint = m.joint(0, 0, 0, trunk)
  const body: Ring[] = [
    [-111, 23, 0, 0, cream],
    [-107, 21.3, 3, 3, cream],
    [-101, 19.6, 6.3, 6, cream],
    [-94, 19, 9, 8.6, cream],
    [-87, 20.5, 10.4, 10.2],
    [-81, 23.6, 11.1, 11.8],
    [-75, 29, 11.4, 13.7],
    [-69, 35.7, 11.1, 14.6],
    [-63, 43, 10.2, 14.1],
    [-58, 49.4, 9.3, 12.6],
    [-54, 54.8, 8.7, 11.1],
    [-50, 58.8, 9.1, 10.6],
    [-46, 59.1, 11.2, 13.1],
    [-40, 57.6, 14, 17],
    [-31, 58, 15, 19],
    [-21, 58, 14, 17, back],
    [-10, 57, 13, 16, back],
    [3, 55, 15, 20, back],
    [10, 56, 16, 20, back],
    [17, 57, 17, 20, back],
    [28, 59, 18, 22],
    [36, 62, 16, 22],
    [39, 63, 15, 21],
    [42, headY - 12, 14, 19],
    [47, headY - 6, 12, 16],
    [headZ, headY, 12, 13],
    [headZ + 6, headY - 1, 12, 12],
    [headZ + 11, headY - 3, 10, 10],
    [headZ + 14, headY - 5, 7, 7, muzzle],
    [headZ + 20, headY - 6, 6, 6, muzzle],
    [headZ + 25, headY - 6, 5, 5, muzzle],
    [headZ + 27, headY - 6, 0, 0, muzzle],
  ]
  m.loft(
    body.map(([z, y, w, h, c]) => [
      z * unit,
      y * unit,
      w * unit * bulk,
      h * unit,
      c,
    ]),
    fur,
    (z, tint) => {
      if (z <= -50 * unit) return tint
      return z <= -46 * unit ? 0xe29455 : cream
    },
    (axis) => {
      const z = axis / unit
      if (z < -61) return [tail, tip, smoothstep(z, -85, -61)]
      if (z < -39) return [trunk, tail, smoothstep(z, -61, -39)]
      if (z < 33) {
        const arch = smoothstep(z, -39, -9) * (1 - smoothstep(z, -9, 17))
        return [backJoint, trunk, arch]
      }
      return [neck, trunk, smoothstep(z, 33, 53)]
    },
    0,
    false,
    torsoSections.fox
  )
  m.coatEnd = m.vertexCount
  m.eyes('fox', m.joint(...at(0, 11, 28), neck))
  const nose = m.vertexCount
  m.oval(
    neck,
    ink,
    ...at(0, headY - 3, headZ + 25),
    4.9 * unit * bulk,
    3.5 * unit,
    3.3 * unit
  )
  m.bare(nose, 'wet')
  const pinna: [
    y: number,
    x: number,
    z: number,
    width: number,
    depth: number,
    color?: number,
  ][] = [
    [86, 5.5, 54, 3.6, 3, fur],
    [90, 6.5, 54, 6.4, 4.9, fur],
    [93, 7.5, 53.8, 7.7, 5.1, 0xa64420],
    [96, 8.3, 53.5, 7.5, 4.6, 0x642d1b],
    [100, 9.3, 53, 6.4, 3.7, 0x342123],
    [104, 10, 52.4, 4.6, 2.8],
    [107, 10.5, 51.8, 2.8, 1.9],
    [109, 10.8, 51.4, 1.4, 1],
    [110, 11, 51.2, 0, 0],
  ]
  const earRings: Ring[] = pinna.map(([y, , , w, d, c]) => [
    y * unit,
    0,
    w * unit,
    d * unit,
    c,
  ])
  const scale = unit / 100
  const sides = 24
  for (const side of [-1, 1]) {
    const ear = m.joint(...at(side * 7.5, 20, 15), neck)
    const start = m.vertexCount
    m.loft(
      earRings,
      ink,
      (y) => {
        if (y <= 93 * unit) return fur
        return y > 107 * unit ? ink : 0xf6c196
      },
      (y) => [ear, neck, smoothstep(y / unit, 90, 99)],
      0,
      true,
      sides
    )
    for (let i = start; i < m.vertexCount; i++) {
      const row = Math.floor((i - start) / sides)
      const [y, x, z, , d] = pinna[row]
      const cup = (1 - smoothstep(m.flank[i], 0, 0.36)) * smoothstep(y, 92, 99)
      const across = m.positions[3 * i]
      const depth = m.positions[3 * i + 2] - 1.35 * d * scale * cup
      m.positions[3 * i] = side * x * scale + 0.8 * across + side * 0.6 * depth
      m.positions[3 * i + 2] = z * scale + 0.8 * depth - side * 0.6 * across
    }
  }
  const shoulderRow = body.findIndex(([z]) => z === 28)
  for (let row = -2; row <= 2; row++) {
    const i = (shoulderRow + row + 0.75) * torsoSections.fox
    m.positions[3 * i + 1] += (5 - row * row) * scale
  }
  for (const limb of foxLegs) {
    const { index, x, z: restZ, kneeZ, front } = limb
    const z = restZ / unit
    const ankle = front
      ? m.joint(
          0,
          (limb.footY - limb.kneeY) * wristFraction,
          (limb.footZ - kneeZ) * wristFraction,
          index + 1
        )
      : m.joint(0, 0, 0, index + 1)
    const rings: Ring[] = [
      [0, z + 3, 0, 0, ink],
      [1, z + 3, 5, 8, ink],
      [5, z + 3, 5.5, 8, ink],
      [9, z, 4, 5, ink],
    ]
    if (front)
      rings.push(
        [14, z - 1, 3.5, 4, ink],
        [16, z - 1.1, 3.5, 4, ink],
        [19, z - 1, 3.5, 4, ink],
        [21, z - 1.5, 4, 5, ink],
        [24, z - 2, 4.2, 5.2]
      )
    else
      rings.push(
        [19, z - 6, 3.5, 4, ink],
        [24, z - 7, 4, 5, ink],
        [34, kneeZ / unit, 5, 7],
        [44, z + 3, 7, 11],
        [54, z, 7, 12],
        [63, z, 4, 7],
        [67, z, 0, 0]
      )
    m.loft(
      rings.map(([y, p, w, d, c]) => [
        y * unit,
        p * unit,
        w * unit * bulk,
        d * unit * bulk,
        c,
      ]),
      fur,
      fur,
      (height) => {
        const y = height / unit
        if (front) {
          if (y < 10) return [ankle, index + 2, smoothstep(y, 4, 9)]
          if (y <= 21) return [index + 1, ankle, smoothstep(y, 7, 25)]
        } else {
          if (y < 19) return [index + 1, index + 2, smoothstep(y, 4, 13)]
          if (y <= 24) return [ankle, index + 1, 1]
        }
        if (y > 44) return [trunk, index, smoothstep(y, 44, 64)]
        return [index, index + 1, smoothstep(y, 24, 44)]
      },
      x,
      true
    )
    if (front) {
      const shoulder = m.joint(x, limb.kneeY - 57 * unit, kneeZ, trunk)
      joinShoulder(m, limb, trunk, shoulder, shoulderRow, 'fox')
    }
  }
}

function crocodileMouth(m: Sculpt, jaw: number) {
  const chin = 0x687047
  const gum = 0x7c3934
  m.loft(
    [
      [86, 21, 0, 0],
      [94, 21, 14.5, 1, chin, 7],
      [107, 20, 11.4, 0.8, chin, 5],
      [130, 20, 8.3, 0.8, chin, 5],
      [138, 20, 8.2, 0.8, chin, 4.8],
      [143, 20, 5, 0.6, chin, 3.5],
      [145, 20, 0, 0],
    ],
    chin,
    0xc3b673,
    jaw
  )
  const mouth = m.vertexCount
  for (const upper of [true, false]) {
    const joint = upper ? 1 : jaw
    const y = upper ? 19.9 : 20.7
    const offsets = upper
      ? [12.6, 11.7, 11, 10.3, 9.6, 8.8, 8.4, 7.8]
      : [10.7, 9.9, 9, 8.2, 7.4, 6.6, 6.3, 4.1]
    m.loft(
      [
        [94, y + 1, 0, 0],
        [100, y + 0.5, 11.8, 1.1, 0x522724],
        [108, y, 10.1, 1.1],
        [130, y, 7.6, 1, 0xb16658],
        [139, y, 7, 0.9, 0xb16658],
        [144, y, 0, 0],
      ],
      gum,
      gum,
      joint
    )
    for (const side of [-1, 1]) {
      for (const [i, x] of offsets.entries()) {
        const z = 101 + i * 5.5 + (upper ? 0 : 2.75)
        const length = (i === 1 || i === 6 ? 4.6 : 3) * (upper ? 1 : 0.78)
        const tooth: Ring[] = [
          [y + (upper ? 1.3 : -1.3), z, 0.65, 0.8],
          [y, z, 1.1, 1.1],
          [y + (upper ? -length : length), z - 0.7, 0, 0],
        ]
        m.loft(
          upper ? tooth.reverse() : tooth,
          cream,
          cream,
          joint,
          side * x,
          true,
          6
        )
      }
    }
  }
  m.bare(mouth, 'wet')
}

function crocodile(m: Sculpt) {
  const hide = 0x58643d
  const ridge = 0x303e25
  const tail: Ring[] = [
    [-205, 4, 0, 0],
    [-186, 5, 3, 4],
    [-155, 8, 6, 7],
    [-128, 11, 9, 10],
    [-100, 17, 12, 14],
    [-75, 23, 17, 17],
    [-53, 24, 23, 19],
  ]
  const { skin, jaw } = crocodileRig(m, tail.map(([z]) => z).reverse())
  m.loft(tail, hide, 0xc3b673, skin, 0, false, 24)
  m.loft(
    [
      [-53, 24, 23, 19],
      [-38, 24, 27, 20],
      [-22, 24, 30, 21],
      [-5, 24, 31, 21],
      [10, 24, 31, 21],
      [25, 24, 30, 20],
      [39, 25, 26, 19],
      [57, 26, 19, 15],
      [72, 27, 17, 14],
      [81, 26, 17.6, 14.4],
      [87, 26, 18, 14],
      [90, 24.5, 17.2, 13.5, hide, 11.5],
      [93, 23, 16, 13, hide, 9],
      [95, 22, 15.5, 13, hide, 5.2],
      [97, 21, 15, 13, hide, 1.4],
      [100, 20.7, 14.1, 11.8, hide, 1.3],
      [107, 20, 12, 9, hide, 1],
      [130, 20, 9, 7, hide, 1],
      [138, 20, 9, 9, hide, 1],
      [144, 20, 6, 7, hide, 0.8],
      [146, 20, 0, 0],
    ],
    hide,
    0xc3b673,
    skin,
    0,
    false,
    24
  )
  m.coatEnd = m.vertexCount
  // Raise the skull itself under each eye.
  const { smoothstep } = THREE.MathUtils
  for (let i = 0; i < m.coatEnd; i++) {
    const z = m.positions[3 * i + 2] * 100
    const brow = smoothstep(z, 74, 87) * (1 - smoothstep(z, 90, 104))
    const rise = 1 - smoothstep(Math.abs(m.flank[i] - 0.735), 0, 0.25)
    m.positions[3 * i + 1] += 0.056 * brow * rise
  }
  m.eyes('crocodile', 1)
  crocodileMouth(m, jaw)
  for (const s of [-1, 1]) {
    const nostrils = m.vertexCount
    m.oval(1, ridge, s * 5, 28, 137, 2.5, 2, 4)
    m.oval(1, ink, s * 5, 29.5, 137, 1.4, 1, 2.4)
    m.bare(nostrils, 'wet')
    for (let i = 0; i < 19; i++) {
      const z = 47 - i * 11
      const taper = Math.max(0, -z - 30)
      const y = 43 - Math.max(0, -z - 54) * 0.29 - Math.max(z - 22, 0) * 0.15
      const size = 1 - taper * 0.005
      m.loft(
        [
          [y - 6, z, 5 * size, 8],
          [y + size, z, 4 * size, 6],
          [y + 6 * size, z - 5, 0, 0],
        ],
        ridge,
        ridge,
        () => skin(z),
        s * (10 - taper * 0.065),
        true,
        8
      )
    }
  }
  for (const { side, z, leg, foot } of crocodileLegs) {
    m.oval(leg, hide, side * 27, 18, z, 14, 9, 11)
    m.loft(
      [
        [1, z - 5, 0, 0],
        [3, z - 5, 4, 6],
        [6, z - 5, 5, 8],
        [9, z - 5, 6, 9],
        [13, z - 5, 6, 9],
        [16, z - 5, 5, 8],
        [19, z - 5, 4, 6],
        [21, z - 5, 0, 0],
      ],
      hide,
      hide,
      (y) => [leg, foot, THREE.MathUtils.smoothstep(y, 5, 17)],
      side * 38,
      true,
      10
    )
    m.oval(foot, ridge, side * 39, 3, z, 6, 3, 13)
  }
}

function blendShoulders(
  geometry: THREE.BufferGeometry,
  kind: 'doe' | 'stag' | 'boar' | 'wolf'
) {
  const wolf = kind === 'wolf'
  const { low, high, center, first } = wolf
    ? { low: 0.34, high: 0.56, center: 0.57, first: 12 }
    : kind === 'boar'
      ? { low: 0.24, high: 0.49, center: 0.53, first: 3 }
      : { low: 0.53, high: 0.78, center: 0.84, first: 3 }
  const { smoothstep } = THREE.MathUtils
  const { position, normal, skinIndex } = geometry.attributes
  const direction = new THREE.Vector3()
  const flank = new THREE.Vector3()
  for (let i = 0; i < position.count; i++) {
    const joint = skinIndex.getX(i)
    const neck = kind === 'stag' && joint === 1
    if (!neck && (joint < first || joint >= first + (wolf ? 6 : 12))) continue
    const y = position.getY(i)
    const weight = neck
      ? 1 - smoothstep(y, 1.03, 1.26)
      : smoothstep(y, low, high)
    if (!weight) continue
    const x = position.getX(i)
    const z = position.getZ(i)
    if (neck) flank.set(x, (y - 0.84) * 0.55, (z - 0.29) * 0.62)
    else flank.set(x, (y - center) * 0.68, z * (wolf ? 0.24 : 0.16))
    flank.normalize()
    direction
      .fromBufferAttribute(normal, i)
      .lerp(flank, weight * 0.85)
      .normalize()
    normal.setXYZ(i, direction.x, direction.y, direction.z)
  }
}

export function sculptAnimal(species: Species) {
  const m = new Sculpt(species)
  if (species === 'rabbit') rabbit(m)
  else if (isDeer(species)) deer(m, species === 'stag')
  else if (species === 'boar') boar(m)
  else if (species === 'wolf') wolf(m)
  else if (species === 'crocodile') crocodile(m)
  else if (species === 'bear') bear(m)
  else fox(m)
  const model = m.finish()
  const { geometry } = model
  if (species === 'bear') shapeBear(geometry, m.coatEnd)
  else geometry.computeVertexNormals()
  if (isHoofed(species) || species === 'wolf') blendShoulders(geometry, species)
  let coat: THREE.MeshStandardMaterialParameters
  if (species === 'boar') coat = boarCoat(geometry, m)
  else if (isDeer(species)) coat = deerCoat(geometry, m.flank)
  else if (species === 'crocodile') coat = crocodileSkin(geometry, m)
  else if (species === 'bear') coat = bearCoat(geometry, m)
  else coat = mammalCoat(geometry, species, m)
  m.mapDetails(geometry)
  return { ...model, coat }
}

import { isDeer, isHoofed } from '../../../types/Monster'
import { crocodileLegs, crocodileRig } from './crocodileMotion'
import { bearSpine, bearLegs, bearLeg, bearUnit } from './bearMotion'
import * as THREE from 'three'
import { wolf } from './wolfModel'
import { mammalCoat } from './mammalCoat'
import { crocodileSkin } from './crocodileSkin'
import { blendShoulders, boar, deer } from './hoofedModel'
import { deerCoat } from './hoofedCoat'
import { boarCoat } from './boarCoat'
import { foreleg, hindleg } from './rabbitHop'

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
  private positions: number[] = []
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
    belly = coat,
    joint: number | ((height: number) => [number, number, number]) = 0,
    x: number | number[] = 0,
    upright = false,
    sides = 16,
    blend?: [start: number, end: number]
  ) {
    const underside = new THREE.Color(belly)
    const color = new THREE.Color()
    const vertex = new THREE.Color()
    for (const [row, ring] of rings.entries()) {
      const [axis, center, width, depth, tint, lowerDepth = depth] = ring
      color.setHex(tint ?? coat)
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

  oval(
    joint: number,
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

  eyes(
    joint: number,
    x: number,
    y: number,
    z: number,
    r: number,
    iris: number
  ) {
    const start = this.vertexCount
    for (const side of [-1, 1]) {
      this.oval(joint, ink, side * x, y, z, r, r, r)
      this.oval(
        joint,
        iris,
        side * (x + r * 0.4),
        y,
        z + r * 0.55,
        r * 0.65,
        r * 0.75,
        r * 0.55
      )
      this.oval(
        joint,
        ink,
        side * (x + r * 0.52),
        y,
        z + r * 0.77,
        r * 0.45,
        r * 0.55,
        r * 0.4
      )
      this.oval(
        joint,
        cream,
        side * (x + r * 0.66),
        y + r * 0.34,
        z + r,
        r * 0.18,
        r * 0.18,
        r * 0.18,
        6
      )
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
    geometry.computeVertexNormals()
    geometry.computeBoundingSphere()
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
      1,
      s * 4,
      true
    )
    m.oval(1, cream, s * 2, 23.8, 26, 2.8, 2.6, 3)
    const eye = m.vertexCount
    m.oval(1, 0x512f1c, s * 4.7, 27.6, 22.1, 2.25, 2.35, 2.25, 16, 12)
    m.oval(1, ink, s * 5.35, 27.8, 22.6, 1.55, 1.6, 1.55, 16, 12)
    m.oval(1, cream, s * 6.4, 28.62, 23.45, 0.2, 0.2, 0.2, 6)
    m.bare(eye, 'wet')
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
    m.oval(hindleg.index + 2, cream, s * 7.5, 2.4, -6, 3.6, 2.4, 9)
  }
  const nose = m.vertexCount
  m.oval(1, 0x643737, 0, 25.4, 29, 1.45, 1, 0.9)
  m.bare(nose, 'wet')
}

function bearClaws(m: Sculpt, limb: (typeof bearLegs)[number]) {
  const start = m.vertexCount
  const horn = 0xbba286
  for (let i = -2; i <= 2; i++) {
    const z = limb.footZ + 21 - i * i * 1.1
    m.loft(
      [
        [z - 2, 5, 1.5, 1.6],
        [z + 2, 4.9, 1.3, 1.4],
        [z + 5.5, 3.7, 0.8, 0.9],
        [z + 7, 2.3, 0, 0],
      ],
      horn,
      horn,
      limb.index + 2,
      limb.x + i * 4,
      false,
      6
    )
  }
  m.bare(start, 'horn')
}

function mammal(m: Sculpt, species: 'fox' | 'bear') {
  const bear = species === 'bear'
  const fur = bear ? 0x69432b : 0xc9501b
  const back = bear ? fur : 0xb74113
  const darkFur = bear ? 0x422b20 : ink
  const belly = bear ? 0x432b20 : cream
  const muzzle = bear ? 0xb28555 : 0xe27a32
  const unit = bear ? bearUnit : 0.61
  const bulk = bear ? 1.42 : 0.91
  const headY = bear ? 73 : 84
  const headZ = bear ? 60 : 56
  const at = (x: number, y: number, z: number): Pivot => [
    x * unit,
    y * unit,
    z * unit,
  ]
  const neck = m.joint(...at(0, headY - 11, 39))
  const tail = m.joint(...at(0, 60, -42))
  const body: Ring[] = [
    [-51, 57, 0, 0],
    [-47, 57, 9, 12],
    [-40, 57, 14, 17],
    [-31, 58, 15, 19],
    [-21, 58, 14, bear ? 19 : 17, back],
    [-10, 57, 13, bear ? 20 : 16, back],
    [3, 55, 15, bear ? 23 : 20, back],
    [17, 55, 17, 23, back],
    [28, 56, 18, 26],
    [36, 59, 16, 24],
    [42, headY - 12, 14, bear ? 21 : 19],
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
      h * unit * (bear ? 1.21 : 1),
      c,
    ]),
    fur,
    belly,
    bear ? bearSpine(m) : neck,
    0,
    false,
    24,
    [33 * unit, 53 * unit]
  )
  m.coatEnd = m.vertexCount
  m.oval(
    neck,
    ink,
    ...at(0, headY - 3, headZ + 25),
    4.9 * unit * bulk,
    3.5 * unit,
    3.3 * unit
  )
  m.bare(m.coatEnd, 'wet')
  for (const s of [-1, 1]) {
    if (bear) {
      m.oval(neck, darkFur, ...at(s * 12, headY + 12, headZ - 2), 8, 9, 5)
      m.oval(neck, ink, ...at(s * 12, headY + 12, headZ), 5, 6, 3)
    } else {
      const tip = 116 * unit
      m.loft(
        [
          [(headY + 6) * unit, (headZ - 2) * unit, 5 * unit, 4 * unit],
          [(headY + 12) * unit, (headZ - 2) * unit, 6 * unit, 3 * unit],
          [tip - 5 * unit, (headZ - 4) * unit, 3 * unit, 2 * unit, ink],
          [tip, (headZ - 5) * unit, 0, 0, ink],
        ],
        ink,
        0xc58e7a,
        neck,
        s * 7.5 * unit,
        true
      )
    }
    m.oval(
      neck,
      bear ? fur : muzzle,
      ...at(s * 8.5 * bulk, headY + 4, headZ + 10),
      3.1 * unit,
      1.5 * unit,
      2.3 * unit
    )
  }
  if (bear) m.oval(tail, fur, 0, 90, -76, 10, 9, 9)
  else {
    const plume: Ring[] = [
      [-111, 23, 0, 0],
      [-103, 20, 5, 5],
      [-93, 19, 8, 8],
      [-82, 23, 10, 11],
      [-72, 32, 10, 14],
      [-63, 43, 9, 14],
      [-55, 54, 8, 11],
      [-43, 62, 6, 6],
      [-38, 62, 0, 0],
    ]
    m.loft(
      plume.map(([z, y, w, h]) => [
        z * unit,
        y * unit,
        w * unit,
        h * unit,
        z <= -93 ? cream : fur,
      ]),
      fur,
      fur,
      tail
    )
  }
  for (const front of [true, false])
    for (const s of [-1, 1]) {
      const x = s * 10 * bulk * unit
      const z = front ? 26 : -32
      if (bear && front) bearClaws(m, bearLegs[s > 0 ? 1 : 0])
      const leg = bear
        ? bearLeg(m, bearLegs[(front ? 0 : 2) + (s > 0 ? 1 : 0)])
        : m.joint(x, 51 * unit, z * unit)
      const rings: Ring[] = [
        [0, z + 3, 0, 0, darkFur],
        [1, z + 3, 5, 8, darkFur],
        [5, z + 3, 5.5, 8, darkFur],
        [9, z, bear ? 5 : 4, bear ? 6 : 5, darkFur],
        [
          19,
          z - (front ? 1 : bear ? 2 : 6),
          bear ? 6 : 3.5,
          bear ? 7 : 4,
          darkFur,
        ],
        [
          24,
          z - (front ? 2 : bear ? 2 : 7),
          bear ? 6 : 4,
          bear ? 8 : 5,
          darkFur,
        ],
        [34, z + (front ? -3 : bear ? 2 : 5), bear ? 7 : 5, bear ? 10 : 7],
        [44, z + (front ? 0 : 3), 7, 11],
        [54, z, 7, 12],
        [63, z, 4, 7],
        [67, z, 0, 0],
      ]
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
        leg,
        x,
        true
      )
    }
  const [, neckY, neckZ] = m.pivots[neck]
  const [x, y, z] = at(9.4 * bulk, headY, headZ + 11)
  const eyes = bear ? m.joint(0, y - neckY, z - neckZ, neck) : neck
  m.eyes(eyes, x, y, z, 2.35 * unit, bear ? 0x71391c : 0xeab344)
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
      [87, 26, 18, 14],
      [93, 23, 16, 13, hide, 9],
      [97, 21, 15, 13, hide, 1.4],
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
  crocodileMouth(m, jaw)
  for (const s of [-1, 1]) {
    m.oval(1, hide, s * 11, 34, 88, 6.2, 5.6, 10, 12, 10)
    const eyes = m.vertexCount
    m.oval(1, ink, s * 14, 35.6, 92, 2.85, 2.35, 3.5, 10, 8)
    m.oval(1, 0xe6a332, s * 14.76, 35.96, 92.87, 2.05, 1.8, 2.35, 10, 8)
    m.oval(1, ink, s * 15.66, 36.2, 93.94, 1.1, 1.58, 0.84, 8, 6)
    m.oval(1, cream, s * 16.58, 36.99, 93.84, 0.21, 0.21, 0.21, 6, 4)
    m.oval(1, ridge, s * 5, 28, 137, 2.5, 2, 4)
    m.oval(1, ink, s * 5, 29.5, 137, 1.4, 1, 2.4)
    m.bare(eyes, 'wet')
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

export function sculptAnimal(species: Species) {
  const m = new Sculpt(species)
  if (species === 'rabbit') rabbit(m)
  else if (isDeer(species)) deer(m, species === 'stag')
  else if (species === 'boar') boar(m)
  else if (species === 'wolf') wolf(m)
  else if (species === 'crocodile') crocodile(m)
  else mammal(m, species)
  const model = m.finish()
  const { geometry } = model
  if (isHoofed(species)) blendShoulders(geometry, species)
  let coat: THREE.MeshStandardMaterialParameters
  if (species === 'boar') coat = boarCoat(geometry, m)
  else if (isDeer(species)) coat = deerCoat(geometry, m.flank)
  else if (species === 'crocodile') coat = crocodileSkin(geometry, m)
  else coat = mammalCoat(geometry, species, m)
  m.mapDetails(geometry)
  return { ...model, coat }
}

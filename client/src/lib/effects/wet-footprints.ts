import * as THREE from 'three'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import { attribute, float, mix, texture, vec3 } from 'three/tsl'
import { snowMask } from '../shaders/snow-cover-nodes'

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type N = any

const FOOTPRINT_OPACITY_ATTR = 'aFootprintOpacity'
const FOOTPRINT_SNOW_ATTR = 'aFootprintSnow'

const MAX_FOOTPRINTS = 1024
const PRINT_LENGTH_M = 0.34
const PRINT_WIDTH_M = 0.16
export const STRIDE_M = 0.75
const FOOT_OFFSET_M = 0.11
const PRINT_LIFETIME_S = 30
const SNOW_PRINT_LIFETIME_S = 120
const PRINT_HOLD = 0.5
const GROUND_LIFT_M = 0.03

interface Footprint {
  age: number
  life: number
  strength: number
  minFloor: number
  maxFloor: number
}

export function resolveFootprintFloorRange(
  floorLevel: number,
  stairSpan: [number, number] | null,
  roomFloor: number | null
): [number, number] {
  if (stairSpan) {
    return [stairSpan[0], stairSpan[1] === 0 ? Infinity : stairSpan[1]]
  }
  if (floorLevel < 0) return [floorLevel, floorLevel]
  return [roomFloor ?? floorLevel, Infinity]
}

let sharedPrintTexture: THREE.Texture | null = null

function printTexture(): THREE.Texture {
  if (sharedPrintTexture) return sharedPrintTexture
  const w = 64
  const h = 128
  const canvas = document.createElement('canvas')
  canvas.width = w
  canvas.height = h
  const ctx = canvas.getContext('2d')!

  ctx.fillStyle = 'rgba(255, 255, 255, 1)'
  const blob = (cx: number, cy: number, rx: number, ry: number) => {
    ctx.beginPath()
    ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2)
    ctx.fill()
  }
  // +V is forward: sole top, heel bottom.
  blob(w / 2, h * 0.3, w * 0.36, h * 0.19)
  blob(w / 2, h * 0.74, w * 0.27, h * 0.14)

  const tex = new THREE.CanvasTexture(canvas)
  tex.needsUpdate = true
  sharedPrintTexture = tex
  return tex
}

const WET_TINT: [number, number, number] = [0.36, 0.4, 0.44]
const SNOW_TINT: [number, number, number] = [0.62, 0.68, 0.8]

// WebGPU MultiplyBlending requires premultipliedAlpha and manual tint * mask.
let sharedPrintMaterial: MeshBasicNodeMaterial | null = null

function printMaterial(): MeshBasicNodeMaterial {
  if (sharedPrintMaterial) return sharedPrintMaterial
  const mat = new MeshBasicNodeMaterial()
  mat.transparent = true
  mat.depthWrite = false
  mat.blending = THREE.MultiplyBlending
  mat.premultipliedAlpha = true
  mat.polygonOffset = true
  mat.polygonOffsetFactor = -2
  mat.polygonOffsetUnits = -2

  const texNode: N = texture(printTexture())
  const opacity: N = attribute(FOOTPRINT_OPACITY_ATTR, 'float')
  const snowy: N = attribute(FOOTPRINT_SNOW_ATTR, 'float')
  const onSnow: N = mix(float(1), snowMask(float(1)), snowy)
  const mask: N = texNode.a.mul(opacity).mul(onSnow)
  mat.colorNode = mix(vec3(...WET_TINT), vec3(...SNOW_TINT), snowy).mul(mask)
  mat.opacityNode = mask

  sharedPrintMaterial = mat
  return mat
}

export class WetFootprints {
  readonly group = new THREE.Group()
  private pool: Footprint[]
  private mesh: THREE.InstancedMesh
  private opacityAttr: THREE.InstancedBufferAttribute
  private snowAttr: THREE.InstancedBufferAttribute
  private next = 0
  private live = 0
  private readonly forward = new THREE.Vector3()
  private readonly right = new THREE.Vector3()
  private readonly up = new THREE.Vector3(0, 1, 0)
  private readonly position = new THREE.Vector3()
  private readonly matrix = new THREE.Matrix4()
  private readonly zeroMatrix = new THREE.Matrix4().makeScale(0, 0, 0)

  constructor() {
    this.group.name = 'wetFootprints'
    this.pool = Array.from({ length: MAX_FOOTPRINTS }, () => ({
      age: PRINT_LIFETIME_S,
      life: PRINT_LIFETIME_S,
      strength: 0,
      minFloor: 0,
      maxFloor: 0,
    }))

    const geom = new THREE.PlaneGeometry(1, 1)
    this.opacityAttr = new THREE.InstancedBufferAttribute(
      new Float32Array(MAX_FOOTPRINTS),
      1
    )
    geom.setAttribute(FOOTPRINT_OPACITY_ATTR, this.opacityAttr)
    this.snowAttr = new THREE.InstancedBufferAttribute(
      new Float32Array(MAX_FOOTPRINTS),
      1
    )
    geom.setAttribute(FOOTPRINT_SNOW_ATTR, this.snowAttr)

    this.mesh = new THREE.InstancedMesh(geom, printMaterial(), MAX_FOOTPRINTS)
    this.mesh.count = 0
    this.mesh.frustumCulled = false
    this.mesh.castShadow = false
    this.mesh.receiveShadow = false
    this.mesh.renderOrder = 1
    for (let i = 0; i < MAX_FOOTPRINTS; i++) {
      this.mesh.setMatrixAt(i, this.zeroMatrix)
    }
    this.group.add(this.mesh)
  }

  /** `side`: +1 right foot, -1 left foot. */
  emit(
    x: number,
    y: number,
    z: number,
    dirX: number,
    dirZ: number,
    side: number,
    strength: number,
    snow = false,
    minFloor = 0,
    maxFloor = minFloor
  ) {
    const len = Math.hypot(dirX, dirZ)
    if (len < 1e-4) return
    this.forward.set(
      (dirX / len) * PRINT_LENGTH_M,
      0,
      (dirZ / len) * PRINT_LENGTH_M
    )
    this.right.set(-dirZ / len, 0, dirX / len)
    this.position.set(
      x + this.right.x * FOOT_OFFSET_M * side,
      y + GROUND_LIFT_M,
      z + this.right.z * FOOT_OFFSET_M * side
    )
    this.right.multiplyScalar(PRINT_WIDTH_M)

    const slot = this.next
    this.next = (this.next + 1) % MAX_FOOTPRINTS
    const print = this.pool[slot]
    if (print.age >= print.life) this.live++
    this.mesh.count = Math.max(this.mesh.count, slot + 1)
    print.age = 0
    print.life = snow ? SNOW_PRINT_LIFETIME_S : PRINT_LIFETIME_S
    print.strength = strength
    print.minFloor = minFloor
    print.maxFloor = maxFloor
    const snowArr = this.snowAttr.array as Float32Array
    const nextSnow = snow ? 1 : 0
    if (snowArr[slot] !== nextSnow) {
      snowArr[slot] = nextSnow
      this.snowAttr.needsUpdate = true
    }
    this.matrix.makeBasis(this.right, this.forward, this.up)
    this.matrix.setPosition(this.position)
    this.mesh.setMatrixAt(slot, this.matrix)
    this.mesh.instanceMatrix.needsUpdate = true
  }

  update(deltaTime: number, floorLevel = 0) {
    if (this.live === 0) return
    const dt = Math.min(deltaTime, 0.1)
    const opacityArr = this.opacityAttr.array as Float32Array
    const count = this.mesh.count
    let opacityDirty = false
    let matricesDirty = false
    let anyVisible = false

    for (let i = 0; i < count; i++) {
      const print = this.pool[i]
      if (print.age >= print.life) continue
      print.age += dt
      if (print.age >= print.life) {
        if (opacityArr[i] !== 0) {
          opacityArr[i] = 0
          opacityDirty = true
        }
        this.mesh.setMatrixAt(i, this.zeroMatrix)
        matricesDirty = true
        this.live--
        continue
      }
      const visible =
        floorLevel >= print.minFloor && floorLevel <= print.maxFloor
      let nextOpacity = 0
      if (visible) {
        const t = print.age / print.life
        const fade = t < PRINT_HOLD ? 1 : (1 - t) / (1 - PRINT_HOLD)
        nextOpacity = print.strength * fade * fade
        if (nextOpacity > 0) anyVisible = true
      }
      if (opacityArr[i] !== nextOpacity) {
        opacityArr[i] = nextOpacity
        opacityDirty = true
      }
    }

    if (matricesDirty) this.mesh.instanceMatrix.needsUpdate = true
    if (opacityDirty) this.opacityAttr.needsUpdate = true
    if (this.live === 0) {
      this.mesh.count = 0
      this.next = 0
    }
    this.mesh.visible = this.live === 0 || anyVisible
  }

  dispose() {
    this.mesh.geometry.dispose()
    this.group.remove(this.mesh)
  }
}

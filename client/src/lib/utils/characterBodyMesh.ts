import * as THREE from 'three'
import type { WebGPURenderer } from 'three/webgpu'
import {
  mergeableParts,
  mergeSkinnedParts,
  partSignature,
} from './characterShadowCaster'
import {
  partTextureArrays,
  plainPartMaterial,
  type PartLayers,
  type PartTextureArrays,
} from './characterTextureArrays'
import { adoptDerivedMesh, CHARACTER_BODY_MESH } from './modularCharacter'

interface Piece {
  mesh: THREE.SkinnedMesh
  material: THREE.MeshStandardMaterial
}

interface Shared {
  geometry: THREE.BufferGeometry
  materials: THREE.MeshStandardMaterial[]
  users: number
}

interface State {
  body: THREE.SkinnedMesh
  key: string
  parts: THREE.SkinnedMesh[]
  arrays: PartTextureArrays
}

const renderers = new WeakMap<THREE.Object3D, WebGPURenderer>()
// Merged geometry carries layer numbers, which belong to one renderer's arrays.
const sharedBy = new WeakMap<PartTextureArrays, Map<string, Shared>>()
const states = new WeakMap<THREE.Object3D, State>()

const byte = (value: number) =>
  Math.round(Math.min(1, Math.max(0, value)) * 255)

/** Parts drawn through a body mesh; they stay equipped but off the view layer. */
export const drawnMerged = (mesh: THREE.Object3D): boolean =>
  mesh.userData.drawnMerged === true

function merge(pieces: Piece[], layers: PartLayers[]): THREE.BufferGeometry {
  const geometry = mergeSkinnedParts(pieces.map(({ mesh }) => mesh))
  const vertices = geometry.getAttribute('position').count
  const normal = new Float32Array(vertices * 3)
  const uv = new Float32Array(vertices * 2)
  const data = new Uint8Array(vertices * 4)
  const color = new Uint8Array(vertices * 4)
  const extra = new Uint8Array(vertices * 4)
  const point = new THREE.Vector3()
  const rotation = new THREE.Matrix3()
  let vertex = 0
  pieces.forEach(({ mesh, material }, piece) => {
    const source = mesh.geometry
    const normals = source.getAttribute('normal')
    const uvs = source.getAttribute('uv')
    const tint = material.vertexColors ? source.getAttribute('color') : null
    rotation.getNormalMatrix(mesh.bindMatrix)
    const bytes = [
      layers[piece].color,
      layers[piece].surface,
      byte(material.roughness),
      byte(material.metalness),
    ]
    const base = material.color.toArray()
    const relief = byte(
      material.normalMap ? Math.abs(material.normalScale.x) : 0
    )
    const oneSided = material.side === THREE.FrontSide ? 255 : 0
    for (let i = 0; i < normals.count; i++, vertex++) {
      point.fromBufferAttribute(normals, i).applyMatrix3(rotation).normalize()
      point.toArray(normal, vertex * 3)
      if (uvs) {
        uv[vertex * 2] = uvs.getX(i)
        uv[vertex * 2 + 1] = uvs.getY(i)
      }
      data.set(bytes, vertex * 4)
      for (let k = 0; k < 3; k++)
        color[vertex * 4 + k] = byte(
          base[k] * (tint ? tint.getComponent(i, k) : 1)
        )
      extra[vertex * 4] = relief
      extra[vertex * 4 + 1] = oneSided
    }
  })
  const set = (
    name: string,
    array: THREE.TypedArray,
    size: number,
    normalized = false
  ) =>
    geometry.setAttribute(
      name,
      new THREE.BufferAttribute(array, size, normalized)
    )
  set('normal', normal, 3)
  set('uv', uv, 2)
  set('partData', data, 4, true)
  set('partColor', color, 4, true)
  set('partExtra', extra, 4, true)
  return geometry
}

function show(parts: THREE.SkinnedMesh[]) {
  for (const part of parts) {
    part.layers.enable(0)
    delete part.userData.drawnMerged
  }
}

function release(root: THREE.Object3D, state: State) {
  show(state.parts)
  states.delete(root)
  state.body.removeFromParent()
  state.body.dispose()
  const shared = sharedBy.get(state.arrays)
  const entry = shared?.get(state.key)
  if (!entry || --entry.users > 0) return
  entry.geometry.dispose()
  for (const material of entry.materials) state.arrays.release(material)
  shared!.delete(state.key)
}

/** In-game characters draw their plain outfit parts as one mesh. */
export function enableCharacterBodyMesh(
  root: THREE.Object3D,
  renderer: WebGPURenderer
): void {
  renderers.set(root, renderer)
}

function sharedGeometry(
  arrays: PartTextureArrays,
  key: string,
  pieces: Piece[]
): Shared | null {
  let shared = sharedBy.get(arrays)
  if (!shared) sharedBy.set(arrays, (shared = new Map()))
  const known = shared.get(key)
  if (known) return known
  const layers: PartLayers[] = []
  for (const { material } of pieces) {
    const taken = arrays.acquire(material)
    if (!taken) break
    layers.push(taken)
  }
  // Full arrays leave the parts drawing on their own.
  if (layers.length < pieces.length) {
    layers.forEach((_, i) => arrays.release(pieces[i].material))
    return null
  }
  const entry = {
    geometry: merge(pieces, layers),
    materials: pieces.map(({ material }) => material),
    users: 0,
  }
  shared.set(key, entry)
  return entry
}

export function refreshCharacterBodyMesh(root: THREE.Object3D): void {
  const renderer = renderers.get(root)
  if (!renderer) return
  const previous = states.get(root)
  if (previous) show(previous.parts)
  const arrays = partTextureArrays(renderer)
  // A part still casting its own shadow has to stay on the view layer.
  const pieces = mergeableParts(root).flatMap((mesh) => {
    const material = mesh.castShadow ? null : plainPartMaterial(mesh)
    return material ? [{ mesh, material }] : []
  })
  const key = pieces
    .map(({ mesh, material }) => `${partSignature(mesh)}@${material.uuid}`)
    .join(',')
  const entry = pieces.length > 1 ? sharedGeometry(arrays, key, pieces) : null
  if (!entry) {
    if (previous) release(root, previous)
    return
  }
  const parts = pieces.map(({ mesh }) => mesh)
  if (
    previous?.key === key &&
    previous.arrays === arrays &&
    previous.body.parent &&
    previous.body.skeleton === parts[0].skeleton
  ) {
    previous.parts = parts
  } else {
    if (previous) release(root, previous)
    entry.users++
    const body = new THREE.SkinnedMesh(entry.geometry, arrays.material)
    adoptDerivedMesh(body, CHARACTER_BODY_MESH, parts)
    body.receiveShadow = true
    states.set(root, { body, key, parts, arrays })
  }
  for (const part of parts) {
    part.layers.disable(0)
    part.userData.drawnMerged = true
  }
}

export function disposeCharacterBodyMesh(root: THREE.Object3D): void {
  renderers.delete(root)
  const state = states.get(root)
  if (state) release(root, state)
}

import * as THREE from 'three'
import {
  adoptDerivedMesh,
  CHARACTER_SHADOW_CASTER,
  skinnedParts,
} from './modularCharacter'
import { SHADOW_CASTER_LAYER } from './pointShadow'

const material = new THREE.MeshBasicMaterial({ side: THREE.DoubleSide })
const TOO_SMALL = /eyelash/i

interface Shared {
  geometry: THREE.BufferGeometry
  users: number
}

interface State {
  caster: THREE.SkinnedMesh
  key: string
  parts: THREE.SkinnedMesh[]
}

const signatures = new WeakMap<THREE.BufferGeometry, string>()
const shared = new Map<string, Shared>()
const states = new WeakMap<THREE.Object3D, State>()
const disposed = new WeakSet<THREE.Object3D>()

function castable(geometry: THREE.BufferGeometry): boolean {
  return (
    !!geometry.getAttribute('position') &&
    !!geometry.getAttribute('skinIndex') &&
    !!geometry.getAttribute('skinWeight')
  )
}

/** Outfit masks and tints clone geometry per character, so identical parts are
 *  matched by a sampled content hash, not by identity. */
export function partSignature(mesh: THREE.SkinnedMesh): string {
  const geometry = mesh.geometry
  let content = signatures.get(geometry)
  if (!content) {
    const position = geometry.getAttribute('position')
    const index = geometry.getIndex()
    let hash = 0x811c9dc5
    const mix = (value: number) => {
      hash = Math.imul(hash ^ (value | 0), 0x01000193)
    }
    const stride = Math.max(1, position.count >> 8)
    for (let i = 0; i < position.count; i += stride)
      for (let k = 0; k < 3; k++)
        mix(Math.round(position.getComponent(i, k) * 4096))
    if (index) {
      const step = Math.max(1, index.count >> 10)
      for (let i = 0; i < index.count; i += step) mix(index.getX(i))
    }
    content = `${position.count}:${index?.count ?? 0}:${hash >>> 0}`
    signatures.set(geometry, content)
  }
  let bind = 0
  for (const value of mesh.bindMatrix.elements)
    bind = Math.imul(bind ^ Math.round(value * 4096), 0x01000193)
  return `${content}:${bind >>> 0}`
}

/** Positions in bind space, skinning and indices of `parts` as one geometry. */
export function mergeSkinnedParts(
  parts: THREE.SkinnedMesh[]
): THREE.BufferGeometry {
  let vertices = 0
  let indices = 0
  for (const { geometry } of parts) {
    const count = geometry.getAttribute('position').count
    vertices += count
    indices += geometry.getIndex()?.count ?? count
  }
  const position = new Float32Array(vertices * 3)
  const joints =
    parts[0].skeleton.bones.length > 256
      ? new Uint16Array(vertices * 4)
      : new Uint8Array(vertices * 4)
  const weights = new Uint8Array(vertices * 4)
  const index =
    vertices > 65535 ? new Uint32Array(indices) : new Uint16Array(indices)
  const point = new THREE.Vector3()
  const weight = [0, 0, 0, 0]
  let vertex = 0
  let offset = 0
  for (const mesh of parts) {
    const source = mesh.geometry.getAttribute('position')
    const skinIndex = mesh.geometry.getAttribute('skinIndex')
    const skinWeight = mesh.geometry.getAttribute('skinWeight')
    for (let i = 0; i < source.count; i++) {
      const at = vertex + i
      point.fromBufferAttribute(source, i).applyMatrix4(mesh.bindMatrix)
      point.toArray(position, at * 3)
      let total = 0
      let heaviest = 0
      for (let k = 0; k < 4; k++) {
        weight[k] = Math.max(0, skinWeight.getComponent(i, k))
        total += weight[k]
        if (weight[k] > weight[heaviest]) heaviest = k
      }
      let used = 0
      for (let k = 0; k < 4; k++) {
        joints[at * 4 + k] = skinIndex.getComponent(i, k)
        const byte = total > 0 ? Math.round((weight[k] / total) * 255) : 0
        weights[at * 4 + k] = byte
        used += byte
      }
      weights[at * 4 + heaviest] += 255 - used
    }
    const order = mesh.geometry.getIndex()
    const count = order ? order.count : source.count
    for (let i = 0; i < count; i++)
      index[offset + i] = (order ? order.getX(i) : i) + vertex
    vertex += source.count
    offset += count
  }
  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute('position', new THREE.BufferAttribute(position, 3))
  geometry.setAttribute('skinIndex', new THREE.BufferAttribute(joints, 4))
  geometry.setAttribute(
    'skinWeight',
    new THREE.BufferAttribute(weights, 4, true)
  )
  geometry.setIndex(new THREE.BufferAttribute(index, 1))
  return geometry
}

function shown(mesh: THREE.Object3D, root: THREE.Object3D): boolean {
  for (
    let node: THREE.Object3D | null = mesh;
    node && node !== root;
    node = node.parent
  )
    if (!node.visible) return false
  return true
}

export const castsMergedShadow = (mesh: THREE.Object3D): boolean =>
  mesh.userData.shadowMerged === true

function unmerge(parts: THREE.SkinnedMesh[]) {
  for (const part of parts) {
    part.castShadow = true
    delete part.userData.shadowMerged
  }
}

function release(root: THREE.Object3D, state: State) {
  unmerge(state.parts)
  states.delete(root)
  state.caster.removeFromParent()
  // Drop the caster's bone buffers; the skeleton belongs to the character.
  state.caster.dispose()
  const entry = shared.get(state.key)
  if (entry && --entry.users === 0) {
    entry.geometry.dispose()
    shared.delete(state.key)
  }
}

/** Shown parts on the character's main skeleton that no physics rig moves. */
export function mergeableParts(root: THREE.Object3D): THREE.SkinnedMesh[] {
  const bySkeleton = new Map<THREE.Skeleton, THREE.SkinnedMesh[]>()
  for (const mesh of skinnedParts(root)) {
    if (
      !shown(mesh, root) ||
      mesh.userData.pelt_physics ||
      mesh.userData.robe_physics ||
      !castable(mesh.geometry)
    )
      continue
    const group = bySkeleton.get(mesh.skeleton)
    if (group) group.push(mesh)
    else bySkeleton.set(mesh.skeleton, [mesh])
  }
  let parts: THREE.SkinnedMesh[] = []
  for (const group of bySkeleton.values())
    if (group.length > parts.length) parts = group
  return parts
}

/** Draws a character's opaque parts into shadow maps as one mesh. Physics
 *  flaps keep their own shadow, and parts too small to read cast none. */
export function rebuildCharacterShadowCaster(root: THREE.Object3D): void {
  // Outfit loads can finish after their character is gone.
  if (disposed.has(root)) return
  const previous = states.get(root)
  for (const mesh of skinnedParts(root))
    if (TOO_SMALL.test(mesh.name)) mesh.castShadow = false
  const merged = mergeableParts(root).filter(
    (part) => !TOO_SMALL.test(part.name)
  )
  const key = merged.length > 1 ? merged.map(partSignature).join(',') : ''
  if (
    previous?.key === key &&
    previous.caster.parent &&
    previous.caster.skeleton === merged[0].skeleton
  ) {
    unmerge(previous.parts)
    previous.parts = merged
  } else {
    if (previous) release(root, previous)
    if (!key) return
    let entry = shared.get(key)
    if (!entry) {
      entry = { geometry: mergeSkinnedParts(merged), users: 0 }
      shared.set(key, entry)
    }
    entry.users++
    const caster = new THREE.SkinnedMesh(entry.geometry, material)
    adoptDerivedMesh(caster, CHARACTER_SHADOW_CASTER, merged)
    caster.layers.set(SHADOW_CASTER_LAYER)
    caster.castShadow = true
    states.set(root, { caster, key, parts: merged })
  }
  for (const part of merged) {
    part.castShadow = false
    part.userData.shadowMerged = true
  }
}

/** Rebuilds only once the outfit has produced a caster, so a tabard that
 *  resolves before the first outfit does not merge a set about to change. */
export function refreshCharacterShadowCaster(root: THREE.Object3D): boolean {
  if (!states.has(root)) return false
  rebuildCharacterShadowCaster(root)
  return true
}

export function disposeCharacterShadowCaster(root: THREE.Object3D): void {
  disposed.add(root)
  const state = states.get(root)
  if (state) release(root, state)
}

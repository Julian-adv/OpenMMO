import * as THREE from 'three'
import type { WebGPURenderer } from 'three/webgpu'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const arrays = vi.hoisted(() => ({
  material: null as unknown as THREE.Material,
  layers: new Map<unknown, number>(),
  full: false,
  acquire: vi.fn(),
  release: vi.fn(),
}))

vi.mock('./characterTextureArrays', async (original) => ({
  ...(await original<typeof import('./characterTextureArrays')>()),
  partTextureArrays: () => arrays,
}))

import {
  disposeCharacterBodyMesh,
  drawnMerged,
  enableCharacterBodyMesh,
  refreshCharacterBodyMesh,
} from './characterBodyMesh'
import { CHARACTER_BODY_MESH, skinnedParts } from './modularCharacter'

const renderer = {} as WebGPURenderer

function geometry(x: number) {
  const geo = new THREE.BufferGeometry()
  geo.setAttribute(
    'position',
    new THREE.BufferAttribute(new Float32Array([x, 0, 0, x, 1, 0, x, 0, 1]), 3)
  )
  geo.setAttribute(
    'normal',
    new THREE.BufferAttribute(new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]), 3)
  )
  geo.setAttribute(
    'uv',
    new THREE.BufferAttribute(new Float32Array([0, 0, 1, 0, 0, 1]), 2)
  )
  geo.setAttribute(
    'skinIndex',
    new THREE.BufferAttribute(new Uint8Array(12), 4)
  )
  geo.setAttribute(
    'skinWeight',
    new THREE.BufferAttribute(
      new Float32Array([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]),
      4
    )
  )
  return geo
}

const top = geometry(1)
const boots = geometry(2)
const topMaterial = new THREE.MeshStandardMaterial({
  map: new THREE.Texture(),
  roughness: 0.5,
  metalness: 1,
  side: THREE.DoubleSide,
})
const bootMaterial = new THREE.MeshStandardMaterial({
  map: new THREE.Texture(),
  normalMap: new THREE.Texture(),
  side: THREE.FrontSide,
  color: new THREE.Color(0.5, 1, 0),
})
bootMaterial.normalScale.set(0.5, -0.5)

function character() {
  const root = new THREE.Group()
  const bone = new THREE.Bone()
  root.add(bone)
  const skeleton = new THREE.Skeleton([bone])
  const part = (
    name: string,
    geo: THREE.BufferGeometry,
    material: THREE.Material
  ) => {
    const mesh = new THREE.SkinnedMesh(geo, material)
    mesh.name = name
    mesh.bind(skeleton, new THREE.Matrix4())
    root.add(mesh)
    return mesh
  }
  const tinted =
    new THREE.MeshStandardMaterial() as THREE.MeshStandardMaterial & {
      isNodeMaterial: boolean
    }
  tinted.isNodeMaterial = true
  const parts = {
    top: part('top_plate', top, topMaterial),
    boots: part('boots_plate', boots, bootMaterial),
    hair: part('hair_crop', geometry(3), tinted),
    flap: part('pelt_front', geometry(4), topMaterial),
  }
  parts.flap.userData.pelt_physics = {}
  return { root, parts }
}

const body = (root: THREE.Object3D) =>
  root.getObjectByName(CHARACTER_BODY_MESH) as THREE.SkinnedMesh | undefined

beforeEach(() => {
  arrays.material = new THREE.MeshBasicMaterial()
  arrays.layers.clear()
  arrays.full = false
  arrays.acquire.mockReset().mockImplementation((material: unknown) => {
    if (arrays.full) return null
    if (!arrays.layers.has(material))
      arrays.layers.set(material, arrays.layers.size + 1)
    const layer = arrays.layers.get(material)!
    return { color: layer, surface: layer + 10 }
  })
  arrays.release.mockReset()
})

describe('character body mesh', () => {
  it('does nothing for characters outside the game scene', () => {
    const { root, parts } = character()
    refreshCharacterBodyMesh(root)
    expect(body(root)).toBeUndefined()
    expect(parts.top.layers.mask).toBe(1)
  })

  it('draws plain parts as one mesh and keeps the rest', () => {
    const { root, parts } = character()
    enableCharacterBodyMesh(root, renderer)
    refreshCharacterBodyMesh(root)
    const mesh = body(root)!
    expect(mesh.material).toBe(arrays.material)
    expect(mesh.layers.mask).toBe(1)
    expect(parts.top.layers.mask & 1).toBe(0)
    expect(parts.boots.layers.mask & 1).toBe(0)
    expect(drawnMerged(parts.top)).toBe(true)
    expect(drawnMerged(parts.hair)).toBe(false)
    expect(parts.hair.layers.mask).toBe(1)
    expect(parts.flap.layers.mask).toBe(1)
    expect(skinnedParts(root)).not.toContain(mesh)

    const { geometry: merged } = mesh
    expect(merged.getAttribute('position').count).toBe(6)
    expect(merged.getAttribute('position').getX(3)).toBe(2)
    const bytes = (name: string, vertex: number) => [
      ...merged.getAttribute(name).array.slice(vertex * 4, vertex * 4 + 4),
    ]
    expect(bytes('partData', 0)).toEqual([1, 11, 128, 255])
    expect(bytes('partData', 3)).toEqual([2, 12, 255, 0])
    expect(bytes('partColor', 0).slice(0, 3)).toEqual([255, 255, 255])
    expect(bytes('partColor', 3).slice(0, 3)).toEqual([128, 255, 0])
    expect(bytes('partExtra', 0).slice(0, 2)).toEqual([0, 0])
    expect(bytes('partExtra', 3).slice(0, 2)).toEqual([128, 255])
    expect([...merged.getAttribute('skinWeight').array.slice(0, 4)]).toEqual([
      255, 0, 0, 0,
    ])
    disposeCharacterBodyMesh(root)
  })

  it('shares geometry and layers until the last character leaves', () => {
    const a = character()
    const b = character()
    for (const { root } of [a, b]) {
      enableCharacterBodyMesh(root, renderer)
      refreshCharacterBodyMesh(root)
    }
    expect(body(b.root)!.geometry).toBe(body(a.root)!.geometry)
    expect(arrays.acquire).toHaveBeenCalledTimes(2)

    disposeCharacterBodyMesh(a.root)
    expect(a.parts.top.layers.mask).toBe(1)
    expect(arrays.release).not.toHaveBeenCalled()
    disposeCharacterBodyMesh(b.root)
    expect(arrays.release.mock.calls.map(([material]) => material)).toEqual([
      topMaterial,
      bootMaterial,
    ])
  })

  it('follows outfit changes', () => {
    const { root, parts } = character()
    enableCharacterBodyMesh(root, renderer)
    refreshCharacterBodyMesh(root)
    const first = body(root)!
    refreshCharacterBodyMesh(root)
    expect(body(root)).toBe(first)

    parts.boots.visible = false
    refreshCharacterBodyMesh(root)
    expect(body(root)).toBeUndefined()
    expect(parts.top.layers.mask).toBe(1)
    disposeCharacterBodyMesh(root)
  })

  it('leaves every part drawing when the arrays are full', () => {
    const { root, parts } = character()
    arrays.full = true
    enableCharacterBodyMesh(root, renderer)
    refreshCharacterBodyMesh(root)
    expect(body(root)).toBeUndefined()
    expect(parts.top.layers.mask).toBe(1)
    expect(arrays.release).not.toHaveBeenCalled()
  })
})

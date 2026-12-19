import * as THREE from 'three'
import { describe, expect, it } from 'vitest'
import {
  disposeCharacterShadowCaster,
  rebuildCharacterShadowCaster,
} from './characterShadowCaster'
import { CHARACTER_SHADOW_CASTER, skinnedParts } from './modularCharacter'
import { SHADOW_CASTER_LAYER } from './pointShadow'

function geometry(x: number, weights: number[]) {
  const geo = new THREE.BufferGeometry()
  geo.setAttribute(
    'position',
    new THREE.BufferAttribute(new Float32Array([x, 0, 0, x, 1, 0, x, 0, 1]), 3)
  )
  geo.setAttribute(
    'skinIndex',
    new THREE.BufferAttribute(new Uint8Array(12).fill(0), 4)
  )
  geo.setAttribute(
    'skinWeight',
    new THREE.BufferAttribute(
      new Float32Array([...weights, ...weights, ...weights]),
      4
    )
  )
  return geo
}

const top = geometry(1, [0.5, 0.25, 0.25, 0])
const boots = geometry(2, [1, 0, 0, 0])
const lashes = geometry(3, [1, 0, 0, 0])
const flap = geometry(4, [1, 0, 0, 0])

function character() {
  const root = new THREE.Group()
  const bone = new THREE.Bone()
  root.add(bone)
  const skeleton = new THREE.Skeleton([bone])
  const part = (name: string, geo: THREE.BufferGeometry, offset = 0) => {
    const mesh = new THREE.SkinnedMesh(geo, new THREE.MeshBasicMaterial())
    mesh.name = name
    mesh.castShadow = true
    mesh.bind(skeleton, new THREE.Matrix4().makeTranslation(0, offset, 0))
    root.add(mesh)
    return mesh
  }
  const parts = {
    top: part('top_plate', top),
    boots: part('boots_plate', boots, 10),
    lashes: part('eyelashes_female_ranger', lashes),
    flap: part('barbarian_pelt_front', flap),
    hidden: part('helmet_plate', geometry(5, [1, 0, 0, 0])),
  }
  parts.flap.userData.pelt_physics = {}
  parts.hidden.visible = false
  return { root, parts }
}

const caster = (root: THREE.Object3D) =>
  root.getObjectByName(CHARACTER_SHADOW_CASTER) as THREE.SkinnedMesh | undefined

describe('character shadow caster', () => {
  it('merges visible parts into one shadow-only mesh', () => {
    const { root, parts } = character()
    rebuildCharacterShadowCaster(root)
    const mesh = caster(root)!
    expect(mesh.layers.mask).toBe(1 << SHADOW_CASTER_LAYER)
    expect(mesh.castShadow).toBe(true)
    expect(mesh.skeleton).toBe(parts.top.skeleton)
    expect(parts.top.castShadow).toBe(false)
    expect(parts.boots.castShadow).toBe(false)
    expect(parts.lashes.castShadow).toBe(false)
    expect(parts.flap.castShadow).toBe(true)
    expect(parts.hidden.castShadow).toBe(true)
    expect(skinnedParts(root)).not.toContain(mesh)

    const position = mesh.geometry.getAttribute('position')
    expect(position.count).toBe(6)
    expect([position.getX(0), position.getY(0)]).toEqual([1, 0])
    expect([position.getX(3), position.getY(3)]).toEqual([2, 10])
    expect([...mesh.geometry.getIndex()!.array]).toEqual([0, 1, 2, 3, 4, 5])
    const weight = mesh.geometry.getAttribute('skinWeight')
    expect(weight.normalized).toBe(true)
    expect([...weight.array.slice(0, 4)].reduce((a, b) => a + b)).toBe(255)
    disposeCharacterShadowCaster(root)
  })

  it('shares one geometry between characters in the same outfit', () => {
    const a = character()
    const b = character()
    rebuildCharacterShadowCaster(a.root)
    rebuildCharacterShadowCaster(b.root)
    b.parts.top.geometry = top.clone()
    rebuildCharacterShadowCaster(b.root)
    const merged = caster(a.root)!.geometry
    expect(caster(b.root)!.geometry).toBe(merged)
    let disposed = 0
    merged.addEventListener('dispose', () => disposed++)

    disposeCharacterShadowCaster(a.root)
    expect(caster(a.root)).toBeUndefined()
    expect(a.parts.top.castShadow).toBe(true)
    expect(disposed).toBe(0)
    disposeCharacterShadowCaster(b.root)
    expect(disposed).toBe(1)
  })

  it('rebuilds when the outfit changes and keeps the mesh when it does not', () => {
    const { root, parts } = character()
    rebuildCharacterShadowCaster(root)
    const first = caster(root)!
    rebuildCharacterShadowCaster(root)
    expect(caster(root)).toBe(first)

    parts.hidden.visible = true
    rebuildCharacterShadowCaster(root)
    const second = caster(root)!
    expect(second).not.toBe(first)
    expect(second.geometry.getAttribute('position').count).toBe(9)
    expect(parts.hidden.castShadow).toBe(false)

    parts.boots.visible = false
    parts.hidden.visible = false
    rebuildCharacterShadowCaster(root)
    expect(caster(root)).toBeUndefined()
    expect(parts.top.castShadow).toBe(true)
    expect(parts.boots.castShadow).toBe(true)
  })

  it('ignores an outfit that finishes loading after disposal', () => {
    const { root, parts } = character()
    disposeCharacterShadowCaster(root)
    rebuildCharacterShadowCaster(root)
    expect(caster(root)).toBeUndefined()
    expect(parts.top.castShadow).toBe(true)
  })
})

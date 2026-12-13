import { existsSync } from 'node:fs'
import { loadHeadlessGlb } from './headless-glb.fixture'
import { PET_MODELS, PetModel } from './petModel'
import * as cache from './gltfCache'
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { PetCompanion, petRestPoint } from './petCompanion'

const RIGGED_KINDS = ['puppy', 'kitten'] as const
const KINDS = [...RIGGED_KINDS, 'bunny'] as const

const hasModel = (kind: (typeof RIGGED_KINDS)[number]) =>
  existsSync('public' + PET_MODELS[kind].path)

function run(pet: PetCompanion, owner: THREE.Vector3, seconds: number) {
  for (let t = 0; t < seconds; t += 1 / 60) pet.update(1 / 60, owner, 0, true)
}

function gap(pet: PetCompanion, to: { x: number; z: number }) {
  return Math.hypot(pet.root.position.x - to.x, pet.root.position.z - to.z)
}

describe('pet companion', () => {
  vi.spyOn(cache, 'loadGLB').mockImplementation(async (url) =>
    loadHeadlessGlb(url)
  )
  it('uses the intended height of each species', async () => {
    for (const kind of KINDS) {
      const pet = new PetCompanion(kind)
      await pet.ready
      if (kind !== 'bunny' && hasModel(kind))
        expect(pet.root.getObjectByName('Head')).toBeInstanceOf(THREE.Bone)
      pet.root.updateMatrixWorld(true)
      const box = new THREE.Box3().setFromObject(pet.root)
      expect(box.max.y).toBeGreaterThan(pet.height * 0.9)
      expect(box.max.y).toBeLessThan(pet.height * 1.1)
      expect(box.min.y).toBeGreaterThan(-0.02)
      pet.dispose()
    }
  })

  it('appears at its rest point behind the owner', () => {
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(10, 2, 10)
    pet.update(1 / 60, owner, 0, true)
    const rest = petRestPoint(owner, 0, { x: 0, z: 0 })
    expect(gap(pet, rest)).toBeLessThan(1e-6)
    expect(rest.z).toBeLessThan(owner.z)
    expect(pet.root.position.y).toBe(2)
  })

  it('stays put for small steps and trails a walking owner', () => {
    const pet = new PetCompanion('kitten')
    const owner = new THREE.Vector3(0, 0, 0)
    pet.update(1 / 60, owner, 0, true)
    const start = pet.root.position.clone()
    owner.z += 0.3
    run(pet, owner, 1)
    expect(pet.root.position.distanceTo(start)).toBeLessThan(1e-6)
    for (let i = 0; i < 300; i++) {
      owner.z += 4.5 / 60
      pet.update(1 / 60, owner, 0, true)
    }
    expect(gap(pet, owner)).toBeLessThan(4)
    run(pet, owner, 2)
    expect(gap(pet, owner)).toBeLessThan(1.8)
  })

  it('snaps back after a teleport', () => {
    const pet = new PetCompanion('bunny')
    const owner = new THREE.Vector3(0, 0, 0)
    pet.update(1 / 60, owner, 0, true)
    owner.set(500, 30, -200)
    pet.update(1 / 60, owner, 0, true)
    expect(gap(pet, owner)).toBeLessThan(1.5)
    expect(pet.root.position.y).toBe(30)
  })

  it.each(RIGGED_KINDS)(
    '%s dashes to fetched loot and returns',
    async (kind) => {
      const pet = new PetCompanion(kind)
      await pet.ready
      const owner = new THREE.Vector3(0, 0, 0)
      pet.update(1 / 60, owner, 0, true)
      pet.fetch(5, 0)
      let nearest = Infinity
      for (let i = 0; i < 120 && pet.fetching; i++) {
        pet.update(1 / 60, owner, 0, true)
        nearest = Math.min(nearest, gap(pet, { x: 5, z: 0 }))
      }
      expect(nearest).toBeLessThan(0.3)
      expect(pet.fetching).toBe(false)
      run(pet, owner, 3)
      expect(gap(pet, owner)).toBeLessThan(1.8)
    }
  )

  it("returns to its side after fetching loot at the owner's feet", async () => {
    const pet = new PetCompanion('puppy')
    await pet.ready
    const owner = new THREE.Vector3()
    pet.update(1 / 60, owner, 0, true)
    const start = pet.root.position.clone()
    pet.fetch(0, 0)
    run(pet, owner, 3)
    expect(gap(pet, start)).toBeLessThan(0.06)
  })

  it('hides with its owner', () => {
    const pet = new PetCompanion('puppy')
    pet.update(1 / 60, new THREE.Vector3(), 0, false)
    expect(pet.root.visible).toBe(false)
  })
})

for (const kind of RIGGED_KINDS)
  it.skipIf(!hasModel(kind))(
    `loads an independently posed ${kind} from the cached rig`,
    async () => {
      const gltf = await loadHeadlessGlb(PET_MODELS[kind].path)
      expect(gltf.animations.map((a) => a.name).sort()).toEqual([
        'fetch',
        'idle',
        'run',
        'walk',
      ])
      const a = new PetModel(gltf)
      const b = new PetModel(gltf)
      const head = a.root.getObjectByName('Head')!
      const rest = b.root.getObjectByName('Head')!
      expect(head).not.toBe(rest)
      a.pickUp()
      a.update(0.26, 0)
      expect(head.getWorldPosition(new THREE.Vector3()).y).toBeLessThan(
        rest.getWorldPosition(new THREE.Vector3()).y - 0.12
      )
      a.root.updateMatrixWorld(true)
      const bounds = new THREE.Box3().setFromObject(a.root, true)
      expect(bounds.min.y).toBeGreaterThan(-0.001)
      expect(bounds.min.y).toBeLessThan(0.001)
      a.update(0.28, 0)
      expect(a.pickingUp).toBe(false)
      a.dispose()
      b.dispose()
    }
  )

it('does not attach a late model to a dismissed companion', async () => {
  const puppy = new PetCompanion('puppy')
  puppy.dispose()
  await puppy.ready
  expect(puppy.root.children).toHaveLength(0)
})

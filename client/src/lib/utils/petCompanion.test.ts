import { describe, expect, it } from 'vitest'
import * as THREE from 'three'
import { PET_HEIGHT, PetCompanion, petRestPoint } from './petCompanion'

const KINDS = ['puppy', 'kitten', 'bunny'] as const

function run(pet: PetCompanion, owner: THREE.Vector3, seconds: number) {
  for (let t = 0; t < seconds; t += 1 / 60) pet.update(1 / 60, owner, 0, true)
}

function gap(pet: PetCompanion, to: { x: number; z: number }) {
  return Math.hypot(pet.root.position.x - to.x, pet.root.position.z - to.z)
}

describe('pet companion', () => {
  it('stands about half a character tall', () => {
    for (const kind of KINDS) {
      const pet = new PetCompanion(kind)
      pet.root.updateMatrixWorld(true)
      const box = new THREE.Box3().setFromObject(pet.root)
      expect(box.max.y).toBeGreaterThan(PET_HEIGHT * 0.9)
      expect(box.max.y).toBeLessThan(PET_HEIGHT * 1.1)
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

  it('dashes to fetched loot and returns', () => {
    const pet = new PetCompanion('puppy')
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
  })

  it("returns to its side after fetching loot at the owner's feet", () => {
    const pet = new PetCompanion('puppy')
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

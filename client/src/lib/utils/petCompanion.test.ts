import { existsSync } from 'node:fs'
import { loadHeadlessGlb } from './headless-glb.fixture'
import { PET_MODELS, PetModel } from './petModel'
import * as cache from './gltfCache'
import * as sfx from '../managers/sfxManager'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { PET_KINDS, type PetKind } from '../network/networkTypes'
import { WORLD_MAX_X, WORLD_MIN_X } from '../terrain/world-wrap'
import { shoulderPerch } from './crowFlight'
import { PetCompanion, petRestPoint } from './petCompanion'

const GROUND_KINDS = ['puppy', 'kitten'] as const

const hasModel = (kind: PetKind) => existsSync('public' + PET_MODELS[kind].path)

function run(pet: PetCompanion, owner: THREE.Vector3, seconds: number) {
  for (let t = 0; t < seconds; t += 1 / 60) pet.update(1 / 60, owner, 0, true)
}

function gap(pet: PetCompanion, to: { x: number; z: number }) {
  return Math.hypot(pet.root.position.x - to.x, pet.root.position.z - to.z)
}

describe('pet companion', () => {
  const load = vi.spyOn(cache, 'loadGLB').mockImplementation(async (url) => {
    if (existsSync('public' + url)) return loadHeadlessGlb(url)
    return { scene: new THREE.Group(), animations: [] } as unknown as GLTF
  })

  describe('model loading', () => {
    beforeEach(() => {
      vi.useFakeTimers()
      load.mockClear()
      vi.spyOn(console, 'warn').mockImplementation(() => {})
    })

    afterEach(() => {
      vi.mocked(console.warn).mockRestore()
      vi.useRealTimers()
    })

    it.each(PET_KINDS)('keeps %s absent while retrying', async (kind) => {
      const error = new Error('offline')
      load.mockRejectedValueOnce(error).mockRejectedValueOnce(error)
      const pet = new PetCompanion(kind)
      await vi.advanceTimersByTimeAsync(1000)
      pet.wander(0.1, 0)
      pet.update(0.1, new THREE.Vector3(), 0, true)
      expect(load).toHaveBeenCalledTimes(2)
      expect(pet.loaded).toBe(false)
      expect(pet.root.children).toHaveLength(0)
      expect(console.warn).toHaveBeenCalledTimes(1)
      expect(console.warn).toHaveBeenCalledWith(
        expect.stringContaining(PET_MODELS[kind].path),
        error
      )
      pet.dispose()
      await pet.ready
    })

    it('backs off to 30 seconds and stops once the model loads', async () => {
      const delays = [1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000]
      for (let i = 0; i < delays.length; i++)
        load.mockRejectedValueOnce(new Error('offline'))
      const pet = new PetCompanion('puppy')
      for (const [i, delay] of delays.entries()) {
        await vi.advanceTimersByTimeAsync(delay - 1)
        expect(load).toHaveBeenCalledTimes(i + 1)
        expect(pet.root.children).toHaveLength(0)
        await vi.advanceTimersByTimeAsync(1)
        expect(load).toHaveBeenCalledTimes(i + 2)
        expect(load.mock.calls[i + 1]).toEqual(load.mock.calls[0])
      }
      await pet.ready
      expect(pet.loaded).toBe(true)
      expect(pet.root.children).toHaveLength(1)
      await vi.advanceTimersByTimeAsync(60_000)
      expect(load).toHaveBeenCalledTimes(delays.length + 1)
      pet.dispose()
    })

    it('shares retries across pets joining and leaving during backoff', async () => {
      load.mockRejectedValueOnce(new Error('offline'))
      const first = new PetCompanion('puppy')
      await vi.advanceTimersByTimeAsync(500)
      const second = new PetCompanion('puppy')
      const third = new PetCompanion('puppy')
      first.dispose()
      await first.ready
      expect(load).toHaveBeenCalledTimes(1)
      await vi.advanceTimersByTimeAsync(500)
      await Promise.all([second.ready, third.ready])
      expect(load).toHaveBeenCalledTimes(2)
      expect(first.loaded).toBe(false)
      expect(second.loaded).toBe(true)
      expect(third.loaded).toBe(true)
      expect(second.root.children[0]).not.toBe(third.root.children[0])
      second.dispose()
      third.dispose()
    })

    it('cancels retries when the last pet leaves and starts fresh on return', async () => {
      load.mockRejectedValueOnce(new Error('offline'))
      const pet = new PetCompanion('crow')
      await vi.advanceTimersByTimeAsync(500)
      pet.dispose()
      await pet.ready
      await vi.advanceTimersByTimeAsync(60_000)
      expect(load).toHaveBeenCalledTimes(1)
      expect(pet.root.children).toHaveLength(0)
      const next = new PetCompanion('crow')
      await next.ready
      expect(load).toHaveBeenCalledTimes(2)
      expect(next.loaded).toBe(true)
      next.dispose()
    })
  })

  it.each(PET_KINDS)('spaces out calls from visible %s pets', async (kind) => {
    const play = vi.spyOn(sfx, 'playPetCall').mockImplementation(() => {})
    const pet = new PetCompanion(kind)
    const yard = { x: 100, z: 200 }
    const listener = vi.fn(() => yard)
    try {
      pet.updateCall(100, listener)
      await pet.ready
      pet.root.visible = false
      pet.updateCall(100, listener)
      pet.root.visible = true
      pet.root.position.set(3, 0, 4)
      pet.updateCall(9, listener, yard)
      expect(listener).not.toHaveBeenCalled()
      pet.updateCall(21, listener, yard)
      expect(play).toHaveBeenCalledWith(kind, 5)
      pet.updateCall(34, listener)
      expect(play).toHaveBeenCalledTimes(1)
      pet.root.position.set(WORLD_MIN_X + 1, 0, 0)
      pet.updateCall(41, () => ({ x: WORLD_MAX_X - 1, z: 0 }))
      expect(play).toHaveBeenLastCalledWith(kind, 2)
    } finally {
      pet.dispose()
      play.mockRestore()
    }
  })

  it.each(PET_KINDS)(
    '%s approaches a dropped treat and resumes wandering',
    async (kind) => {
      const pet = new PetCompanion(kind)
      await pet.ready
      pet.wander(0.1, 0)
      const start = pet.root.position.clone()
      const treat = { x: -4, z: -1 }
      for (let frame = 0; frame < 560; frame++) {
        pet.approachTreat(1 / 60, 99, treat.x, treat.z)
      }
      expect(gap(pet, treat)).toBeCloseTo(pet.height * 0.62)
      expect(pet.root.position.y).toBeCloseTo(0)
      const frames = Math.ceil(start.distanceTo(pet.root.position) * 30) + 1
      for (let frame = 0; frame < frames; frame++) pet.wander(1 / 60, 0)
      expect(pet.root.position.distanceTo(start)).toBeLessThan(0.1)
      pet.dispose()
    }
  )
  it('uses the intended height of each species', async () => {
    for (const kind of PET_KINDS) {
      if (!hasModel(kind)) continue
      const pet = new PetCompanion(kind)
      await pet.ready
      expect(pet.root.getObjectByName('Head')).toBeInstanceOf(THREE.Bone)
      pet.root.updateMatrixWorld(true)
      const box = new THREE.Box3().setFromObject(pet.root)
      expect(box.max.y).toBeGreaterThan(pet.height * 0.9)
      expect(box.max.y).toBeLessThan(pet.height * 1.1)
      expect(box.min.y).toBeGreaterThan(-0.02)
      pet.dispose()
    }
  })

  for (const kind of GROUND_KINDS) {
    it.skipIf(!hasModel(kind))(
      `${kind} uses default shadow sides and receives shadows`,
      async () => {
        const pet = new PetCompanion(kind)
        await pet.ready
        const meshes = pet.root.getObjectsByProperty('isMesh', true)
        expect(meshes.length).toBeGreaterThan(0)
        for (const mesh of meshes) {
          expect(mesh.castShadow).toBe(true)
          expect(mesh.receiveShadow).toBe(true)
          if (!(mesh instanceof THREE.Mesh)) continue
          for (const material of [mesh.material].flat()) {
            expect(material.shadowSide).toBeNull()
            expect(material.receivedShadowPositionNode?.isNode).toBe(true)
          }
        }
        pet.dispose()
      }
    )
  }

  it('keeps shelter animals in the front yard and returns the crow to its perch', () => {
    const pets = PET_KINDS.map((kind) => new PetCompanion(kind))
    const [dog, cat, crow] = pets.map((pet) => pet.root.position)
    const bounds = new THREE.Box3()
    let closest = Infinity
    for (let frame = 0; frame < 54 * 30; frame++) {
      pets.forEach((pet, index) => {
        pet.wander(1 / 30, index * Math.PI)
        bounds.expandByPoint(pet.root.position)
      })
      closest = Math.min(closest, dog.distanceTo(cat))
    }
    expect(closest).toBeGreaterThan(1)
    expect(bounds.min.x).toBeGreaterThan(-6)
    expect(bounds.max.x).toBeLessThan(6)
    expect(bounds.min.z).toBeGreaterThan(-3)
    expect(bounds.max.z).toBeLessThan(3)
    expect(bounds.max.y).toBeGreaterThan(2)
    expect(crow.y).toBeCloseTo(0.92)
    pets.forEach((pet) => pet.dispose())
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

  it.each(GROUND_KINDS)(
    '%s follows its own ground height and faces along the slope',
    async (kind) => {
      const pet = new PetCompanion(kind)
      await pet.ready
      const owner = new THREE.Vector3(0, 2, 0)
      const hill = (x: number, z: number) => 2 + 0.2 * x - 0.35 * z
      const checkSlope = () => {
        pet.alignToGround(hill)
        const { x, y, z } = pet.root.position
        expect(y).toBeCloseTo(hill(x, z))
        const forward = pet.root.getWorldDirection(new THREE.Vector3())
        expect(y + forward.y).toBeCloseTo(hill(x + forward.x, z + forward.z))
      }
      pet.update(1 / 60, owner, 0, true)
      checkSlope()
      expect(pet.root.position.y).toBeGreaterThan(owner.y)
      pet.fetch(0, 3)
      for (let frame = 0; frame < 240; frame++) {
        pet.update(1 / 60, owner, 0, true)
        checkSlope()
      }
      pet.approachTreat(2, 42, 1, 2, owner.y)
      checkSlope()
      pet.alignToGround(() => 5)
      expect(pet.root.position.y).toBe(5)
      expect(pet.root.rotation.x).toBeCloseTo(0)
      pet.dispose()
    }
  )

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

  it.each(PET_KINDS)('%s snaps back after a teleport', (kind) => {
    const pet = new PetCompanion(kind)
    const owner = new THREE.Vector3(0, 0, 0)
    pet.update(1 / 60, owner, 0, true)
    owner.set(500, 30, -200)
    pet.update(1 / 60, owner, 0, true)
    expect(gap(pet, owner)).toBeLessThan(1.5)
    expect(pet.root.position.y).toBeCloseTo(kind === 'crow' ? 30.76 : 30)
  })

  it.each(GROUND_KINDS)(
    '%s approaches loot and returns at walking speed',
    async (kind) => {
      const pet = new PetCompanion(kind)
      await pet.ready
      const owner = new THREE.Vector3(0, 0, 0)
      pet.update(1 / 60, owner, 0, true)
      const start = pet.root.position.clone()
      const loot = { x: 0, z: 4 }
      pet.fetch(loot.x, loot.z)
      let nearest = Infinity
      const previous = start.clone()
      for (let i = 0; i < 300; i++) {
        pet.update(1 / 60, owner, 0, true)
        expect(gap(pet, previous)).toBeLessThanOrEqual(3 / 60 + 1e-6)
        previous.copy(pet.root.position)
        nearest = Math.min(nearest, gap(pet, loot))
        if (i === 59) expect(gap(pet, start)).toBeCloseTo(3)
      }
      expect(nearest).toBeLessThan(0.3)
      expect(pet.fetching).toBe(false)
      expect(gap(pet, start)).toBeLessThan(0.06)
      pet.dispose()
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

  it('leaves the shoulder in a low arc while the owner runs', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3()
    const shoulder = new THREE.Vector3(0.2, 1.55, 0)
    pet.update(1 / 60, owner, 0, true, shoulder)
    let gapBehind = 0
    for (let i = 0; i < 27; i++) {
      owner.z += 5 / 60
      if (i === 16) pet.fetch(2, 3)
      pet.update(1 / 60, owner, 0, true)
      const nextGap = owner.z - pet.root.position.z
      expect(nextGap - gapBehind).toBeGreaterThanOrEqual(0)
      expect(nextGap - gapBehind).toBeLessThan(0.06)
      gapBehind = nextGap
      const height = pet.root.position.y + (pet.crow?.elevation ?? 0)
      expect(height).toBeLessThan(shoulder.y + 0.12)
    }
    expect(pet.root.position.z).toBeCloseTo(owner.z - 1)
    expect(pet.fetching).toBe(true)
    pet.dispose()
  })

  it('slows down onto the shoulder without rising above it when the owner stops', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3()
    const shoulder = new THREE.Vector3(0.2, 1.55, 0)
    pet.update(1 / 60, owner, 0, true)
    const previous = pet.root.position.clone()
    previous.y += pet.crow?.elevation ?? 0
    for (let i = 0; i < 60; i++) {
      pet.update(1 / 60, owner, 0, true, shoulder)
      const position = pet.root.position.clone()
      position.y += pet.crow?.elevation ?? 0
      expect(position.y).toBeLessThan(shoulder.y + 0.03)
      expect(previous.distanceTo(position)).toBeLessThan(0.09)
      if (pet.crow?.perched)
        expect(previous.distanceTo(position)).toBeLessThan(0.01)
      previous.copy(position)
    }
    expect(pet.crow?.perched).toBe(true)
    expect(previous.distanceTo(shoulder)).toBeLessThan(0.001)
    pet.dispose()
  })

  it('circles through changes in attack direction, retrieves loot and lands after combat', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3(3, 0, 4)
    const shoulder = new THREE.Vector3(3.2, 1.55, 4)
    pet.update(1 / 60, owner, 0, true, shoulder)
    const attack = (yaw: number) =>
      pet.update(1 / 60, owner, yaw, true, null, true)
    for (let i = 0; i < 60; i++) attack(0)
    const pos = pet.root.position
    const opposite = pos.clone()
    for (let i = 0; i < 135; i++) {
      const previous = pos.clone()
      attack(Math.PI)
      expect(pos.distanceTo(previous)).toBeLessThan(0.08)
      expect(gap(pet, owner)).toBeGreaterThan(1.3)
      expect(gap(pet, owner)).toBeLessThan(1.9)
    }
    expect(gap(pet, opposite)).toBeGreaterThan(2.7)
    pet.fetch(5, 4)
    for (let i = 0; i < 36; i++) attack(0)
    expect(gap(pet, { x: 5, z: 4 })).toBeLessThan(0.05)
    for (let i = 0; i < 90; i++) attack(0)
    expect(pet.fetching).toBe(false)
    expect(gap(pet, owner)).toBeGreaterThan(1.3)
    for (let i = 0; i < 60; i++) pet.update(1 / 60, owner, 0, true, shoulder)
    expect(pos.distanceTo(shoulder)).toBeLessThan(0.001)
    pet.dispose()
  })

  it('takes the short route to nearby loot across the world seam', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3(WORLD_MAX_X - 1, 0, 0)
    pet.update(1 / 60, owner, 0, true)
    pet.fetch(WORLD_MIN_X + 1, 0)
    run(pet, owner, 0.5)
    expect(pet.fetching).toBe(true)
    expect(pet.root.position.x).toBeCloseTo(WORLD_MAX_X + 1)
    pet.dispose()
  })

  it('ignores a late pickup from the previous fight', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3(50, 0, 80)
    const shoulder = new THREE.Vector3(50.2, 1.55, 80)
    pet.update(1 / 60, owner, 0, true, shoulder)
    pet.fetch(0, 0)
    for (let i = 0; i < 120; i++) pet.update(1 / 60, owner, 0, true, shoulder)
    expect(pet.fetching).toBe(false)
    expect(pet.root.position.distanceTo(shoulder)).toBeLessThan(0.001)
    pet.dispose()
  })

  it.each([0.1, 0.6])(
    'breaks off a pickup when leaving combat after %ss',
    async (delay) => {
      const pet = new PetCompanion('crow')
      await pet.ready
      const owner = new THREE.Vector3()
      pet.update(1 / 60, owner, 0, true, null, true)
      pet.fetch(0, -4)
      run(pet, owner, delay)
      expect(pet.fetching).toBe(true)
      for (let i = 0; i < 90; i++) {
        owner.z += 5 / 60
        pet.update(1 / 60, owner, 0, true)
        expect(gap(pet, owner)).toBeLessThan(4.1)
      }
      expect(pet.fetching).toBe(false)
      pet.dispose()
    }
  )

  it('tracks the animated shoulder, flies after the owner and returns after a dive', async () => {
    const pet = new PetCompanion('crow')
    await pet.ready
    const owner = new THREE.Vector3()
    const arm = new THREE.Bone()
    arm.position.set(0.2, 1.5, 0)
    const anchor = new THREE.Vector3()
    function step(frames: number, idle = true) {
      for (let i = 0; i < frames; i++)
        pet.update(
          1 / 60,
          owner,
          0,
          true,
          idle ? shoulderPerch(arm, anchor) : null
        )
    }
    step(1)
    expect(pet.root.position.distanceTo(anchor)).toBeLessThan(0.001)
    arm.position.y += 0.025
    step(1)
    expect(pet.root.position.y).toBeCloseTo(1.6)
    step(60, false)
    expect(pet.crow?.perched).toBe(false)
    expect(pet.root.position.z).toBeLessThan(-0.5)
    step(90)
    expect(pet.crow?.perched).toBe(true)
    pet.fetch(3, 0)
    step(75)
    expect(pet.fetching).toBe(true)
    expect(gap(pet, { x: 3, z: 0 })).toBeLessThan(0.05)
    step(135)
    expect(pet.fetching).toBe(false)
    expect(pet.crow?.perched).toBe(true)
    expect(pet.root.position.distanceTo(anchor)).toBeLessThan(0.001)
    pet.dispose()
  })

  it('hides with its owner', () => {
    const pet = new PetCompanion('puppy')
    pet.update(1 / 60, new THREE.Vector3(), 0, false)
    expect(pet.root.visible).toBe(false)
  })

  it('follows the owner around a wall without crossing it', () => {
    const crossesWall = (x0: number, z0: number, x1: number, z1: number) => {
      if ((x0 < 0 && x1 < 0) || (x0 > 0 && x1 > 0)) return false
      if (x0 === x1) return x0 === 0 && Math.max(z0, z1) >= 0
      const t = -x0 / (x1 - x0)
      if (t < 0 || t > 1) return false
      return z0 + (z1 - z0) * t >= 0
    }
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(-2, 0, 2)
    pet.update(1 / 60, owner, 0, true, null, false, crossesWall)

    const step = (yaw: number) => {
      const prevX = pet.root.position.x
      const prevZ = pet.root.position.z
      pet.update(1 / 60, owner, yaw, true, null, false, crossesWall)
      expect(
        crossesWall(prevX, prevZ, pet.root.position.x, pet.root.position.z)
      ).toBe(false)
    }

    const walkTo = (tx: number, tz: number) => {
      const steps = Math.ceil((Math.hypot(tx - owner.x, tz - owner.z) / 4) * 60)
      const dx = (tx - owner.x) / steps
      const dz = (tz - owner.z) / steps
      const yaw = Math.atan2(tx - owner.x, tz - owner.z)
      for (let i = 0; i < steps; i++) {
        owner.x += dx
        owner.z += dz
        step(yaw)
      }
    }

    walkTo(-2, -1)
    walkTo(2, -1)
    walkTo(2, 2)
    for (let i = 0; i < 180; i++) step(0)

    expect(pet.root.position.x).toBeGreaterThan(0)
    expect(gap(pet, owner)).toBeLessThan(1.8)
    pet.dispose()
  })

  const crossesZero = (a: number, b: number) =>
    Math.min(a, b) <= 0 && Math.max(a, b) >= 0

  it('places the rest point on the owner side when backing a wall', () => {
    const wallBehind = (_x0: number, z0: number, _x1: number, z1: number) =>
      crossesZero(z0, z1)
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(0, 0, 0.4)
    pet.update(1 / 60, owner, 0, true, null, false, wallBehind)
    expect(pet.root.position.z).toBeGreaterThan(0)
    expect(
      wallBehind(owner.x, owner.z, pet.root.position.x, pet.root.position.z)
    ).toBe(false)
    pet.dispose()
  })

  it('snaps to the owner when completely sealed off by a closed door', () => {
    const closedDoor = (x0: number, _z0: number, x1: number, _z1: number) =>
      crossesZero(x0, x1)
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(-2, 0, 0)
    pet.update(1 / 60, owner, 0, true, null, false, closedDoor)
    owner.set(2, 0, 0)
    for (let i = 0; i < 40; i++) {
      pet.update(1 / 60, owner, 0, true, null, false, closedDoor)
    }
    expect(pet.root.position.x).toBeGreaterThan(0)
    expect(gap(pet, owner)).toBeLessThan(1.8)
    pet.dispose()
  })

  it('cancels a fetch through a wall instead of walking through it', () => {
    const wall = (x0: number, _z0: number, x1: number, _z1: number) =>
      crossesZero(x0, x1)
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(-2, 0, 0)
    pet.update(1 / 60, owner, 0, true, null, false, wall)
    pet.fetch(2, 0)
    for (let i = 0; i < 60; i++) {
      pet.update(1 / 60, owner, 0, true, null, false, wall)
      expect(pet.root.position.x).toBeLessThan(0)
    }
    expect(pet.fetching).toBe(false)
    pet.dispose()
  })

  it('routes around a corner via owner when loot is blocked only from rest', () => {
    const cornerWall = (x0: number, z0: number, x1: number, z1: number) => {
      if ((x0 < 0.25 && x1 < 0.25) || (x0 > 0.25 && x1 > 0.25)) return false
      if (x0 === x1) return x0 === 0.25 && Math.min(z0, z1) <= 0
      const t = (0.25 - x0) / (x1 - x0)
      if (t < 0 || t > 1) return false
      return z0 + (z1 - z0) * t <= 0
    }
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(0, 0, 0.5)
    pet.update(1 / 60, owner, 0, true, null, false, cornerWall)
    const loot = { x: -0.5, z: -0.5 }
    pet.fetch(loot.x, loot.z)
    let nearest = Infinity
    for (let i = 0; i < 240; i++) {
      const prevX = pet.root.position.x
      const prevZ = pet.root.position.z
      pet.update(1 / 60, owner, 0, true, null, false, cornerWall)
      expect(
        cornerWall(prevX, prevZ, pet.root.position.x, pet.root.position.z)
      ).toBe(false)
      nearest = Math.min(nearest, gap(pet, loot))
    }
    expect(nearest).toBeLessThan(0.35)
    expect(pet.fetching).toBe(false)
    pet.dispose()
  })

  it('snaps when the owner jumps across vertical floors', () => {
    const pet = new PetCompanion('puppy')
    const owner = new THREE.Vector3(5, 0, 5)
    pet.update(1 / 60, owner, 0, true)
    owner.y = -12
    pet.update(1 / 60, owner, 0, true)
    expect(pet.root.position.y).toBe(-12)
    pet.dispose()
  })
})

for (const kind of GROUND_KINDS)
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

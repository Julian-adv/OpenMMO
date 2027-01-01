import { existsSync } from 'node:fs'
import * as THREE from 'three'
import { afterEach, expect, it, vi } from 'vitest'
import { PET_KINDS } from '../network/networkTypes'
import { preparePetSurface } from './petModel'

afterEach(() => vi.restoreAllMocks())

function model() {
  const scene = new THREE.Group()
  const features = new THREE.MeshStandardMaterial()
  const coat = new THREE.MeshStandardMaterial({
    map: new THREE.Texture(),
    roughness: 0.87,
  })
  scene.add(
    new THREE.Mesh(undefined, features),
    new THREE.Mesh(undefined, coat)
  )
  return { scene, coat, features }
}

it.each(PET_KINDS)(
  'shares %s surface maps without changing the base colors',
  async (kind) => {
    const { scene, coat, features } = model()
    const color = coat.map
    const load = vi
      .spyOn(THREE.TextureLoader.prototype, 'loadAsync')
      .mockImplementation(async (url) =>
        Object.assign(new THREE.Texture<HTMLImageElement>(), { name: url })
      )
    await Promise.all([
      preparePetSurface(scene, kind),
      preparePetSurface(scene, kind),
    ])
    await preparePetSurface(scene, kind)
    expect(load).toHaveBeenCalledTimes(2)
    for (const [map, type] of [
      [coat.normalMap, 'normal'],
      [coat.roughnessMap, 'ao-roughness'],
    ] as const) {
      const path = `/textures/pets/${kind}-${type}.webp`
      expect(existsSync('public' + path)).toBe(true)
      expect(map?.name).toBe(path)
      expect(map?.flipY).toBe(false)
      expect(map?.colorSpace).toBe(THREE.NoColorSpace)
    }
    expect(coat.map).toBe(color)
    expect(coat.aoMap).toBe(coat.roughnessMap)
    expect(coat.roughness).toBe(1)
    expect(features.normalMap).toBeNull()
    expect(features.roughnessMap).toBeNull()
  }
)

it('keeps the original coat on failure and retries for the next pet', async () => {
  const { scene, coat } = model()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  vi.spyOn(THREE.TextureLoader.prototype, 'loadAsync')
    .mockRejectedValueOnce(new Error('offline'))
    .mockImplementation(async () => new THREE.Texture())
  await preparePetSurface(scene, 'puppy')
  expect(coat.roughness).toBe(0.87)
  expect(coat.roughnessMap).toBeNull()
  expect(coat.normalMap).toBeNull()
  await preparePetSurface(scene, 'puppy')
  expect(coat.normalMap).toBeInstanceOf(THREE.Texture)
})

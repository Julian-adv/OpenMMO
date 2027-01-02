import { Group, MeshStandardMaterial, SkinnedMesh } from 'three'
import { expect, it, vi } from 'vitest'
import { startWildlifeFade } from './model'

it('fades only the new animal and restores the shared coat after half a second', () => {
  const coat = new MeshStandardMaterial()
  const mesh = new SkinnedMesh(undefined, coat)
  const other = new SkinnedMesh(undefined, coat)
  const fade = startWildlifeFade(new Group().add(mesh))!
  const temporary = mesh.material
  const disposed = vi.fn()
  temporary.addEventListener('dispose', disposed)
  expect(temporary.transparent).toBe(true)
  expect(temporary.opacity).toBe(0.25)
  expect(fade.update(0.25)).toBe(false)
  expect(temporary.opacity).toBeCloseTo(0.625)
  expect(other.material.opacity).toBe(1)
  expect(other.material.transparent).toBe(false)
  expect(fade.update(0.25)).toBe(true)
  expect(temporary.opacity).toBe(1)
  fade.dispose()
  expect(mesh.material).toBe(coat)
  expect(disposed).toHaveBeenCalledTimes(1)
})

it('restores the coat when the animal disappears mid-fade', () => {
  const coat = new MeshStandardMaterial()
  const mesh = new SkinnedMesh(undefined, coat)
  const fade = startWildlifeFade(new Group().add(mesh))!
  fade.update(0.1)
  fade.dispose()
  expect(mesh.material).toBe(coat)
})

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import type { BufferGeometry, Mesh } from 'three'
import type { MeshBasicNodeMaterial } from 'three/webgpu'

const ctx = {
  clearRect: vi.fn(),
  fillText: vi.fn(),
  strokeText: vi.fn(),
  measureText: (text: string) => ({ width: text.length * 36 }),
}
let pool: typeof import('./damage-text-pool')

beforeAll(async () => {
  vi.stubGlobal('document', {
    documentElement: {},
    createElement: () => ({ getContext: () => ctx }),
  })
  pool = await import('./damage-text-pool')
})

afterAll(() => vi.unstubAllGlobals())

function meshAt(index: number) {
  return pool.damageTextPool.group.children[index] as Mesh<
    BufferGeometry,
    MeshBasicNodeMaterial
  >
}

describe('floating combat text', () => {
  it('shares an unchanged atlas across hits, healing, coins and localized misses', () => {
    const emitter = new pool.DamageTextEmitter()
    const { texture } = pool.damageTextPool.atlas
    const version = texture.version
    ctx.fillText.mockClear()
    const labels = [
      '9',
      '123!',
      '+25',
      '+1g 20s 30c',
      '빗나감',
      'Miss',
      'ミス',
      '未命中',
    ]
    labels.forEach((text, i) => {
      emitter.spawn(text, '#ff4d4d', 0)
      const { material, geometry } = meshAt(i)
      expect(geometry.index).toBe(meshAt(0).geometry.index)
      expect(material.map).toBe(texture)
      expect(material.color.getHexString()).toBe('ff4d4d')
      expect(geometry.drawRange.count).toBe(text.length * 6)
      const position = geometry.getAttribute('position')
      expect(position.getX(0)).toBeCloseTo(-position.getX(text.length * 4 - 1))
    })
    expect(ctx.fillText).not.toHaveBeenCalled()
    expect(texture.version).toBe(version)
    emitter.dispose()
  })

  it('returns to the atlas after an item name and updates reused digits', () => {
    const emitter = new pool.DamageTextEmitter()
    emitter.spawn('단검', '#a0aec0', 0)
    const { geometry, material } = meshAt(0)
    expect(ctx.fillText).toHaveBeenCalledWith('단검', 256, 64)
    expect(material.map).not.toBe(pool.damageTextPool.atlas.texture)
    expect(geometry.drawRange.count).toBe(6)
    const position = geometry.getAttribute('position')
    expect(position.getX(0)).toBe(-1)
    expect(position.getX(2)).toBe(1)
    emitter.dispose()

    emitter.spawn('21', '#ffbf47', 0)
    const uv = geometry.getAttribute('uv')
    const first = uv.getX(0)
    expect(material.map).toBe(pool.damageTextPool.atlas.texture)
    emitter.dispose()
    emitter.spawn('12', '#48bb78', 0)
    expect(uv.getX(0)).not.toBe(first)
    expect(uv.getX(4)).toBe(first)
    expect(material.color.getHexString()).toBe('48bb78')
    emitter.dispose()
  })
})

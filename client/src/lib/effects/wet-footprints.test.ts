import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import type { InstancedMesh } from 'three'

let module: typeof import('./wet-footprints')

beforeAll(async () => {
  const ctx = { beginPath: vi.fn(), ellipse: vi.fn(), fill: vi.fn() }
  vi.stubGlobal('document', {
    createElement: () => ({ getContext: () => ctx }),
  })
  module = await import('./wet-footprints')
})

afterAll(() => vi.unstubAllGlobals())

describe('WetFootprints', () => {
  it('shows a print only while its own dungeon depth is viewed', () => {
    const prints = new module.WetFootprints()
    const mesh = prints.group.children[0] as InstancedMesh
    const opacity = mesh.geometry.getAttribute('aFootprintOpacity')
    const shown = (depth: number) => {
      prints.update(0.01, depth)
      return [opacity.getX(0) > 0, opacity.getX(1) > 0]
    }

    prints.emit(0, 1, 0, 0, 1, 1, 0.9)
    prints.emit(0, -3, 0, 0, 1, -1, 0.9, false, 1)

    expect(shown(0)).toEqual([true, false])
    expect(shown(1)).toEqual([false, true])
    expect(shown(2)).toEqual([false, false])
    expect(shown(0)).toEqual([true, false])
    prints.dispose()
  })
})

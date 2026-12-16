import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { describe, expect, it } from 'vitest'
import { releaseGLTFParser } from './gltfCache'

describe('releaseGLTFParser', () => {
  it('replaces the parser to drop raw GLB chunks while keeping associations', () => {
    const mesh = new THREE.Mesh()
    const associations = new Map([[mesh, { meshes: 0, primitives: 0 }]])
    const originalParser = {
      associations,
      extensions: {
        KHR_binary_glTF: { body: new ArrayBuffer(1024), content: '{}' },
      },
      json: { buffers: [{ byteLength: 1024 }] },
    }
    const gltf = { parser: originalParser } as unknown as GLTF

    releaseGLTFParser(gltf)

    expect(gltf.parser).not.toBe(originalParser)
    expect(gltf.parser.associations).toBe(associations)
    expect(gltf.parser.associations.get(mesh)).toEqual({
      meshes: 0,
      primitives: 0,
    })
    expect('extensions' in gltf.parser).toBe(false)
    expect('json' in gltf.parser).toBe(false)
  })

  it('is a no-op when parser is missing', () => {
    expect(() => releaseGLTFParser({} as GLTF)).not.toThrow()
  })
})

import assert from 'node:assert/strict'
import { renameSync, writeFileSync } from 'node:fs'
import { NodeIO, PropertyType, VertexLayout } from '@gltf-transform/core'
import { ALL_EXTENSIONS } from '@gltf-transform/extensions'
import { prune } from '@gltf-transform/functions'
import * as THREE from '../client/node_modules/three/build/three.module.js'
import { headlessThree } from './lib/headless-three.mjs'
import { femaleSeated } from './lib/female-seated.mjs'

const basePath = 'assets/modular_human_female_01/rig_v1/female-base.glb'

const { server, load } = await headlessThree()
try {
  const io = new NodeIO().registerExtensions(ALL_EXTENSIONS).setVertexLayout(VertexLayout.SEPARATE)
  const doc = await io.read(basePath)
  const base = await load(basePath)
  const clip = await femaleSeated(base.scene, { server, load })
  const root = doc.getRoot()
  const buffer = root.listBuffers()[0]
  const nodes = new Map(root.listNodes().map(node => [THREE.PropertyBinding.sanitizeNodeName(node.getName()), node]))

  const existing = root.listAnimations().find(a => a.getName() === 'sit_idle')
  assert.ok(existing, 'sit_idle missing from female-base.glb')
  for (const channel of existing.listChannels()) channel.dispose()
  for (const sampler of existing.listSamplers()) sampler.dispose()

  const toFloat32 = data => (data instanceof Float32Array ? data : new Float32Array(data))
  const accessor = (type, data) => doc.createAccessor().setType(type).setArray(toFloat32(data)).setBuffer(buffer)
  const inputs = new Map()
  const getInput = times => {
    const arr = toFloat32(times)
    const key = Buffer.from(arr.buffer, arr.byteOffset, arr.byteLength).toString('base64')
    if (!inputs.has(key)) inputs.set(key, accessor('SCALAR', arr))
    return inputs.get(key)
  }

  for (const track of clip.tracks) {
    const [name, property] = track.name.split('.')
    const targetPath = { quaternion: 'rotation', position: 'translation' }[property]
    const node = nodes.get(name)
    assert.ok(node && targetPath, track.name)
    const output = accessor(targetPath === 'rotation' ? 'VEC4' : 'VEC3', track.values)
    const sampler = doc.createAnimationSampler().setInterpolation('LINEAR').setInput(getInput(track.times)).setOutput(output)
    existing.addSampler(sampler)
    existing.addChannel(doc.createAnimationChannel().setTargetNode(node).setTargetPath(targetPath).setSampler(sampler))
  }

  await doc.transform(prune({ propertyTypes: [PropertyType.ACCESSOR], keepAttributes: true, keepIndices: true }))
  writeFileSync(`${basePath}.tmp`, await io.writeBinary(doc))
  renameSync(`${basePath}.tmp`, basePath)
  console.log(`Updated sit_idle in ${basePath}: ${clip.tracks.length} tracks, ${clip.duration.toFixed(2)}s`)
} finally {
  await server.close()
}

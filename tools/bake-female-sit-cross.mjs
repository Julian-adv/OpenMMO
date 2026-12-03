// Builds client/public/models/characters/modular_female/animations/sit_cross.glb from the
// Blender-exported raw pack, baking femaleBoots and shared_heel companion tracks.
import assert from 'node:assert/strict'
import { renameSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { NodeIO, PropertyType, VertexLayout } from '@gltf-transform/core'
import { ALL_EXTENSIONS, EXTMeshoptCompression } from '@gltf-transform/extensions'
import { dedup, prune } from '@gltf-transform/functions'
import { MeshoptDecoder, MeshoptEncoder } from 'meshoptimizer'
import * as THREE from '../client/node_modules/three/build/three.module.js'
import { GLTFExporter } from '../client/node_modules/three/examples/jsm/exporters/GLTFExporter.js'
import { headlessThree } from './lib/headless-three.mjs'

const runtime = 'client/public/models/characters/modular_female'
const rawPath = process.argv[2] ?? join(tmpdir(), 'female_sit_cross_raw.glb')
const output = `${runtime}/animations/sit_cross.glb`
const expectedClips = ['sit_cross_enter', 'sit_cross_idle', 'sit_cross_exit']

globalThis.FileReader = class {
  readAsArrayBuffer(blob) { blob.arrayBuffer().then(result => { this.result = result; this.onloadend?.() }) }
}

await Promise.all([MeshoptEncoder.ready, MeshoptDecoder.ready])
const io = new NodeIO().registerExtensions(ALL_EXTENSIONS)
  .registerDependencies({ 'meshopt.encoder': MeshoptEncoder, 'meshopt.decoder': MeshoptDecoder })

const { server, load } = await headlessThree({ meshopt: true })
try {
  const female = await server.ssrLoadModule('/src/lib/utils/femaleCharacter.ts')
  const { bakeFemaleClips } = await server.ssrLoadModule('/src/lib/utils/female-clip-bake.ts')

  const partNames = [...new Set([...female.FEMALE_PARTS, ...female.FEMALE_BOOTS_PARTS])]
  const [base, ...parts] = await Promise.all(['base', ...partNames].map(name => load(`${runtime}/${name}.glb`)))
  const sharedGround = 'assets/modular_human_female_01/rig_v1/heel-ground-samples.glb'
  parts.push(await load(sharedGround))
  partNames.push(female.SHARED_HEEL_GROUND)

  const assembled = female.assembleFemaleCharacter(base, parts, partNames)
  const rawGltf = await load(rawPath)
  const rawByName = new Map(rawGltf.animations.map(clip => [clip.name, clip]))

  // Match the exact track set of social.glb's sit_idle (strip scale/unused tracks if exported).
  const socialGltf = await load(`${runtime}/animations/social.glb`)
  const sitIdle = socialGltf.animations.find(clip => clip.name === 'sit_idle')
  assert.ok(sitIdle, 'sit_idle missing from social.glb')
  const allowedTracks = new Set(sitIdle.tracks.map(track => track.name))

  const rawClips = expectedClips.map(name => {
    const src = rawByName.get(name)
    assert.ok(src, `Missing clip in raw GLB: ${name}`)
    const tracks = src.tracks.filter(track => allowedTracks.has(track.name))
    assert.equal(tracks.length, allowedTracks.size, `${name}: expected ${allowedTracks.size} tracks, got ${tracks.length}`)
    return new THREE.AnimationClip(name, src.duration, tracks)
  })

  // Export clean skeleton-only base GLB with the 3 raw clips, then attach boots companions.
  const skeletonScene = base.scene.clone(true)
  const meshes = []
  skeletonScene.traverse(node => { if (node.isMesh) meshes.push(node) })
  for (const mesh of meshes) mesh.removeFromParent()

  const bytes = await new GLTFExporter().parseAsync(skeletonScene, { binary: true, animations: rawClips })
  const doc = await io.readBinary(new Uint8Array(bytes))

  // Empty grip map: seated clips do not use sword grip.
  const bakes = bakeFemaleClips(assembled, rawClips, {})
  const root = doc.getRoot()
  const buffer = root.listBuffers()[0]
  const nodes = new Map(root.listNodes().map(node => [THREE.PropertyBinding.sanitizeNodeName(node.getName()), node]))
  const accessor = (type, array) => doc.createAccessor().setType(type).setArray(array).setBuffer(buffer)
  const animations = root.listAnimations()
  assert.deepEqual(animations.map(a => a.getName()), bakes.map(b => b.name))

  for (const [i, animation] of animations.entries()) {
    const channel = track => {
      const [name, property] = track.name.split('.')
      const target = { quaternion: 'rotation', position: 'translation' }[property]
      const node = nodes.get(name)
      assert.ok(node && target, track.name)
      return { node, target, found: animation.listChannels().find(c => c.getTargetNode() === node && c.getTargetPath() === target) }
    }
    for (const [boots, tracks] of Object.entries(bakes[i].boots)) {
      const companion = doc.createAnimation(female.femaleBootsClipName(animation.getName(), boots))
      for (const track of tracks) {
        const { node, target, found } = channel(track)
        assert.ok(found, track.name)
        const bare = found.getSampler()
        const sampler = doc.createAnimationSampler().setInterpolation(bare.getInterpolation())
          .setInput(bare.getInput()).setOutput(accessor(bare.getOutput().getType(), new Float32Array(track.values)))
        companion.addSampler(sampler).addChannel(doc.createAnimationChannel().setTargetNode(node).setTargetPath(target).setSampler(sampler))
      }
    }
  }

  await doc.transform(dedup())
  await doc.transform(prune({ propertyTypes: [PropertyType.MATERIAL, PropertyType.TEXTURE, PropertyType.ACCESSOR], keepAttributes: true, keepIndices: true }))
  doc.createExtension(EXTMeshoptCompression).setRequired(true)
    .setEncoderOptions({ method: EXTMeshoptCompression.EncoderMethod.QUANTIZE })
  io.setVertexLayout(VertexLayout.SEPARATE)
  writeFileSync(`${output}.tmp`, await io.writeBinary(doc))
  renameSync(`${output}.tmp`, output)

  // Verify continuity of Hips.position lift against sit_idle|femaleBoots:shared_heel.
  const built = await load(output)
  const sitIdleShared = socialGltf.animations.find(c => c.name === 'sit_idle|femaleBoots:shared_heel')
  const enterShared = built.animations.find(c => c.name === 'sit_cross_enter|femaleBoots:shared_heel')
  const idleShared = built.animations.find(c => c.name === 'sit_cross_idle|femaleBoots:shared_heel')
  const y0Sit = sitIdleShared.tracks.find(t => t.name === 'Hips.position').values[1]
  const y0Enter = enterShared.tracks.find(t => t.name === 'Hips.position').values[1]
  const y0Idle = idleShared.tracks.find(t => t.name === 'Hips.position').values[1]
  console.log(`${output}: ${built.animations.length} clips`)
  console.log(`Hips.y (shared_heel): sit_idle=${y0Sit.toFixed(4)} sit_cross_enter[0]=${y0Enter.toFixed(4)} sit_cross_idle[0]=${y0Idle.toFixed(4)}`)
} finally {
  await server.close()
}

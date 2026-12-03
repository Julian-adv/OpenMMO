// Counts skirt vertices that end up inside the legs while seated or running, for skirts that lift off leg colliders.
import assert from 'node:assert/strict'
import { AnimationMixer, BufferAttribute, Vector3 } from '../client/node_modules/three/build/three.module.js'
import { clone } from '../client/node_modules/three/examples/jsm/utils/SkeletonUtils.js'
import { headlessThree } from './lib/headless-three.mjs'

const runtime = 'client/public/models/characters/modular_female'
const clips = { social: { sit_idle: 5 }, locomotion: { walk: 8, run: 8 } }
// Vertices deeper than this behind the leg skin count as poking through.
const DEPTH_M = 0.005
const limits = { sit_idle: { inside: 40, deep: 6 }, walk: { inside: 160, deep: 50 }, run: { inside: 150, deep: 20 } }

const { server, load } = await headlessThree()
try {
  const { bindModularPart } = await server.ssrLoadModule('/src/lib/utils/modularCharacter.ts')
  const { updatePeltPhysics, resetPeltPhysics } = await server.ssrLoadModule('/src/lib/effects/pelt-rig.ts')
  const { FEMALE_SEATED_SKIRTS: outfits } = await server.ssrLoadModule('/src/lib/utils/femaleCharacter.ts')
  const base = await load(`${runtime}/base.glb`)
  const animations = {}
  for (const pack of Object.keys(clips)) animations[pack] = (await load(`${runtime}/animations/${pack}.glb`)).animations
  const report = {}
  for (const outfit of outfits) {
    const body = clone(base.scene)
    const skin = []
    body.traverse(object => { if (object.isSkinnedMesh) skin.push(object) })
    // Stockings sit on top of the skin, so their surface counts as the leg too.
    skin.push(...bindModularPart(body, (await load(`${runtime}/${outfit}_boots.glb`)).scene))
    const skirt = bindModularPart(body, (await load(`${runtime}/${outfit}_bottom.glb`)).scene)
    assert.ok(skirt.some(mesh => mesh.userData.robe_physics?.colliders), outfit)
    const posed = mesh => {
      mesh.skeleton.update()
      const count = mesh.geometry.attributes.position.count, values = new Float32Array(count * 3), v = new Vector3()
      for (let i = 0; i < count; i++) mesh.getVertexPosition(i, v).applyMatrix4(mesh.matrixWorld).toArray(values, i * 3)
      return values
    }
    report[outfit] = {}
    for (const [pack, names] of Object.entries(clips))
      for (const [name, samples] of Object.entries(names)) {
        const clip = animations[pack].find(c => c.name === name)
        assert.ok(clip, name)
        const mixer = new AnimationMixer(body)
        mixer.clipAction(clip).play()
        let inside = 0, deep = 0
        for (let s = 0; s < samples; s++) {
          mixer.setTime(clip.duration * (s + 0.5) / samples)
          body.updateMatrixWorld(true)
          resetPeltPhysics(body)
          updatePeltPhysics(body, 1 / 30)
          const leg = [], normal = []
          for (const mesh of skin) {
            const names = mesh.skeleton.bones.map(bone => bone.name)
            const { skinIndex, skinWeight } = mesh.geometry.attributes
            const geometry = mesh.geometry.clone()
            geometry.setAttribute('position', new BufferAttribute(posed(mesh), 3))
            geometry.computeVertexNormals()
            const { position, normal: normals } = geometry.attributes
            for (let i = 0; i < position.count; i++) {
              let weight = 0
              for (let k = 0; k < 4; k++)
                if (/(UpLeg|Leg)$/.test(names[skinIndex.getComponent(i, k)])) weight += skinWeight.getComponent(i, k)
              if (weight < 0.6) continue
              leg.push(new Vector3().fromBufferAttribute(position, i))
              normal.push(new Vector3().fromBufferAttribute(normals, i))
            }
            geometry.dispose()
          }
          const p = new Vector3()
          for (const mesh of skirt) {
            const values = posed(mesh)
            for (let i = 0; i < values.length / 3; i++) {
              p.fromArray(values, i * 3)
              let best = Infinity, nearest = -1
              for (let j = 0; j < leg.length; j++) {
                const d = leg[j].distanceToSquared(p)
                if (d < best) { best = d; nearest = j }
              }
              if (best > 0.04 ** 2) continue
              const depth = -p.clone().sub(leg[nearest]).dot(normal[nearest])
              if (depth > DEPTH_M) inside++
              if (depth > 0.02) deep++
            }
          }
        }
        mixer.stopAllAction()
        report[outfit][name] = { samples, inside, deeper_than_2cm: deep }
      }
  }
  console.log(JSON.stringify(report, null, 1))
  for (const [outfit, clipsReport] of Object.entries(report))
    for (const [name, { inside, deeper_than_2cm }] of Object.entries(clipsReport)) {
      assert.ok(inside <= limits[name].inside, `${outfit} ${name}: ${inside} skirt vertices inside the legs`)
      assert.ok(deeper_than_2cm <= limits[name].deep, `${outfit} ${name}: ${deeper_than_2cm} vertices deeper than 2 cm`)
    }
} finally {
  await server.close()
}

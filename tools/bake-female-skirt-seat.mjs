// Bakes seated clips whose hands rest on top of each lifting skirt instead of sinking into it.
// Only the arms change; the pack ships the social pack's boots companions under the new names.
import assert from 'node:assert/strict'
import { renameSync, writeFileSync } from 'node:fs'
import { NodeIO } from '@gltf-transform/core'
import { ALL_EXTENSIONS } from '@gltf-transform/extensions'
import { dedup } from '@gltf-transform/functions'
import * as THREE from '../client/node_modules/three/build/three.module.js'
import { GLTFExporter } from '../client/node_modules/three/examples/jsm/exporters/GLTFExporter.js'
import { clone } from '../client/node_modules/three/examples/jsm/utils/SkeletonUtils.js'
import { headlessThree } from './lib/headless-three.mjs'
import { solveLimb } from './lib/female-seated.mjs'

const runtime = 'client/public/models/characters/modular_female'
const output = `${runtime}/animations/sit_skirt.glb`
const clipNames = process.env.CLIPS?.split(',') ?? ['stand_to_sit', 'sit_idle', 'sit_talk', 'sit_to_stand']
const CLEARANCE_M = +(process.env.CLEARANCE_M ?? -0.02)
const CONTACT_PERCENTILE = +(process.env.CONTACT_PERCENTILE ?? 0.05)
// How far the hand turns with the raised forearm instead of keeping its world angle.
const WRIST_FOLLOW = +(process.env.WRIST_FOLLOW ?? 1)
const CELL_M = 0.02
// Hands count as resting on the lap within this height of the thigh, and only skirt layers this close
// above the thigh are what they rest on; a flare overhead is not.
const LAP_M = 0.1
const LAYER_M = 0.12

globalThis.FileReader = class {
  readAsArrayBuffer(blob) { blob.arrayBuffer().then(result => { this.result = result; this.onloadend?.() }) }
}
const { server, load } = await headlessThree()
try {
  const { bindModularPart } = await server.ssrLoadModule('/src/lib/utils/modularCharacter.ts')
  const { updatePeltPhysics, resetPeltPhysics } = await server.ssrLoadModule('/src/lib/effects/pelt-rig.ts')
  const { FEMALE_SEATED_SKIRTS, femaleSeatedSkirtClipName } = await server.ssrLoadModule('/src/lib/utils/femaleCharacter.ts')
  const { femaleBootsClipName, SHARED_HEEL_GROUND } = await server.ssrLoadModule('/src/lib/utils/femaleCharacter.ts')
  const base = await load(`${runtime}/base.glb`)
  const social = (await load(`${runtime}/animations/social.glb`)).animations
  const byName = new Map(social.map(clip => [clip.name, clip]))
  const animations = []
  for (const style of process.env.STYLES?.split(',') ?? FEMALE_SEATED_SKIRTS) {
    const root = clone(base.scene)
    const skin = []
    root.traverse(node => { if (node.isSkinnedMesh) skin.push(node) })
    const body = skin[0]
    const skirt = bindModularPart(root, (await load(`${runtime}/${style}_bottom.glb`)).scene)
    bindModularPart(root, (await load(`${runtime}/${style}_boots.glb`)).scene)
    let gloves = []
    try { gloves = bindModularPart(root, (await load(`${runtime}/${style}_gloves.glb`)).scene) } catch { gloves = [] }
    const handPoints = side => [body, ...gloves].map(mesh => {
      const names = mesh.skeleton.bones.map(bone => bone.name)
      const { skinIndex, skinWeight } = mesh.geometry.attributes
      const ids = []
      for (let i = 0; i < skinIndex.count; i += 2) {
        let weight = 0
        for (let k = 0; k < 4; k++) if (names[skinIndex.getComponent(i, k)]?.startsWith(`${side}Hand`)) weight += skinWeight.getComponent(i, k)
        if (weight > 0.5) ids.push(i)
      }
      return { mesh, ids }
    })
    const sides = ['Left', 'Right'].map(side => ({
      side, points: handPoints(side),
      arm: root.getObjectByName(`${side}Arm`), forearm: root.getObjectByName(`${side}ForeArm`), hand: root.getObjectByName(`${side}Hand`),
    }))
    const changed = sides.flatMap(s => [s.arm, s.forearm, s.hand])
    const used = [...new Set(body.geometry.index.array)]
    const rest = i => new THREE.Vector3().fromBufferAttribute(body.geometry.attributes.position, i)
    const bones = body.skeleton.bones.map(bone => bone.name)
    const { skinIndex, skinWeight } = body.geometry.attributes
    const onLegs = i => {
      let weight = 0
      for (let k = 0; k < 4; k++) if (/UpLeg$|^Hips$/.test(bones[skinIndex.getComponent(i, k)])) weight += skinWeight.getComponent(i, k)
      return weight > 0.5
    }
    const legVertices = new Set(used.filter(i => rest(i).y < 1.008 && onLegs(i)))
    const legFaces = []
    for (let i = 0; i < body.geometry.index.array.length; i += 3) {
      const face = Array.from(body.geometry.index.array.slice(i, i + 3))
      if (face.every(index => legVertices.has(index))) legFaces.push(face)
    }
    for (const name of clipNames) {
      const bare = byName.get(name)
      const heel = byName.get(femaleBootsClipName(name, 'boots'))
      const shared = byName.get(femaleBootsClipName(name, SHARED_HEEL_GROUND))
      assert.ok(bare && heel && shared, name)
      // The skirts are worn with heels: foot tracks from the boots variant, hips from the shared heel ground.
      const overrides = new Map([...heel.tracks, ...shared.tracks].map(track => [track.name, track]))
      const posed = new THREE.AnimationClip(name, bare.duration, bare.tracks.map(track => overrides.get(track.name) ?? track))
      const mixer = new THREE.AnimationMixer(root)
      mixer.clipAction(posed).play()
      const times = Array.from(bare.tracks.find(track => track.name === 'LeftArm.quaternion').times)
      const values = new Map(changed.map(bone => [bone.name, []]))
      let lifted = 0
      for (const time of times) {
        mixer.setTime(time)
        root.updateMatrixWorld(true)
        resetPeltPhysics(root)
        updatePeltPhysics(root, 1 / 30)
        const point = new THREE.Vector3()
        const surface = faces => {
          const grid = new Map()
          for (const [a, b, c] of faces) {
            const minX = Math.min(a.x, b.x, c.x), maxX = Math.max(a.x, b.x, c.x), minZ = Math.min(a.z, b.z, c.z), maxZ = Math.max(a.z, b.z, c.z)
            for (let x = Math.floor(minX / CELL_M); x <= Math.floor(maxX / CELL_M); x++)
              for (let z = Math.floor(minZ / CELL_M); z <= Math.floor(maxZ / CELL_M); z++) {
                const key = `${x},${z}`
                if (!grid.has(key)) grid.set(key, [])
                grid.get(key).push([a, b, c])
              }
          }
          // Heights of the surface straight above or below p, highest first.
          return p => {
            const heights = []
            for (const [a, b, c] of grid.get(`${Math.floor(p.x / CELL_M)},${Math.floor(p.z / CELL_M)}`) ?? []) {
              const denominator = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z)
              if (Math.abs(denominator) < 1e-10) continue
              const u = ((b.z - c.z) * (p.x - c.x) + (c.x - b.x) * (p.z - c.z)) / denominator
              const v = ((c.z - a.z) * (p.x - c.x) + (a.x - c.x) * (p.z - c.z)) / denominator
              if (u >= 0 && v >= 0 && u + v <= 1) heights.push(u * a.y + v * b.y + (1 - u - v) * c.y)
            }
            return heights.sort((x, y) => y - x)
          }
        }
        const posed = mesh => {
          mesh.skeleton.update()
          const count = mesh.geometry.attributes.position.count
          return Array.from({ length: count }, (_, i) => mesh.getVertexPosition(i, new THREE.Vector3()).applyMatrix4(mesh.matrixWorld))
        }
        const skirtAt = surface(skirt.flatMap(mesh => {
          const at = posed(mesh), index = mesh.geometry.index.array, faces = []
          for (let i = 0; i < index.length; i += 3) faces.push([at[index[i]], at[index[i + 1]], at[index[i + 2]]])
          return faces
        }))
        const bodyAt = posed(body)
        const legAt = surface(legFaces.map(face => face.map(i => bodyAt[i])))
        // A low percentile, not the minimum, so a fingertip may press into the cloth while the palm rests on it.
        const clearance = s => {
          const gaps = []
          for (const { mesh, ids } of s.points) {
            mesh.skeleton.update()
            for (const i of ids) {
              mesh.getVertexPosition(i, point).applyMatrix4(mesh.matrixWorld)
              const leg = legAt(point)[0]
              // Fingers curled down the side of the thigh stay under the skirt like the thigh itself.
              if (leg === undefined || point.y - leg > LAP_M || point.y < leg) continue
              const layer = skirtAt(point).find(height => height <= leg + LAYER_M)
              if (layer !== undefined && layer > leg) gaps.push(point.y - layer)
            }
          }
          if (!gaps.length) return Infinity
          gaps.sort((a, b) => a - b)
          return gaps[Math.floor(gaps.length * CONTACT_PERCENTILE)]
        }
        for (const s of sides) {
          const rotation = s.hand.getWorldQuaternion(new THREE.Quaternion())
          // The wrist keeps the shared clip's bend, so the hand turns with the raised forearm.
          const wrist = s.hand.quaternion.clone()
          const target = s.hand.getWorldPosition(new THREE.Vector3())
          const pole = s.forearm.getWorldPosition(new THREE.Vector3())
          const start = target.y
          for (let iteration = 0; iteration < 4; iteration++) {
            const gap = clearance(s)
            if (gap >= CLEARANCE_M - 0.001) break
            target.y += CLEARANCE_M - gap
            solveLimb(s.arm, s.forearm, s.hand, target, pole, rotation)
            s.hand.quaternion.slerp(wrist, WRIST_FOLLOW)
            root.updateMatrixWorld(true)
          }
          lifted = Math.max(lifted, target.y - start)
        }
        for (const bone of changed) values.get(bone.name).push(...bone.quaternion.toArray())
      }
      mixer.stopAllAction()
      mixer.uncacheRoot(root)
      const replaced = new Set(changed.map(bone => `${bone.name}.quaternion`))
      const tracks = bare.tracks.filter(track => !replaced.has(track.name))
        .concat(changed.map(bone => new THREE.QuaternionKeyframeTrack(`${bone.name}.quaternion`, times, values.get(bone.name))))
      const renamed = femaleSeatedSkirtClipName(name, style)
      animations.push(new THREE.AnimationClip(renamed, bare.duration, tracks))
      for (const companion of [heel, shared]) {
        const copy = companion.clone()
        copy.name = companion.name.replace(name, renamed)
        animations.push(copy)
      }
      console.log(`${renamed}: ${times.length} frames, hands raised up to ${(lifted * 100).toFixed(1)} cm`)
    }
  }
  const scene = base.scene.clone(true)
  const meshes = []
  scene.traverse(node => { if (node.isMesh) meshes.push(node) })
  for (const mesh of meshes) mesh.removeFromParent()
  const bytes = await new GLTFExporter().parseAsync(scene, { binary: true, animations })
  const io = new NodeIO().registerExtensions(ALL_EXTENSIONS)
  const doc = await io.readBinary(new Uint8Array(bytes))
  await doc.transform(dedup())
  writeFileSync(`${output}.tmp`, await io.writeBinary(doc))
  renameSync(`${output}.tmp`, output)
  console.log(`${output}: ${animations.length} clips`)
} finally {
  await server.close()
}

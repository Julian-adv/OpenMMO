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
const clipNames = process.env.CLIPS?.split(',') ?? [
  'stand_to_sit', 'sit_idle', 'sit_talk', 'sit_to_stand',
  'sit_cross_enter', 'sit_cross_idle', 'sit_cross_exit',
]
// Standing idles for wide skirts fold the hands lightly in front of the upper apron.
const standingIdleNames = process.env.IDLE_CLIPS?.split(',') ?? [
  'idle1', 'idle2', 'idle3', 'idle4', 'idle5',
  'stand_pose2', 'stand_pose3', 'stand_pose4', 'weight_shift', 'yawn',
]
const IDLE_CLEARANCE_M = 0.008
const APRON_CELL_Y = 0.018
const APRON_CELL_LAT = 0.025
// The hand rests this far into the skirt top, measured at a low percentile of its points.
const CLEARANCE_M = -0.02
const CONTACT_PERCENTILE = 0.05
const CELL_M = 0.02
// Hands count as resting on the lap within this height of the thigh, and only skirt layers this close
// above the thigh are what they rest on; a flare overhead is not.
const LAP_M = 0.1
const LAYER_M = 0.12

// Heights of a triangle soup straight above or below a point, highest first.
function surface(faces) {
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

function posedVertices(mesh) {
  mesh.skeleton.update()
  const count = mesh.geometry.attributes.position.count
  return Array.from({ length: count }, (_, i) => mesh.getVertexPosition(i, new THREE.Vector3()).applyMatrix4(mesh.matrixWorld))
}

globalThis.FileReader = class {
  readAsArrayBuffer(blob) { blob.arrayBuffer().then(result => { this.result = result; this.onloadend?.() }) }
}
const { server, load } = await headlessThree()
try {
  const { bindModularPart } = await server.ssrLoadModule('/src/lib/utils/modularCharacter.ts')
  const { updatePeltPhysics, resetPeltPhysics } = await server.ssrLoadModule('/src/lib/effects/pelt-rig.ts')
  const {
    FEMALE_SEATED_SKIRTS, FEMALE_STANDING_IDLE_SKIRTS,
    femaleSeatedSkirtClipName, femaleBootsClipName, SHARED_HEEL_GROUND,
  } = await server.ssrLoadModule('/src/lib/utils/femaleCharacter.ts')
  const standingIdleSkirts = new Set(FEMALE_STANDING_IDLE_SKIRTS)
  const base = await load(`${runtime}/base.glb`)
  const locomotion = (await load(`${runtime}/animations/locomotion.glb`)).animations
  const social = (await load(`${runtime}/animations/social.glb`)).animations
  const cross = (await load(`${runtime}/animations/sit_cross.glb`)).animations
  const byName = new Map([...locomotion, ...social, ...cross].map(clip => [clip.name, clip]))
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
    const bakeClip = (name, trackedBones, onFrame) => {
      const bare = byName.get(name)
      const heel = byName.get(femaleBootsClipName(name, 'boots'))
      const shared = byName.get(femaleBootsClipName(name, SHARED_HEEL_GROUND))
      assert.ok(bare && heel && shared, name)
      // The skirts are worn with heels: foot tracks from the boots variant, hips from the shared heel ground.
      const overrides = new Map([...heel.tracks, ...shared.tracks].map(track => [track.name, track]))
      const worn = new THREE.AnimationClip(name, bare.duration, bare.tracks.map(track => overrides.get(track.name) ?? track))
      const mixer = new THREE.AnimationMixer(root)
      mixer.clipAction(worn).play()
      const times = Array.from(bare.tracks.find(track => track.name === 'LeftArm.quaternion').times)
      const values = new Map(trackedBones.map(bone => [bone.name, []]))
      for (const time of times) {
        mixer.setTime(time)
        root.updateMatrixWorld(true)
        resetPeltPhysics(root)
        updatePeltPhysics(root, 1 / 30)
        onFrame()
        for (const bone of trackedBones) {
          const q = bone.quaternion
          values.get(bone.name).push(q.x, q.y, q.z, q.w)
        }
      }
      mixer.stopAllAction()
      mixer.uncacheRoot(root)
      const replaced = new Set(trackedBones.map(bone => `${bone.name}.quaternion`))
      const tracks = bare.tracks.filter(track => !replaced.has(track.name))
        .concat(trackedBones.map(bone => new THREE.QuaternionKeyframeTrack(`${bone.name}.quaternion`, times, values.get(bone.name))))
      const renamed = femaleSeatedSkirtClipName(name, style)
      animations.push(new THREE.AnimationClip(renamed, bare.duration, tracks))
      for (const companion of [heel, shared]) {
        const copy = companion.clone()
        copy.name = companion.name.replace(name, renamed)
        animations.push(copy)
      }
      return { renamed, frames: times.length }
    }
    for (const name of clipNames) {
      let lifted = 0
      const point = new THREE.Vector3()
      const { renamed, frames } = bakeClip(name, changed, () => {
        const skirtAt = surface(skirt.flatMap(mesh => {
          const at = posedVertices(mesh), index = mesh.geometry.index.array, faces = []
          for (let i = 0; i < index.length; i += 3) faces.push([at[index[i]], at[index[i + 1]], at[index[i + 2]]])
          return faces
        }))
        const bodyAt = posedVertices(body)
        const legAt = surface(legFaces.map(face => face.map(i => bodyAt[i])))
        // A low percentile, not the minimum, so a fingertip may press into the cloth while the palm rests on it.
        const clearance = s => {
          const gaps = []
          for (const { mesh, ids } of s.points) {
            if (!ids.length) continue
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
            s.hand.quaternion.copy(wrist)
            root.updateMatrixWorld(true)
          }
          lifted = Math.max(lifted, target.y - start)
        }
      })
      console.log(`${renamed}: ${frames} frames, hands raised up to ${(lifted * 100).toFixed(1)} cm`)
    }
    if (standingIdleSkirts.has(style)) {
      const hips = root.getObjectByName('Hips')
      const up = new THREE.Vector3(0, 1, 0)
      const fingerSuffixes = [
        'HandIndex1', 'HandIndex2', 'HandIndex3',
        'HandMiddle1', 'HandMiddle2', 'HandMiddle3',
        'HandRing1', 'HandRing2', 'HandRing3',
        'HandPinky1', 'HandPinky2', 'HandPinky3',
        'HandThumb1', 'HandThumb2', 'HandThumb3',
      ]
      const fingersBySide = new Map(sides.map(s => {
        const sign = s.side === 'Left' ? 1 : -1
        const entries = []
        for (const suf of fingerSuffixes) {
          const boneName = `${s.side}${suf}`
          const bone = root.getObjectByName(boneName)
          const restBone = base.scene.getObjectByName(boneName)
          if (!bone || !restBone) continue
          const curlDeg = suf.includes('Thumb')
            ? (suf.endsWith('1') ? 16 : suf.endsWith('2') ? 14 : 8)
            : s.side === 'Left'
              ? (suf.endsWith('1') ? 22 : suf.endsWith('2') ? 26 : 16)
              : (suf.endsWith('1') ? 26 : suf.endsWith('2') ? 30 : 18)
          // Left +X points toward pinky; Right +X points toward index.
          let splayDeg = 0
          if (suf.endsWith('1')) {
            if (suf.includes('Index')) splayDeg = -sign * 8
            else if (suf.includes('Ring')) splayDeg = sign * 6
            else if (suf.includes('Pinky')) splayDeg = sign * 13
            else if (suf.includes('Thumb')) splayDeg = -sign * 14
          }
          const delta = new THREE.Quaternion().setFromEuler(
            new THREE.Euler(THREE.MathUtils.degToRad(curlDeg), 0, THREE.MathUtils.degToRad(splayDeg), 'XYZ')
          )
          entries.push({ bone, soft: restBone.quaternion.clone().multiply(delta) })
        }
        return [s.side, entries]
      }))
      const idleChanged = [...changed, ...[...fingersBySide.values()].flat().map(entry => entry.bone)]
      const scratchPt = new THREE.Vector3()
      const scratchRel = new THREE.Vector3()
      const scratchHandPos = new THREE.Vector3()
      const scratchElbowPos = new THREE.Vector3()
      const scratchForearm = new THREE.Vector3()
      const scratchInward = new THREE.Vector3()
      const scratchFinger = new THREE.Vector3()
      const scratchPalm = new THREE.Vector3()
      const scratchSideAxis = new THREE.Vector3()
      const scratchBasis = new THREE.Matrix4()
      const scratchQuat = new THREE.Quaternion()
      const scratchParentQuat = new THREE.Quaternion()
      for (const name of standingIdleNames) {
        let maxShift = 0
        let minClear = Infinity
        const { renamed, frames } = bakeClip(name, idleChanged, () => {
          const hipsPos = hips.getWorldPosition(new THREE.Vector3())
          const leftPos = sides[0].arm.getWorldPosition(new THREE.Vector3())
          const rightPos = sides[1].arm.getWorldPosition(new THREE.Vector3())
          const leftDir = leftPos.clone().sub(rightPos).setY(0).normalize()
          const fwdDir = new THREE.Vector3().crossVectors(leftDir, up).normalize()
          const grid = new Map()
          for (const mesh of skirt) {
            mesh.skeleton.update()
            const count = mesh.geometry.attributes.position.count
            for (let i = 0; i < count; i += 2) {
              mesh.getVertexPosition(i, scratchPt).applyMatrix4(mesh.matrixWorld)
              if (scratchPt.y < 0.90 || scratchPt.y > 1.28) continue
              scratchRel.copy(scratchPt).sub(hipsPos)
              const lat = scratchRel.dot(leftDir)
              const key = `${Math.floor(scratchPt.y / APRON_CELL_Y)},${Math.floor(lat / APRON_CELL_LAT)}`
              let bucket = grid.get(key)
              if (!bucket) { bucket = []; grid.set(key, bucket) }
              bucket.push({ y: scratchPt.y, fwd: scratchRel.dot(fwdDir), lat })
            }
          }
          const apronGap = s => {
            let worst = Infinity
            const checkPoint = p => {
              if (p.y > 1.26 || p.y < 0.90) return
              scratchRel.copy(p).sub(hipsPos)
              const lat = scratchRel.dot(leftDir)
              const fwd = scratchRel.dot(fwdDir)
              const cy = Math.floor(p.y / APRON_CELL_Y)
              const cl = Math.floor(lat / APRON_CELL_LAT)
              let skirtFwd = -Infinity
              for (let dy = -1; dy <= 1; dy++) {
                for (let dl = -1; dl <= 1; dl++) {
                  const bucket = grid.get(`${cy + dy},${cl + dl}`)
                  if (!bucket) continue
                  for (const sp of bucket) {
                    if (Math.abs(sp.y - p.y) > APRON_CELL_Y || Math.abs(sp.lat - lat) > APRON_CELL_LAT) continue
                    if (sp.fwd > skirtFwd) skirtFwd = sp.fwd
                  }
                }
              }
              if (skirtFwd > 0) worst = Math.min(worst, fwd - skirtFwd)
            }
            checkPoint(s.hand.getWorldPosition(scratchHandPos))
            for (const { mesh, ids } of s.points) {
              if (!ids.length) continue
              mesh.skeleton.update()
              for (const i of ids) {
                mesh.getVertexPosition(i, scratchPt).applyMatrix4(mesh.matrixWorld)
                checkPoint(scratchPt)
              }
            }
            return worst
          }
          // Right hand underneath first so Left hand's depth offsets off the resolved Right hand.
          let rightHandFwd = 0.165
          for (const s of [sides[1], sides[0]]) {
            const sign = s.side === 'Left' ? 1 : -1
            const origHandWorld = s.hand.getWorldQuaternion(new THREE.Quaternion())
            const origin = s.arm.getWorldPosition(new THREE.Vector3())
            const elbow = s.forearm.getWorldPosition(new THREE.Vector3())
            const start = s.hand.getWorldPosition(new THREE.Vector3())
            const upperLen = origin.distanceTo(elbow)
            const lowerLen = elbow.distanceTo(start)
            const weight = THREE.MathUtils.smoothstep(1.16 - start.y, 0, 0.12)
            if (weight > 0.001) {
              for (const { bone, soft } of fingersBySide.get(s.side)) bone.quaternion.slerp(soft, weight)
              const folded = hipsPos.clone()
              folded.y = hipsPos.y + (s.side === 'Left' ? 0.120 : 0.114)
              folded.addScaledVector(leftDir, s.side === 'Left' ? 0.112 : -0.106)
              folded.addScaledVector(fwdDir, s.side === 'Left' ? rightHandFwd + 0.016 : 0.165)
              const target = start.clone().lerp(folded, weight)
              const diamondPole = origin.clone()
                .addScaledVector(leftDir, sign * 0.22)
                .addScaledVector(up, -0.24)
                .addScaledVector(fwdDir, -0.52)
              const pole = elbow.clone().lerp(diamondPole, weight)
              const clampTarget = () => {
                scratchRel.copy(target).sub(origin)
                const maxD = upperLen + lowerLen - 0.015
                const minD = Math.abs(upperLen - lowerLen) + 0.02
                const d = scratchRel.length()
                if (d > maxD) target.copy(origin).addScaledVector(scratchRel, maxD / d)
                else if (d < minD) target.copy(origin).addScaledVector(scratchRel, minD / Math.max(d, 1e-6))
              }
              const applyHand = () => {
                clampTarget()
                solveLimb(s.arm, s.forearm, s.hand, target, pole, origHandWorld)
                scratchForearm.copy(s.hand.getWorldPosition(scratchHandPos))
                  .sub(s.forearm.getWorldPosition(scratchElbowPos)).normalize()
                scratchInward.copy(leftDir).multiplyScalar(-sign * 0.92)
                  .addScaledVector(up, -0.34)
                  .addScaledVector(fwdDir, 0.18).normalize()
                scratchFinger.copy(scratchForearm).multiplyScalar(0.65)
                  .addScaledVector(scratchInward, 0.35).normalize()
                scratchPalm.copy(fwdDir).multiplyScalar(-0.72).addScaledVector(up, -0.69)
                scratchPalm.addScaledVector(scratchFinger, -scratchPalm.dot(scratchFinger)).normalize()
                scratchSideAxis.crossVectors(scratchFinger, scratchPalm).normalize()
                scratchBasis.makeBasis(scratchSideAxis, scratchFinger, scratchPalm)
                scratchQuat.copy(origHandWorld).slerp(
                  scratchParentQuat.setFromRotationMatrix(scratchBasis), weight
                )
                s.hand.quaternion.copy(
                  s.hand.parent.getWorldQuaternion(scratchParentQuat).invert().multiply(scratchQuat)
                )
                s.hand.updateMatrixWorld(true)
              }
              applyHand()
              const neededClear = s.side === 'Left' ? IDLE_CLEARANCE_M + 0.012 : IDLE_CLEARANCE_M
              let gap = apronGap(s)
              for (let iteration = 0; iteration < 5 && gap < neededClear - 0.002; iteration++) {
                const push = neededClear - gap
                target.addScaledVector(fwdDir, push * 0.65)
                target.y += push * 0.45
                applyHand()
                gap = apronGap(s)
              }
              if (s.side === 'Right') rightHandFwd = scratchRel.copy(target).sub(hipsPos).dot(fwdDir)
              maxShift = Math.max(maxShift, target.distanceTo(start))
              minClear = Math.min(minClear, gap)
            }
          }
        })
        const clearStr = Number.isFinite(minClear) ? `${(minClear * 100).toFixed(1)} cm` : 'free'
        console.log(`${renamed}: ${frames} frames, hands shifted up to ${(maxShift * 100).toFixed(1)} cm, min skirt clear ${clearStr}`)
      }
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

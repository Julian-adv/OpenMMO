import { readFileSync } from 'node:fs'
import {
  AnimationMixer,
  Vector3,
} from '../../client/node_modules/three/build/three.module.js'
import { GLTFLoader } from '../../client/node_modules/three/examples/jsm/loaders/GLTFLoader.js'
import { readGlb, writeGlb } from './glb.mjs'

const SAMPLES = 240

// These rigs end at the shins. Track the sole vertices in model space.
export async function measureMonsterGait(path, def) {
  const { json, bin } = readGlb(readFileSync(path))
  delete json.images
  delete json.textures
  delete json.materials
  for (const mesh of json.meshes)
    for (const primitive of mesh.primitives) delete primitive.material
  const bytes = writeGlb(json, bin)
  const { scene, animations } = await new GLTFLoader().parseAsync(
    bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
    ''
  )
  const mesh = scene.getObjectByProperty('isSkinnedMesh', true)
  const v = new Vector3()
  const vertex = (i) =>
    mesh.getVertexPosition(i, v).applyMatrix4(mesh.matrixWorld)
  scene.updateMatrixWorld(true)
  const indices = Array.from(
    { length: mesh.geometry.attributes.position.count },
    (_, i) => i
  )
  const heights = indices.map((i) => vertex(i).y)
  const bottom = Math.min(...heights)
  const cutoff = bottom + (Math.max(...heights) - bottom) * 0.05
  const sole = indices.filter((i) => heights[i] < cutoff)
  const mixer = new AnimationMixer(scene)
  const play = (name) => {
    mixer.stopAllAction()
    const clip = animations.find((c) => c.name === name)
    mixer.clipAction(clip).play()
    return clip.duration
  }
  const sample = (t) => {
    mixer.setTime(t)
    scene.updateMatrixWorld(true)
    return sole.map((i) => vertex(i).clone())
  }

  const walk = play(def.animWalk)
  const start = sample(0)
  const end = sample(walk / 2)
  const feet = [-1, 1].map((side) => {
    let travel = 0,
      count = 0
    start.forEach((p, i) => {
      if (side * p.x <= 0) return
      travel += p.z - end[i].z
      count++
    })
    return Math.abs(travel / count)
  })

  // The jog includes flight. Only measure the planted sole's backward speed.
  const dt = play(def.animRun) / SAMPLES
  const frames = Array.from({ length: SAMPLES }, (_, i) => sample(i * dt))
  const contacts = frames.map((points) =>
    points.reduce((best, p, i) => (p.y < points[best].y ? i : best), 0)
  )
  const ground = Math.min(...contacts.map((j, i) => frames[i][j].y))
  const speeds = contacts.map((j, i) => {
    if (frames[i][j].y > ground + 0.04) return
    const before = frames[(i + SAMPLES - 4) % SAMPLES][j]
    const after = frames[(i + 4) % SAMPLES][j]
    return (before.z - after.z) / (8 * dt)
  })
  const planted = speeds.filter((s) => s > 0).sort((a, b) => a - b)
  const step = (feet[0] + feet[1]) / 2
  const run = planted[Math.floor(planted.length / 2)]
  if (!(step > 0 && run > 0)) throw new Error(`Invalid gait in ${path}`)
  const runMps = speeds
    .filter((_, i) => i % 4 === 0)
    .map((s) => +(s > 0 ? s : run).toFixed(3))
  return { stepMeters: +step.toFixed(4), runMps }
}

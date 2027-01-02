import { movementRate } from '../../src/lib/components/game-scene/wildlife/motion'
import { HoofedTurn } from '../../src/lib/components/game-scene/wildlife/hoofedTurn'
import { WolfHowl } from '../../src/lib/components/game-scene/wildlife/wolfHowl'
import { assert, beforeAll, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { clone } from 'three/examples/jsm/utils/SkeletonUtils.js'
import { getMonsterDef } from '../../src/lib/data/monsterDefs'
import {
  monsterClipNames,
  preloadMonsterTypes,
} from '../../src/lib/utils/monsterPreload'
import attackMs from '../../../data/monster_attack_clips.json'
import { species, type Species } from './models'
import { encodeWildlife } from './encode'
import { eyeProfiles } from './eyes'
import type { buildModel } from './wildlife'
import { prepareWildlife } from '../../src/lib/components/game-scene/wildlife/model'
import { GLTFLoader, type GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js'
import sharp from 'sharp'
import { boarKneeImpact, boarSideImpact } from './boarMotion'
import { bearLegs } from './bearMotion'
import { crocodileLegs } from './crocodileMotion'
import { foxLegs } from './foxMotion'
import { wolfLegs } from './wolfMotion'
import { boarLegs, deerLegs } from './hoofedMotion'
import { angleDelta } from '../../src/lib/utils/horseMovement'
import { foreleg, hindleg } from './rabbitHop'

const templates = new Map<Species, GLTF>()
const sources = new Map<Species, ReturnType<typeof buildModel>>()

beforeAll(async () => {
  vi.stubGlobal('self', globalThis)
  vi.stubGlobal('createImageBitmap', async (blob: Blob) => {
    const { data, info } = await sharp(await blob.arrayBuffer())
      .ensureAlpha()
      .raw()
      .toBuffer({ resolveWithObject: true })
    return { data, width: info.width, height: info.height }
  })
  try {
    const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder)
    for await (const { model, bytes } of encodeWildlife()) {
      sources.set(model.kind, model)
      const gltf = await loader.parseAsync(bytes.buffer as ArrayBuffer, '')
      prepareWildlife(gltf.scene)
      templates.set(model.kind, gltf)
    }
  } finally {
    vi.unstubAllGlobals()
  }
}, 30000)

function instance(kind: Species, motion: string) {
  const template = templates.get(kind)!
  const scene = clone(template.scene)
  const mesh = scene.children[0] as THREE.SkinnedMesh
  const mixer = new THREE.AnimationMixer(scene)
  const action = (name: string) =>
    mixer.clipAction(template.animations.find((c) => c.name === name)!)
  const { duration } = action(motion).play().getClip()
  return {
    action,
    mixer,
    scene,
    mesh,
    bones: mesh.skeleton.bones,
    duration,
    sample(phase: number) {
      mixer.setTime(phase * duration)
      scene.updateMatrixWorld(true)
    },
  }
}

it('preloads one GLB per species', () => {
  const load = vi.fn()
  preloadMonsterTypes([...species, ...species], load)
  expect(load.mock.calls).toEqual(
    species.map((kind) => [`/models/wildlife/${kind}.glb`])
  )
})

it.each(species)(
  '%s uses the server clips and an independent, targetable rig',
  (kind) => {
    const def = getMonsterDef(kind)!
    const template = templates.get(kind)!
    const clips = template.animations
    expect(new Set(clips.map((c) => c.name))).toEqual(
      new Set(monsterClipNames(def))
    )
    expect(clips.every((c) => c.validate())).toBe(true)
    expect(
      clips.find((c) => c.name === def.animAttack)!.duration * 1000
    ).toBeCloseTo(attackMs[kind])
    const a = instance(kind, 'Run')
    const b = instance(kind, 'Idle')
    expect(a.mesh.geometry).toBe(b.mesh.geometry)
    expect(a.bones[0]).not.toBe(b.bones[0])
    a.sample(0.25)
    b.sample(0)
    expect(
      a.bones.some((bone, i) => !bone.quaternion.equals(b.bones[i].quaternion))
    ).toBe(true)
    expect(a.mesh.position.length()).toBe(0)
    const ray = new THREE.Raycaster(
      new THREE.Vector3(0, 3, 0),
      new THREE.Vector3(0, -1, 0)
    )
    expect(ray.intersectObject(b.mesh).length).toBeGreaterThan(0)
  }
)

it.each(['rabbit', 'fox', 'wolf', 'crocodile'] as const)(
  '%s embeds each eyelid and keeps the cornea within 2 mm of the face',
  (kind) => {
    const { geometry } = instance(kind, 'Idle').mesh
    const face = new THREE.Mesh(geometry)
    const { position, uv } = geometry.attributes
    const profile = eyeProfiles[kind]
    const ray = new THREE.Raycaster()
    for (const side of [-1, 1]) {
      const center = new THREE.Vector3()
        .fromArray(profile.center)
        .multiplyScalar(0.01)
      center.x *= side
      const normal = new THREE.Vector3().fromArray(profile.normal).normalize()
      normal.x *= side
      ray.ray.direction.copy(normal).negate()
      let minDepth = Infinity
      let maxDepth = -Infinity
      for (let i = 0; i < position.count; i++) {
        if (uv.getX(i) > 0.04) continue
        const origin = ray.ray.origin.fromBufferAttribute(position, i)
        if (origin.distanceTo(center) > 0.05) continue
        origin.addScaledVector(normal, 0.01)
        const skin = ray
          .intersectObject(face, false)
          .find((hit) => hit.uv!.x > 0.04)
        assert.isDefined(skin, `${kind} eye vertex ${i} missed the face`)
        const depth = skin.distance - 0.01
        minDepth = Math.min(minDepth, depth)
        maxDepth = Math.max(maxDepth, depth)
      }
      expect(minDepth).toBeLessThan(0)
      expect(maxDepth).toBeGreaterThan(0)
      expect(maxDepth).toBeLessThan(0.002)
    }
  }
)

it.each(['Walk', 'Run'])(
  'rabbit %s pushes off and lands without sliding',
  (motion) => {
    const { bones, sample } = instance('rabbit', motion)
    const paw = (leg: typeof foreleg) =>
      bones[leg.index + 2].getWorldPosition(new THREE.Vector3())
    for (let i = 0; i <= 32; i++) {
      const phase = i / 32
      sample(phase)
      const front = paw(foreleg)
      const back = paw(hindleg)
      if (phase <= 0.28) {
        expect(back.y).toBeCloseTo(0.024, 4)
        expect(back.z + phase * 0.6).toBeCloseTo(-0.12, 4)
      }
      if (i === 8) expect(front.y).toBeGreaterThan(0.04)
      if (i === 16) expect(Math.min(front.y, back.y)).toBeGreaterThan(0.07)
      if (phase >= 0.78) {
        expect(front.y).toBeCloseTo(0.02, 4)
        expect(front.z + phase * 0.6).toBeCloseTo(0.7, 4)
      }
    }
  }
)

it('rabbit rears, buckles and kicks before settling on its side', () => {
  const { bones, mesh, sample } = instance('rabbit', 'Die')
  const [body, head] = bones
  const [eyes, nearEar, farEar] = head.children
  const joint = (i: number) => bones[i].getWorldPosition(new THREE.Vector3())
  sample(0)
  const planted = joint(hindleg.index + 2)
  sample(0.16)
  expect(joint(hindleg.index + 2).distanceTo(planted)).toBeLessThan(0.001)
  expect(joint(foreleg.index + 2).y).toBeGreaterThan(0.19)
  sample(0.39)
  expect(joint(foreleg.index).y).toBeLessThan(joint(hindleg.index).y - 0.03)
  expect(eyes.scale.y).toBeLessThan(0.1)
  sample(0.68)
  const ear = farEar.quaternion.clone()
  const kick = joint(hindleg.index + 2)
  sample(0.999)
  expect(kick.z).toBeLessThan(joint(hindleg.index + 2).z - 0.09)
  expect(body.rotation.z).toBeGreaterThan(1.4)
  expect(nearEar.rotation.x).toBeLessThan(-0.9)
  expect(ear.angleTo(farEar.quaternion)).toBeGreaterThan(0.25)
  const vertex = new THREE.Vector3()
  const { skinIndex } = mesh.geometry.attributes
  let cheek = Infinity
  for (let i = 0; i < skinIndex.count; i++) {
    if (skinIndex.getX(i) === 1)
      cheek = Math.min(cheek, mesh.getVertexPosition(i, vertex).y)
  }
  expect(Math.abs(cheek)).toBeLessThan(0.005)
})

it.each([0.25, 0.375, 0.5, 0.625])(
  'keeps rabbit toes above ground when falling from hop phase %s',
  (phase) => {
    const { mesh, scene, mixer, action, sample } = instance('rabbit', 'Run')
    const fade = getMonsterDef('rabbit')!.deathFadeSeconds!
    sample(phase)
    action('Run').fadeOut(fade)
    action('Die').fadeIn(fade).play()
    for (let frame = 0; frame < 8; frame++) {
      mixer.update(fade / 8)
      scene.updateMatrixWorld(true)
      mesh.computeBoundingBox()
      expect(mesh.boundingBox!.min.y).toBeGreaterThan(-0.005)
    }
  }
)

it('bear breathes and scents the ground without lifting its paws', () => {
  const { bones, sample } = instance('bear', 'Idle')
  const [, head, , , , chest] = bones
  sample(0)
  const rest = chest.position.y
  const paws = bearLegs.map(({ index }) => bones[index + 2].position.clone())
  sample(0.125)
  expect(chest.position.y).toBeGreaterThan(rest + 0.01)
  sample(0.38)
  expect(head.rotation.x).toBeGreaterThan(0.2)
  for (const [i, { index }] of bearLegs.entries())
    expect(bones[index + 2].position).toEqual(paws[i])
  sample(0.525)
  expect(head.children[0].scale.y).toBeLessThan(0.25)
  sample(0.7)
  expect(head.children[0].scale.y).toBeCloseTo(1)
  expect(head.rotation.y).toBeLessThan(-0.15)
})

it('bear rounds its back on gathering and extends it on push-off', () => {
  const { bones, sample } = instance('bear', 'Run')
  const [, , , hip, back, chest] = bones
  const arch = () => back.position.y - (hip.position.y + chest.position.y) / 2
  const height = (i: number) => {
    const limb = bearLegs[i]
    return bones[limb.index + 2].position.y - limb.footY / 100
  }

  sample(0.1875)
  expect(height(0)).toBeCloseTo(0, 4)
  expect(height(2)).toBeGreaterThan(0.1)
  sample(0.4375)
  const curled = arch()
  const gathered = chest.position.z - hip.position.z
  sample(0.6875)
  expect(height(0)).toBeGreaterThan(0.1)
  expect(height(2)).toBeCloseTo(0, 4)
  sample(0.9375)
  expect(curled - arch()).toBeGreaterThan(0.1)
  expect(chest.position.z - hip.position.z).toBeGreaterThan(gathered + 0.08)
  for (let i = 0; i < 4; i++) expect(height(i)).toBeGreaterThan(0)
})

it('bear keeps its paws planted as the server moves it forward', () => {
  const def = getMonsterDef('bear')!
  const { animations } = templates.get('bear')!
  const distance =
    def.runSpeed * animations.find((c) => c.name === def.animRun)!.duration
  const { bones, sample } = instance('bear', 'Run')
  for (const [i, limb] of bearLegs.entries()) {
    const paw = bones[limb.index + 2]
    const start = [0.03, 0.12, 0.46, 0.55][i]
    sample(start)
    const z = paw.position.z
    sample(start + 0.3)
    expect(paw.position.z + 0.3 * distance).toBeCloseTo(z, 4)
  }
  const walk = instance('bear', 'Walk')
  walk.sample(0.44)
  expect(walk.bones[4].position.y).toBeCloseTo(0.88)
})

it.each(['Idle', 'Run'])(
  'wolf howls over %s without moving its paws',
  (motion) => {
    const { mesh, bones, sample } = instance('wolf', motion)
    sample(0.21)
    const neck = bones[1]
    const jaw = bones[19]
    const original = bones.map((bone) => bone.matrixWorld.clone())
    const howl = new WolfHowl(mesh, 500, 0, {
      hour: 0,
      date: { year: 217, month: 6, day: 11 },
    })
    expect(howl.pose(1500)).toBe(true)
    mesh.updateMatrixWorld(true)
    const direction = new THREE.Vector3(0, 0, 1).applyQuaternion(
      neck.quaternion
    )
    expect(direction.y).toBeGreaterThan(0.85)
    expect(direction.x).toBeLessThan(-0.1)
    expect(jaw.rotation.x).toBeGreaterThan(0.25)
    for (const { index } of wolfLegs)
      expect(bones[index + 2].matrixWorld).toEqual(original[index + 2])
    howl.restore()
    expect(howl.pose(4600)).toBe(false)
    mesh.updateMatrixWorld(true)
    expect(bones.map((bone) => bone.matrixWorld)).toEqual(original)
  }
)

it.each([
  ['wolf', 4],
  ['fox', 15],
] as const)(
  '%s blends the tail into the hips across a continuous coat',
  (kind, hip) => {
    const { geometry } = instance(kind, 'Run').mesh
    const { skinIndex, skinWeight, uv } = geometry.attributes
    const indices = geometry.index!.array
    const hipWeight = (i: number) =>
      skinIndex.getX(i) === hip && skinIndex.getY(i) === 2
        ? skinWeight.getX(i)
        : undefined
    let crossings = 0
    for (let i = 0; i < indices.length; i += 3) {
      const triangle = [indices[i], indices[i + 1], indices[i + 2]]
      const weights = triangle.map(hipWeight)
      if (!weights.some((w) => w !== undefined && w < 0.5)) continue
      if (!weights.some((w) => w !== undefined && w >= 0.5)) continue
      crossings++
      for (const axis of ['getX', 'getY'] as const) {
        const values = triangle.map((j) => uv[axis](j))
        expect(Math.max(...values) - Math.min(...values)).toBeLessThan(0.1)
      }
    }
    expect(crossings).toBeGreaterThan(0)
  }
)

const wolfForepawLanding = [0, 7 / 32]

it.each(['wolf', 'fox'] as const)(
  '%s forelegs share a continuous surface with the chest',
  (kind) => {
    const { mesh, bones, sample } = instance(kind, 'Run')
    const wolf = kind === 'wolf'
    const trunk = wolf ? 3 : 15
    const legs = wolf ? wolfLegs : foxLegs
    const landing = wolf ? wolfForepawLanding : [0, 5 / 32]
    const { geometry } = mesh
    const { skinIndex, skinWeight, position } = geometry.attributes
    const indices = geometry.index!.array
    const neighbors = Array.from(
      { length: position.count },
      () => [] as number[]
    )
    for (let i = 0; i < indices.length; i += 3) {
      const a = indices[i]
      const b = indices[i + 1]
      const c = indices[i + 2]
      neighbors[a].push(b, c)
      neighbors[b].push(a, c)
      neighbors[c].push(a, b)
    }
    const chest = indices.find(
      (i) => skinIndex.getX(i) === trunk && skinWeight.getX(i) > 0.9
    )!
    const connected = new Set([chest])
    for (const i of connected) for (const j of neighbors[i]) connected.add(j)

    const shoulders = bones[trunk].children.slice(wolf ? 0 : 1)
    expect(shoulders).toHaveLength(2)
    for (const [side, { index }] of legs.slice(0, 2).entries()) {
      const shin = indices.find(
        (i) => skinIndex.getX(i) === index + 1 && skinWeight.getX(i) > 0.8
      )!
      expect(connected.has(shin)).toBe(true)
      const shoulder = shoulders[side]
      sample(landing[side] + 12 / 32)
      const back = shoulder.position.z
      sample(landing[side] + 29 / 32)
      expect(shoulder.position.z - back).toBeGreaterThan(0.1)
    }
  }
)

it('wolf stands with its wrists below the elbows and its paws planted', () => {
  const { bones, sample } = instance('wolf', 'Idle')
  const pawPositions = wolfLegs.map(({ index }) =>
    bones[index + 2].getWorldPosition(new THREE.Vector3())
  )
  for (let frame = 0; frame < 24; frame++) {
    sample(frame / 24)
    for (const [i, { index, z }] of wolfLegs.entries()) {
      const paw = bones[index + 2].getWorldPosition(new THREE.Vector3())
      expect(paw.distanceTo(pawPositions[i])).toBeLessThan(0.001)
      if (z < 0) continue
      const elbow = bones[index + 1].getWorldPosition(new THREE.Vector3())
      const wrist = bones[index + 1].children[0].getWorldPosition(
        new THREE.Vector3()
      )
      expect(Math.abs(elbow.z - wrist.z)).toBeLessThan(0.015)
      expect(Math.abs(elbow.z - paw.z)).toBeLessThan(0.025)
      expect(Math.abs(elbow.x - paw.x)).toBeLessThan(0.01)
    }
  }
})

it('running wolf reaches past the planted forepaw before the second touchdown', () => {
  const { bones, sample } = instance('wolf', 'Run')
  const [first, second] = wolfLegs
    .slice(0, 2)
    .map(({ index }) => bones[index + 2])
  const position = (paw: THREE.Bone) =>
    paw.getWorldPosition(new THREE.Vector3())
  sample(0)
  const ground = wolfLegs[0].footY / 100
  expect(position(first).y).toBeCloseTo(ground, 4)
  expect(position(second).y - ground).toBeGreaterThan(0.1)
  expect(position(first).z - position(second).z).toBeGreaterThan(0.15)
  sample(4 / 32)
  expect(position(first).y).toBeCloseTo(ground, 4)
  expect(position(second).y - ground).toBeGreaterThan(0.04)
  expect(position(second).z - position(first).z).toBeGreaterThan(0.2)
})

it('running wolf folds its toes with the wrist and opens them before landing', () => {
  const { bones, sample } = instance('wolf', 'Run')
  for (const [side, { index }] of wolfLegs.slice(0, 2).entries()) {
    const paw = bones[index + 2]
    const wrist = bones[index + 1].children[0]
    const toe = () =>
      new THREE.Vector3(0, -0.04, 0.08).transformDirection(paw.matrixWorld)
    const landing = wolfForepawLanding[side]
    sample(landing + 16 / 32)
    const pastern = paw
      .getWorldPosition(new THREE.Vector3())
      .sub(wrist.getWorldPosition(new THREE.Vector3()))
      .normalize()
    expect(toe().z).toBeLessThan(-0.5)
    expect(toe().dot(pastern)).toBeGreaterThan(0.95)
    sample(landing + 29 / 32)
    expect(toe().z).toBeGreaterThan(0.7)
  }
})

it.each(['Walk', 'Run'])('wolf %s keeps its claws above ground', (motion) => {
  const { mesh, sample } = instance('wolf', motion)
  for (let i = 0; i < 64; i++) {
    sample(i / 64)
    mesh.computeBoundingBox()
    expect(mesh.boundingBox!.min.y).toBeGreaterThan(-0.001)
  }
})

it.each(['Walk', 'Run'])(
  'wolf %s preserves leg lengths and plants its paws at server speed',
  (motion) => {
    const { bones, sample, duration } = instance('wolf', motion)
    const def = getMonsterDef('wolf')!
    const speed = motion === 'Run' ? def.runSpeed : def.walkSpeed
    const previous = new Map<number, THREE.Vector3>()
    const contacts = new Set<number>()
    const landings: [number, number][] = []
    let airborne = false
    for (let i = 0; i <= 32; i++) {
      sample(i / 32)
      const heights = wolfLegs.map((limb) => {
        const { index, upper, shinLength, pasternLength, footY } = limb
        const knee = bones[index + 1].getWorldPosition(new THREE.Vector3())
        const ankle = bones[index + 1].children[0].getWorldPosition(
          new THREE.Vector3()
        )
        const paw = bones[index + 2].getWorldPosition(new THREE.Vector3())
        const root = bones[index].getWorldPosition(new THREE.Vector3())
        expect(root.distanceTo(knee)).toBeCloseTo(upper / 100, 5)
        expect(knee.distanceTo(ankle)).toBeCloseTo(shinLength / 100, 5)
        expect(ankle.distanceTo(paw)).toBeCloseTo(pasternLength / 100, 5)
        const height = paw.y - footY / 100
        expect(height).toBeGreaterThan(-0.001)
        if (height < 0.0001) {
          paw.z += (i / 32) * duration * speed
          const planted = previous.get(index)
          if (planted) {
            expect(paw.distanceTo(planted)).toBeLessThan(0.001)
            contacts.add(index)
          } else if (i < 32) landings.push([index, i])
          previous.set(index, paw)
        } else previous.delete(index)
        return height
      })
      if (Math.min(...heights) > 0.01) airborne = true
    }
    expect(contacts.size).toBe(4)
    if (motion === 'Run')
      expect(landings).toEqual([
        [6, 0],
        [9, 7],
        [15, 15],
        [12, 19],
      ])
    expect(airborne).toBe(motion === 'Run')
  }
)

it('crocodile bends through the trunk and sweeps its tail behind the hips', () => {
  const { mesh, bones, sample } = instance('crocodile', 'Run')
  const [body, head, tail] = bones
  const tip = (bone: THREE.Bone, z: number) =>
    bone.localToWorld(new THREE.Vector3(0, 0, z)).x
  const tailTip = () => mesh.getVertexPosition(0, new THREE.Vector3()).x
  sample(0)
  expect(body.position.x).toBeLessThan(-0.04)
  expect(tip(tail, -0.22)).toBeGreaterThan(0.1)
  expect(Math.abs(tip(head, 0.83))).toBeLessThan(0.03)
  sample(0.25)
  expect(tip(tail, -0.22)).toBeLessThan(0)
  expect(tailTip()).toBeGreaterThan(0.12)
  sample(0.5)
  expect(body.position.x).toBeGreaterThan(0.04)
  expect(tip(tail, -0.22)).toBeLessThan(-0.1)
  sample(0.75)
  expect(tailTip()).toBeLessThan(-0.12)
})

it('crocodile plants diagonal feet while the torso sways', () => {
  const def = getMonsterDef('crocodile')!
  const run = templates
    .get('crocodile')!
    .animations.find((c) => c.name === def.animRun)!
  const { bones, sample } = instance('crocodile', 'Run')
  for (const { side, z, foot } of crocodileLegs) {
    const start = side * z < 0 ? 0 : 0.5
    const position = () => bones[foot].getWorldPosition(new THREE.Vector3())
    sample(start)
    const planted = position()
    expect(planted.y).toBeCloseTo(0.03, 4)
    for (let i = 1; i <= 12; i++) {
      sample(start + i / 32)
      const point = position()
      point.z += (i / 32) * def.runSpeed * run.duration
      expect(point.distanceTo(planted)).toBeLessThan(0.001)
    }
    sample(start + 0.7)
    expect(position().y).toBeGreaterThan(0.09)
  }
})

it('crocodile snaps shut at the attack impact and holds the bite', () => {
  const def = getMonsterDef('crocodile')!
  const { bones, sample } = instance('crocodile', def.animAttack)
  const head = bones[1]
  const jaw = head.children[0]
  const upper = () => head.localToWorld(new THREE.Vector3(0, -0.07, 0.82))
  const lower = () => jaw.localToWorld(new THREE.Vector3(0, -0.005, 0.52))
  const impact = def.attackImpactDelay / attackMs.crocodile
  sample(0)
  const start = upper()
  expect(start.distanceTo(lower())).toBeLessThan(0.001)
  sample(impact - 0.12)
  expect(upper().y - lower().y).toBeGreaterThan(0.48)
  expect(lower().y).toBeGreaterThan(0.05)
  sample(impact)
  expect(upper().distanceTo(lower())).toBeLessThan(0.001)
  expect(upper().z - start.z).toBeGreaterThan(0.2)
  sample(impact + 0.08)
  expect(upper().distanceTo(lower())).toBeLessThan(0.001)
  sample(0.999)
  expect(lower().distanceTo(start)).toBeLessThan(0.001)
})

it('bear rears on planted hind paws and swipes down across the target', () => {
  const def = getMonsterDef('bear')!
  const { bones, sample } = instance('bear', def.animAttack)
  const impact = def.attackImpactDelay / attackMs.bear
  const [arm, left, ...hind] = bearLegs
  const chest = bones[5]
  const leftPaw = bones[left.index + 2]
  const shoulder = bones[arm.index]
  const elbow = bones[arm.index + 1]
  const paw = bones[arm.index + 2]
  const toes = () => paw.localToWorld(new THREE.Vector3(0, -0.04, 0.22))
  sample(0)
  const rest = toes()
  const restChest = chest.position.clone()
  sample(0.31)
  const peak = chest.position.y
  expect(peak - restChest.y).toBeGreaterThan(0.55)
  expect(chest.position.z).toBeLessThan(restChest.z - 0.35)
  expect(leftPaw.position.y).toBeGreaterThan(0.7)
  expect(toes().x).toBeLessThan(-0.5)
  expect(toes().y).toBeGreaterThan(1.65)
  sample(impact)
  expect(chest.position.y).toBeLessThan(peak - 0.3)
  expect(Math.abs(toes().x)).toBeLessThan(0.05)
  expect(toes().z).toBeGreaterThan(1.4)
  sample(0.62)
  expect(leftPaw.position.y).toBeCloseTo(left.footY / 100)
  expect(toes().x).toBeGreaterThan(0.25)
  expect(toes().y).toBeLessThan(0.5)
  for (let i = 0; i < 32; i++) {
    sample(i / 32)
    expect(shoulder.position.distanceTo(elbow.position)).toBeCloseTo(
      arm.upper / 100,
      5
    )
    expect(elbow.position.distanceTo(paw.position)).toBeCloseTo(
      arm.lower / 100,
      5
    )
    for (const { index, x, footY, footZ } of hind) {
      const planted = new THREE.Vector3(x, footY, footZ).multiplyScalar(0.01)
      expect(
        bones[index + 2]
          .getWorldPosition(new THREE.Vector3())
          .distanceTo(planted)
      ).toBeLessThan(0.001)
    }
  }
  sample(0.999)
  expect(chest.position.distanceTo(restChest)).toBeLessThan(0.001)
  expect(toes().distanceTo(rest)).toBeLessThan(0.001)
})

it('bear steps back, holds its weight on both hind paws and falls forward', () => {
  const { bones, sample, duration } = instance('bear', 'Die')
  const chest = bones[5]
  const paws = bearLegs.map(({ index }) => bones[index + 2].position)
  sample(0)
  const start = chest.position.clone()
  const planted = paws[3].clone()
  sample(0.1)
  expect(paws[2].y).toBeGreaterThan(planted.y + 0.07)
  expect(paws[3].distanceTo(planted)).toBeLessThan(0.001)
  sample(0.22)
  expect(chest.position.y).toBeGreaterThan(start.y + 0.35)
  expect(chest.position.z).toBeLessThan(start.z - 0.3)
  expect(Math.min(paws[0].y, paws[1].y)).toBeGreaterThan(0.5)
  const peak = chest.position.clone()
  sample(0.22 + 0.28 / duration)
  expect(chest.position.distanceTo(peak)).toBeLessThan(0.015)
  for (const paw of paws.slice(2)) {
    expect(paw.z).toBeLessThan(planted.z - 0.2)
    expect(paw.y).toBeCloseTo(planted.y)
  }
  sample(0.6)
  expect(chest.position.z).toBeGreaterThan(peak.z + 0.3)
  expect(chest.position.y).toBeLessThan(peak.y - 0.7)
})

it('bear folds its forelegs before the hips fall and the head settles', () => {
  const { bones, mesh, sample } = instance(
    'bear',
    getMonsterDef('bear')!.animDie
  )
  const [, head, , hip, , chest] = bones
  const eyes = head.children[0]
  const [front, other] = bearLegs.map(({ index }) => bones[index + 2])
  sample(0)
  expect(eyes.scale.y).toBeCloseTo(1)
  sample(0.59)
  expect(chest.position.y).toBeLessThan(hip.position.y - 0.15)
  expect(front.position.z).toBeGreaterThan(other.position.z + 0.12)
  sample(0.66)
  expect(chest.rotation.z).toBeGreaterThan(hip.rotation.z + 0.4)
  expect(eyes.scale.y).toBeLessThan(0.15)
  const headHeight = head.position.y
  sample(0.999)
  expect(head.position.y).toBeLessThan(headHeight - 0.15)
  expect(eyes.scale.y).toBeLessThan(0.15)

  const vertex = new THREE.Vector3()
  const joints = mesh.geometry.attributes.skinIndex
  let chin = Infinity
  for (let i = 0; i < joints.count; i++) {
    if (joints.getX(i) === 1)
      chin = Math.min(chin, mesh.getVertexPosition(i, vertex).y)
  }
  expect(Math.abs(chin)).toBeLessThan(0.02)
})

it('fox gallops with staggered landings and plants each paw at run speed', () => {
  const { bones, mesh, sample, duration } = instance('fox', 'Run')
  const stride = duration * getMonsterDef('fox')!.runSpeed
  const planted = new Map<number, THREE.Vector3>()
  const landings: number[] = []
  for (let i = 0; i < 64; i++) {
    const phase = i / 64
    sample(phase)
    mesh.computeBoundingBox()
    expect(mesh.boundingBox!.min.y).toBeGreaterThan(-0.001)
    for (const { index, footY } of foxLegs) {
      const paw = bones[index + 2].getWorldPosition(new THREE.Vector3())
      if (paw.y > footY / 100 + 0.0001) {
        planted.delete(index)
        continue
      }
      paw.z += phase * stride
      const start = planted.get(index)
      if (start) expect(paw.distanceTo(start)).toBeLessThan(0.001)
      else {
        landings.push(index)
        planted.set(index, paw)
      }
    }
  }
  expect(landings).toEqual([3, 6, 12, 9])
})

it('fox gathers under an arched back and stretches out in flight', () => {
  const { bones, mesh, sample } = instance('fox', 'Run')
  const [front, trailing, hind] = foxLegs.map(({ index }) => bones[index + 2])
  const paw = (bone: THREE.Bone) => bone.getWorldPosition(new THREE.Vector3())
  const trunk = bones[15]
  sample(11 / 32)
  const arch = trunk.children[0].position.y
  const length = trunk.scale.z
  expect(paw(hind).z).toBeGreaterThan(paw(front).z)
  expect(Math.abs(paw(hind).x - paw(front).x)).toBeGreaterThan(0.05)
  sample(26 / 32)
  mesh.computeBoundingBox()
  expect(mesh.boundingBox!.min.y).toBeGreaterThan(0.05)
  expect(trunk.children[0].position.y).toBeLessThan(arch - 0.04)
  expect(trunk.scale.z).toBeGreaterThan(length + 0.15)
  expect(paw(front).z - paw(hind).z).toBeGreaterThan(0.85)
  expect(paw(front).z - paw(trailing).z).toBeGreaterThan(0.15)
})

it('fox folds each wrist while keeping its elbows below the shoulders', () => {
  const { bones, sample } = instance('fox', 'Run')
  const position = (joint: THREE.Object3D) =>
    joint.getWorldPosition(new THREE.Vector3())
  for (const { index, lower } of foxLegs.filter((leg) => leg.front)) {
    const wrist = bones[index + 1].children[1]
    let maxFlex = 0
    for (let i = 0; i < 64; i++) {
      sample(i / 64)
      const shoulder = position(bones[index])
      const elbow = position(bones[index + 1])
      const paw = position(bones[index + 2])
      const joint = position(wrist)
      expect(shoulder.y - elbow.y).toBeGreaterThan(0.03)
      const length = elbow.distanceTo(joint) + joint.distanceTo(paw)
      expect(Math.abs(length - lower / 100)).toBeLessThan(0.001)
      maxFlex = Math.max(maxFlex, wrist.rotation.x)
    }
    expect(maxFlex).toBeGreaterThan(1.5)
  }
})

it('fox rears, braces on its forelegs and kicks on impact before the tail settles', () => {
  const { bones, sample, duration } = instance('fox', 'Die')
  const [, head, tail] = bones
  const [eyes, leftEar, rightEar] = head.children
  const paws = () =>
    foxLegs.map(({ index }) =>
      bones[index + 2].getWorldPosition(new THREE.Vector3())
    )
  sample(0)
  const start = paws()
  const height = head.position.y
  sample(0.2 / duration)
  expect(head.position.y).toBeGreaterThan(height + 0.2)
  const raised = paws()
  expect(raised[0].y).toBeGreaterThan(0.36)
  expect(raised[1].y).toBeGreaterThan(0.24)
  for (const i of [2, 3])
    expect(raised[i].distanceTo(start[i])).toBeLessThan(0.001)
  expect(Math.max(leftEar.rotation.x, rightEar.rotation.x)).toBeLessThan(-0.8)
  sample(0.5 / duration)
  const brace = paws()
  expect(brace[0].z).toBeGreaterThan(start[0].z + 0.15)
  expect(brace[0].y).toBeLessThan(brace[1].y - 0.02)
  expect(eyes.scale.y).toBeLessThan(0.1)
  sample(0.53 / duration)
  const low = head.position.y
  sample(0.6 / duration)
  expect(head.position.y).toBeGreaterThan(low + 0.05)
  sample(0.93 / duration)
  const impact = head.position.y
  expect(paws()[3].y).toBeGreaterThan(0.12)
  sample(1.03 / duration)
  expect(paws()[1].y).toBeGreaterThan(0.13)
  expect(head.position.y).toBeGreaterThan(impact + 0.045)
  sample(1.24 / duration)
  const rest = head.position.clone()
  const tip = tail.children[0].quaternion.clone()
  sample(0.999)
  expect(head.position.distanceTo(rest)).toBeLessThan(0.001)
  expect(head.position.y).toBeLessThan(0.09)
  expect(tip.angleTo(tail.children[0].quaternion)).toBeGreaterThan(0.3)
})

it('wolf holds the recoil on planted hind paws and lands chest first', () => {
  const { bones, sample, duration } = instance('wolf', 'Die')
  const [, head, tail, chest, hip] = bones
  const paws = wolfLegs.map(({ index }) => bones[index + 2].position)
  sample(0)
  const start = chest.position.clone()
  const hind = paws.slice(2).map((paw) => paw.clone())
  sample(0.2 / duration)
  expect(chest.position.z).toBeLessThan(start.z - 0.1)
  expect(chest.position.y).toBeGreaterThan(start.y + 0.17)
  expect(Math.min(paws[0].y, paws[1].y)).toBeGreaterThan(0.28)
  expect(chest.rotation.z).toBeCloseTo(0)
  const peak = chest.position.clone()
  const raised = paws[0].clone()
  sample(0.4 / duration)
  expect(chest.position.distanceTo(peak)).toBeLessThan(0.001)
  expect(paws[0].distanceTo(raised)).toBeLessThan(0.001)
  for (const [i, foot] of hind.entries())
    expect(paws[i + 2].distanceTo(foot)).toBeLessThan(0.001)

  sample(0.79 / duration)
  expect(chest.position.y).toBeLessThan(hip.position.y - 0.12)
  expect(paws[0].z - paws[1].z).toBeGreaterThan(0.2)
  const impact = head.position.y
  sample(1.04 / duration)
  expect(head.position.y).toBeLessThan(impact - 0.1)
  const tip = tail.children[0].rotation.x
  sample(0.999)
  expect(tail.children[0].rotation.x).toBeLessThan(tip - 0.3)
  expect(head.children[0].scale.y).toBeLessThan(0.1)
})

it.each(['doe', 'stag', 'boar'] as const)(
  '%s braces on three hooves and recovers after a hit',
  (kind) => {
    const { bones, sample } = instance(kind, 'Hit')
    const hooves = () =>
      (kind === 'boar' ? boarLegs : deerLegs).map(({ index }) =>
        bones[index + 2].getWorldPosition(new THREE.Vector3())
      )
    sample(0)
    const start = hooves()
    sample(0.2)
    expect(bones[1].rotation.x).toBeLessThan(-0.25)
    sample(0.3)
    const feet = hooves()
    expect(feet[0].y).toBeGreaterThan(
      start[0].y + (kind === 'boar' ? 0.06 : 0.08)
    )
    for (let i = 1; i < feet.length; i++)
      expect(feet[i].distanceTo(start[i])).toBeLessThan(0.001)
    sample(0.5)
    expect(bones[1].rotation.x).toBeGreaterThan(0.1)
    sample(0.999)
    expect(bones[0].position.length()).toBeLessThan(0.001)
    expect(bones[1].rotation.x).toBeCloseTo(0)
  }
)

it.each(['doe', 'boar'] as const)(
  'a running %s flinches without interrupting its stride or turn',
  (kind) => {
    const normal = instance(kind, 'Run')
    const hit = instance(kind, 'Run')
    const a = new HoofedTurn(normal.mesh)
    const b = new HoofedTurn(hit.mesh)
    b.flinch()
    let yaw = 0
    for (let i = 1; i <= 30; i++) {
      const expected = a.update(yaw, 1.3, 'run', 1 / 60)
      yaw = b.update(yaw, 1.3, 'run', 1 / 60)
      expect(yaw).toBe(expected)
      normal.sample(i / 60 / normal.duration)
      hit.sample(i / 60 / hit.duration)
      for (const { index } of kind === 'boar' ? boarLegs : deerLegs) {
        expect(
          hit.bones[index + 2].matrixWorld.equals(
            normal.bones[index + 2].matrixWorld
          )
        ).toBe(true)
      }
      if (i === 5) expect(hit.bones[1].parent!.rotation.x).toBeLessThan(-0.25)
    }
    expect(hit.bones[1].matrixWorld.equals(normal.bones[1].matrixWorld)).toBe(
      true
    )
  }
)

it.each(['doe', 'stag'] as const)(
  '%s buckles at the front before the hips fall and the head settles',
  (kind) => {
    const { bones, mesh, sample, duration } = instance(kind, 'Die')
    const [front, other, hind] = deerLegs.map(({ index }) => index)
    const height = (i: number) =>
      bones[i].getWorldPosition(new THREE.Vector3()).y
    sample(0.32 / duration)
    expect(height(front + 2)).toBeGreaterThan(height(other + 2) + 0.08)
    sample(0.56 / duration)
    expect(height(front + 1)).toBeLessThan(0.05)
    expect(height(front)).toBeLessThan(height(hind) - 0.15)
    expect(Math.abs(bones[0].rotation.z)).toBeLessThan(0.35)

    const head = bones[1].children[0]
    sample(0.8 / duration)
    expect(head.getWorldPosition(new THREE.Vector3()).y).toBeGreaterThan(0.4)
    sample(0.999)
    expect(height(hind)).toBeLessThan(0.15)
    for (const { index } of deerLegs)
      expect(height(index + 2)).toBeLessThan(0.12)

    const vertex = new THREE.Vector3()
    const { position, skinIndex } = mesh.geometry.attributes
    const headIndex = bones.indexOf(head as THREE.Bone)
    let cheek = Infinity
    let antlers = Infinity
    for (let i = 0; i < position.count; i++) {
      if (skinIndex.getX(i) !== headIndex) continue
      const y = mesh.getVertexPosition(i, vertex).y
      if (position.getY(i) < 1.47) cheek = Math.min(cheek, y)
      else antlers = Math.min(antlers, y)
    }
    expect(Math.abs(cheek)).toBeLessThan(0.03)
    if (kind === 'stag') expect(Math.abs(antlers)).toBeLessThan(0.03)
  }
)

it.each(['doe', 'stag'] as const)(
  '%s flinches once at impact and rests before the clip ends',
  (kind) => {
    const { bones, sample, duration } = instance(kind, 'Die')
    const head = bones[1].children[0]
    const hoof = bones[deerLegs[1].index + 2]
    const pose = (seconds: number) => {
      sample(seconds / duration)
      return {
        head: head.getWorldPosition(new THREE.Vector3()),
        hoof: hoof.getWorldPosition(new THREE.Vector3()),
      }
    }

    const impact = pose(1.03)
    const flinch = pose(1.14)
    const rest = pose(1.4)
    expect(flinch.head.y).toBeGreaterThan(impact.head.y + 0.025)
    expect(flinch.hoof.z).toBeLessThan(impact.hoof.z - 0.06)
    expect(rest.hoof.z).toBeGreaterThan(flinch.hoof.z + 0.06)
    const end = pose(duration - 0.001)
    expect(end.head.distanceTo(rest.head)).toBeLessThan(0.001)
    expect(end.hoof.distanceTo(rest.hoof)).toBeLessThan(0.001)
  }
)

it.each([
  ['rabbit', [foreleg, hindleg]],
  ['bear', bearLegs],
  ['doe', deerLegs],
  ['stag', deerLegs],
  ['boar', boarLegs],
  ['fox', foxLegs],
  ['wolf', wolfLegs],
] as const)(
  '%s stays grounded without stretching its limbs during the fall',
  (kind, legs) => {
    const { bones, mesh, sample, duration } = instance(kind, 'Die')
    const frames = Math.max(32, Math.ceil(Math.fround(duration * 30)))
    const joint = (i: number) => bones[i].getWorldPosition(new THREE.Vector3())
    for (let i = 0; i <= frames; i++) {
      sample(Math.min(i / frames, 0.999))
      mesh.computeBoundingBox()
      expect(Math.abs(mesh.boundingBox!.min.y)).toBeLessThan(0.02)
      for (const { index, upper, lower } of legs) {
        const knee = joint(index + 1)
        expect(knee.distanceTo(joint(index))).toBeCloseTo(upper / 100, 5)
        expect(knee.distanceTo(joint(index + 2))).toBeCloseTo(lower / 100, 5)
      }
    }
  }
)

it.each(['doe', 'stag', 'boar'] as const)(
  '%s plants its hooves at server speed and leaves the ground only at a gallop',
  (kind) => {
    const def = getMonsterDef(kind)!
    const legs = kind === 'boar' ? boarLegs : deerLegs
    for (const motion of ['Walk', 'Run']) {
      const { bones, sample, duration } = instance(kind, motion)
      const speed = motion === 'Walk' ? def.walkSpeed : def.runSpeed
      const hoof = bones[legs[motion === 'Walk' ? 0 : 1].index + 2]
      sample(0)
      const start = hoof.getWorldPosition(new THREE.Vector3())
      sample(0.25)
      const planted = hoof.getWorldPosition(new THREE.Vector3())
      planted.z += 0.25 * duration * speed
      expect(planted.distanceTo(start)).toBeLessThan(0.001)
      let airborne = false
      for (let i = 0; i < 32; i++) {
        sample(i / 32)
        const heights = legs.map(
          ({ index, footY }) =>
            bones[index + 2].getWorldPosition(new THREE.Vector3()).y -
            footY / 100
        )
        expect(Math.min(...heights)).toBeGreaterThan(-0.001)
        if (Math.min(...heights) > 0.01) airborne = true
      }
      expect(airborne).toBe(motion === 'Run')
    }
  }
)

it.each([
  ['doe', 'walk'],
  ['doe', 'run'],
  ['stag', 'walk'],
  ['stag', 'run'],
  ['boar', 'walk'],
  ['boar', 'run'],
] as const)(
  '%s leads a %s turn with its neck without changing the stride',
  (kind, state) => {
    const clip = state === 'walk' ? 'Walk' : 'Run'
    const straight = instance(kind, clip)
    const turning = instance(kind, clip)
    const turn = new HoofedTurn(turning.mesh)
    const target = Math.PI / 2
    let yaw = 0
    for (let i = 1; i <= 60; i++) {
      const next = turn.update(yaw, target, state, 1 / 60)
      expect(next).toBeGreaterThanOrEqual(yaw)
      expect(next).toBeLessThanOrEqual(target)
      expect(next - yaw).toBeLessThan(Math.PI / 8)
      yaw = next
      const phase = i / 60 / turning.duration
      straight.sample(phase)
      turning.sample(phase)
      const neck = turning.bones[1]
      if (i === 3) {
        expect(neck.parent!.rotation.y).toBeGreaterThan(0)
        expect(neck.rotation.x).toBeCloseTo(straight.bones[1].rotation.x)
      }
      for (const { index } of kind === 'boar' ? boarLegs : deerLegs) {
        expect(
          turning.bones[index + 2].matrixWorld.equals(
            straight.bones[index + 2].matrixWorld
          )
        ).toBe(true)
      }
    }
    expect(yaw).toBe(target)
    expect(
      turning.bones[1].matrixWorld.equals(straight.bones[1].matrixWorld)
    ).toBe(true)
  }
)

it.each(['doe', 'stag'] as const)(
  '%s follows the short arc across ±π and finishes turning after stopping',
  (kind) => {
    const results = [30, 60, 120].map((fps) => {
      const turn = new HoofedTurn(instance(kind, 'Walk').mesh)
      const start = Math.PI - 0.25
      const target = -Math.PI + 0.25
      let yaw = start
      for (let i = 0; i < fps / 10; i++)
        yaw = turn.update(yaw, target, 'walk', 1 / fps)
      const progress = angleDelta(start, yaw)
      expect(progress).toBeGreaterThan(0)
      expect(progress).toBeLessThan(0.5)
      for (let i = 0; i < fps; i++)
        yaw = turn.update(yaw, target, 'idle', 1 / fps)
      expect(yaw).toBe(target)
      return progress
    })
    expect(results[0]).toBeCloseTo(results[1], 10)
    expect(results[1]).toBeCloseTo(results[2], 10)
  }
)

it.each(['doe', 'stag'] as const)(
  '%s bounds once per stride and keeps its head steady',
  (kind) => {
    const { bones, sample } = instance(kind, 'Run')
    const head = bones[1].children[0]
    const skull: number[] = []
    const chest: number[] = []
    let flights = 0
    let airborne = false
    for (let i = 0; i < 64; i++) {
      sample(i / 64)
      skull.push(head.getWorldPosition(new THREE.Vector3()).y)
      chest.push(bones[1].getWorldPosition(new THREE.Vector3()).y)
      const feet = deerLegs.map(({ index }) =>
        bones[index + 2].getWorldPosition(new THREE.Vector3())
      )
      for (const side of [0, 1]) {
        expect(feet[side].z - feet[side + 2].z).toBeGreaterThan(0.11)
        const knee = bones[deerLegs[side + 2].index + 1]
        const hock = knee.children[0].getWorldPosition(new THREE.Vector3())
        expect(hock.distanceTo(feet[side + 2])).toBeCloseTo(
          Math.hypot(0.26, 0.05),
          2
        )
      }
      const clear = feet.every((foot) => foot.y > 0.06)
      if (clear && !airborne) flights++
      airborne = clear
    }
    const range = (values: number[]) =>
      Math.max(...values) - Math.min(...values)
    expect(flights).toBe(1)
    expect(range(chest)).toBeGreaterThan(0.13)
    expect(range(skull)).toBeLessThan(range(chest) / 2)
  }
)

it.each(['doe', 'stag'] as const)(
  '%s plants each hoof without slipping through the whole stance',
  (kind) => {
    const { bones, sample, duration } = instance(kind, 'Run')
    const speed = getMonsterDef(kind)!.runSpeed
    const touchdown = [29, 0, 6, 9]
    for (const [i, { index, footY }] of deerLegs.entries()) {
      const start = touchdown[i] / 32
      sample(start)
      const hoof = bones[index + 2]
      const planted = hoof.getWorldPosition(new THREE.Vector3())
      expect(planted.y).toBeCloseTo(footY / 100, 5)
      for (let frame = 1; frame <= 16; frame++) {
        const elapsed = frame / 64
        sample(start + elapsed)
        const position = hoof.getWorldPosition(new THREE.Vector3())
        position.z += elapsed * duration * speed
        expect(position.distanceTo(planted)).toBeLessThan(0.001)
      }
    }
  }
)

it('stag lowers its rack and drives forward at impact with its hind hooves planted', () => {
  const def = getMonsterDef('stag')!
  const { bones, sample, duration } = instance('stag', def.animAttack)
  const head = bones[1].children[0]
  const tip = () => head.localToWorld(new THREE.Vector3(0.31, 0.63, -0.37))
  sample(0)
  const rest = tip()
  const hind = deerLegs.slice(2).map(({ index }) => bones[index + 2])
  const planted = hind.map((bone) => bone.getWorldPosition(new THREE.Vector3()))
  sample(0.34)
  const lowered = tip()
  sample(def.attackImpactDelay / (1000 * duration))
  expect(tip().z).toBeGreaterThan(def.attackRange)
  expect(tip().y).toBeLessThan(rest.y - 0.7)
  expect(tip().y).toBeGreaterThan(0.85)
  expect(tip().y).toBeGreaterThan(lowered.y)
  for (let i = 0; i < 32; i++) {
    sample(i / 32)
    hind.forEach((bone, j) => {
      expect(
        bone.getWorldPosition(new THREE.Vector3()).distanceTo(planted[j])
      ).toBeLessThan(0.001)
    })
  }
})

it('boar sweeps its snout near the ground without shuffling its feet', () => {
  const { bones, sample } = instance('boar', 'Idle')
  const snout = () => bones[1].localToWorld(new THREE.Vector3(0, -0.255, 0.54))
  const feet = boarLegs.map(({ index }) => bones[index + 2])
  sample(0)
  const planted = feet.map((foot) => foot.getWorldPosition(new THREE.Vector3()))
  let left = 0
  let right = 0
  for (let i = 0; i < 60; i++) {
    sample(i / 60)
    const nose = snout()
    expect(nose.y).toBeGreaterThan(0)
    if (nose.y < 0.06) {
      left = Math.min(left, nose.x)
      right = Math.max(right, nose.x)
    }
    feet.forEach((foot, index) => {
      expect(
        foot.getWorldPosition(new THREE.Vector3()).distanceTo(planted[index])
      ).toBeLessThan(0.001)
    })
  }
  expect(right - left).toBeGreaterThan(0.14)
})

it.each([0.9, 1.1])(
  'keeps the boar hoof planted at %sx correction speed',
  (rate) => {
    const { bones, sample, duration } = instance('boar', 'Run')
    const hoof = bones[boarLegs[1].index + 2]
    const start = new THREE.Vector3()
    const step = getMonsterDef('boar')!.runSpeed * duration * 0.2
    const end = new THREE.Vector3(0, 0, step * rate)
    sample(0)
    const planted = hoof.getWorldPosition(new THREE.Vector3())
    sample(0.2 * movementRate(start, end, step))
    const moved = hoof.getWorldPosition(new THREE.Vector3()).add(end)
    expect(moved.distanceTo(planted)).toBeLessThan(0.001)
  }
)

it('boar keeps the rear hooves clear of the front pair as it gathers to gallop', () => {
  const { bones, sample } = instance('boar', 'Run')
  for (let i = 0; i < 64; i++) {
    sample(i / 64)
    const feet = boarLegs.map(({ index }) =>
      bones[index + 2].getWorldPosition(new THREE.Vector3())
    )
    expect(feet[0].z - feet[2].z).toBeGreaterThan(0.12)
    expect(feet[1].z - feet[3].z).toBeGreaterThan(0.12)
  }
})

it('boar rears on planted hind hooves then crashes onto its forelegs', () => {
  const { bones, sample, duration } = instance('boar', 'Die')
  const [front, , hind] = boarLegs.map(({ index }) => bones[index])
  const snout = () => bones[1].localToWorld(new THREE.Vector3(0, -0.19, 0.54))
  const hooves = () =>
    boarLegs.map(({ index }) =>
      bones[index + 2].getWorldPosition(new THREE.Vector3())
    )
  sample(0)
  const start = snout()
  const planted = hooves()
  sample(0.23 / duration)
  const raised = hooves()
  expect(snout().y).toBeGreaterThan(start.y + 0.75)
  for (const i of [0, 1]) {
    expect(raised[i].y).toBeGreaterThan(0.35)
    expect(raised[i + 2].distanceTo(planted[i + 2])).toBeLessThan(0.001)
  }
  sample(boarKneeImpact / duration)
  expect(snout().z).toBeGreaterThan(start.z + 0.1)
  expect(snout().y).toBeLessThan(0.1)
  expect(front.getWorldPosition(new THREE.Vector3()).y).toBeLessThan(
    hind.getWorldPosition(new THREE.Vector3()).y - 0.15
  )
  expect(bones[0].rotation.z).toBeLessThan(0.2)
})

it('boar rebounds on its shoulder, kicks once and settles on its side', () => {
  const { bones, sample, duration } = instance('boar', 'Die')
  const [, front, , hind] = boarLegs
  const position = (i: number) => bones[i].getWorldPosition(new THREE.Vector3())
  sample(boarSideImpact / duration)
  expect(bones[0].rotation.z).toBeGreaterThan(1.5)
  const shoulder = position(front.index)
  const forefoot = position(front.index + 2)
  sample(1.01 / duration)
  expect(position(front.index).y).toBeGreaterThan(shoulder.y + 0.09)
  expect(position(front.index + 2).z).toBeLessThan(forefoot.z - 0.05)
  const kick = position(hind.index + 2)
  sample(1.4 / duration)
  const rest = position(hind.index + 2)
  expect(rest.y).toBeLessThan(kick.y - 0.15)
  expect(rest.z).toBeGreaterThan(kick.z + 0.2)
  sample(0.999)
  expect(position(hind.index + 2).distanceTo(rest)).toBeLessThan(0.001)
  expect(bones[0].rotation.z).toBeGreaterThan(1.5)
})

it('boar drives its tusks up at impact with the hind hooves planted', () => {
  const def = getMonsterDef('boar')!
  const { bones, sample } = instance('boar', def.animAttack)
  const tusk = () => bones[1].localToWorld(new THREE.Vector3(0.12, -0.09, 0.35))
  const hoof = () =>
    bones[boarLegs[2].index + 2].getWorldPosition(new THREE.Vector3())
  sample(0)
  const rest = tusk()
  const planted = hoof()
  sample(0.25)
  const lowered = tusk()
  expect(lowered.y).toBeLessThan(rest.y - 0.1)
  sample(def.attackImpactDelay / attackMs.boar)
  expect(tusk().y).toBeGreaterThan(lowered.y + 0.25)
  expect(tusk().z).toBeGreaterThan(rest.z + 0.18)
  expect(hoof().distanceTo(planted)).toBeLessThan(0.001)
})

it.each(['doe', 'stag', 'boar'] as const)(
  '%s keeps both forelegs straight while bearing weight',
  (kind) => {
    const front = (kind === 'boar' ? boarLegs : deerLegs).slice(0, 2)
    for (const motion of ['Idle', 'Walk', 'Run']) {
      const { bones, sample } = instance(kind, motion)
      let bent = false
      for (let frame = 0; frame < 32; frame++) {
        sample(frame / 32)
        for (const { index, footY } of front) {
          const shoulder = bones[index].getWorldPosition(new THREE.Vector3())
          const knee = bones[index + 1].getWorldPosition(new THREE.Vector3())
          const hoof = bones[index + 2].getWorldPosition(new THREE.Vector3())
          if (motion === 'Idle') expect(shoulder.z).toBeCloseTo(hoof.z, 5)
          const axis = new THREE.Line3(shoulder, hoof)
          const offset = axis
            .closestPointToPoint(knee, true, new THREE.Vector3())
            .distanceTo(knee)
          if (hoof.y <= footY / 100 + 0.0001) expect(offset).toBeLessThan(0.001)
          else if (offset > 0.04) bent = true
        }
      }
      expect(bent).toBe(motion !== 'Idle')
    }
  }
)

it.each(['doe', 'stag'] as const)(
  '%s maps the coat across the width of the tail',
  (kind) => {
    const { mesh } = instance(kind, 'Idle')
    const { position, skinIndex, uv } = mesh.geometry.attributes
    let left = -1
    let right = -1
    for (let i = 0; i < position.count; i++) {
      if (skinIndex.getX(i) !== 2) continue
      if (left === -1 || position.getX(i) < position.getX(left)) left = i
      if (right === -1 || position.getX(i) > position.getX(right)) right = i
    }
    expect(uv.getY(right)).toBeCloseTo(uv.getY(left))
    expect(uv.getX(right) - uv.getX(left)).toBeGreaterThan(0.05)
  }
)

function coatSampler(mesh: THREE.SkinnedMesh) {
  const material = mesh.material as THREE.MeshStandardMaterial
  const normal = (material.normalMap as THREE.DataTexture).image
  const roughness = (material.roughnessMap as THREE.DataTexture).image
  const { uv } = mesh.geometry.attributes
  return (i: number) => {
    const x = Math.floor(uv.getX(i) * normal.width)
    const y = Math.floor(uv.getY(i) * normal.height)
    const pixel = y * normal.width + x
    const tilt = Math.abs(normal.data![4 * pixel] - 128)
    const relief = tilt + Math.abs(normal.data![4 * pixel + 1] - 128)
    const rx = Math.floor(uv.getX(i) * roughness.width)
    const ry = Math.floor(uv.getY(i) * roughness.height)
    return {
      x,
      tilt,
      relief,
      matte: roughness.data![4 * (ry * roughness.width + rx) + 1],
    }
  }
}

it.each(species)(
  '%s shares its PBR maps and keeps bare details smooth',
  (kind) => {
    const { mesh } = instance(kind, 'Idle')
    const material = mesh.material as THREE.MeshStandardMaterial
    const other = instance(kind, 'Run').mesh
      .material as THREE.MeshStandardMaterial
    const { uv, position } = mesh.geometry.attributes
    expect(uv.count).toBe(position.count)
    expect(uv.normalized).toBe(true)
    expect(uv.array).toBeInstanceOf(Uint16Array)
    expect(uv.array.every((value) => value < 65535)).toBe(true)
    for (const key of ['map', 'normalMap', 'roughnessMap'] as const) {
      const map = material[key]!
      expect(map.userData.mimeType).toBe('image/webp')
      expect(map).toBe(other[key])
      expect(map.generateMipmaps).toBe(true)
      expect(map.colorSpace).toBe(
        key === 'map' ? THREE.SRGBColorSpace : THREE.NoColorSpace
      )
    }
    const sample = coatSampler(mesh)
    let textured = 0
    let smooth = 0
    let hard = 0
    for (let i = 0; i < uv.count; i++) {
      const { x, relief, matte } = sample(i)
      if (relief > 10 && matte > 130) textured++
      if (kind !== 'boar' && x < 20) {
        expect(relief).toBe(0)
        if (matte < 100) smooth++
        else hard++
      }
    }
    expect(textured).toBeGreaterThan(30)
    if (kind !== 'boar') expect(smooth).toBeGreaterThan(0)
    if (kind === 'stag' || kind === 'bear' || kind === 'doe')
      expect(hard).toBeGreaterThan(0)
  }
)

it('keeps boar tusks free of bristles', () => {
  const { mesh } = instance('boar', 'Idle')
  const sample = coatSampler(mesh)
  const { uv, position, skinIndex } = mesh.geometry.attributes
  let varied = 0
  let smooth = 0
  for (let i = 0; i < uv.count; i++) {
    const { tilt, relief, matte } = sample(i)
    if (position.getY(i) > 0.65 && tilt > 10 && matte > 160) varied++
    if (
      skinIndex.getX(i) === 1 &&
      position.getZ(i) > 0.74 &&
      Math.abs(position.getX(i)) > 0.11
    ) {
      expect(relief).toBe(0)
      expect(matte).toBeLessThan(160)
      smooth++
    }
  }
  expect(varied).toBeGreaterThan(30)
  expect(smooth).toBeGreaterThan(0)
})

it('shares all coat maps between does and stags', () => {
  const doe = instance('doe', 'Idle').mesh
    .material as THREE.MeshStandardMaterial
  const stag = instance('stag', 'Idle').mesh
    .material as THREE.MeshStandardMaterial
  for (const key of ['map', 'normalMap', 'roughnessMap'] as const)
    expect(doe[key]).toBe(stag[key])
})

it.each(species)('%s preserves the source geometry', (kind) => {
  const { mesh } = sources.get(kind)!
  const loaded = templates.get(kind)!
  const result = loaded.scene.children[0] as typeof mesh
  const source = mesh.geometry.attributes
  const attrs = result.geometry.attributes
  expect(attrs.position.array).toEqual(source.position.array)
  for (const key of ['color', 'normal', 'uv', 'skinWeight']) {
    const input = source[key]
    const packed = attrs[key]
    const scale = key === 'color' ? result.material.color.r : 1
    expect(packed.normalized).toBe(true)
    expect(packed.array.BYTES_PER_ELEMENT).toBe(2)
    let error = 0
    for (let i = 0; i < input.count; i++)
      for (let c = 0; c < input.itemSize; c++)
        error = Math.max(
          error,
          Math.abs(input.getComponent(i, c) - scale * packed.getComponent(i, c))
        )
    expect(error).toBeLessThan(0.00002)
  }
})

it.each(species)('%s preserves the surface detail', (kind) => {
  const { mesh } = sources.get(kind)!
  const result = templates.get(kind)!.scene.children[0] as typeof mesh
  const { uv } = mesh.geometry.attributes
  expect(result.material.normalScale.equals(mesh.material.normalScale)).toBe(
    true
  )
  for (const key of ['map', 'normalMap', 'roughnessMap'] as const) {
    const original = (mesh.material[key] as THREE.DataTexture).image
    const decoded = (result.material[key] as THREE.DataTexture).image
    const roughness = key === 'roughnessMap'
    const factor = roughness ? 2 : 1
    expect(decoded.width * factor).toBe(original.width)
    expect(decoded.height * factor).toBe(original.height)
    const channels = roughness ? 1 : 3
    let squaredError = 0
    let maxError = 0
    for (let i = 0; i < uv.count; i++) {
      const x = Math.floor(uv.getX(i) * decoded.width)
      const y = Math.floor(uv.getY(i) * decoded.height)
      const pixel = y * decoded.width + x
      const start = 2 * (2 * y * original.width + 2 * x) + 1
      for (let c = 0; c < channels; c++) {
        const reference = roughness
          ? (original.data![start] +
              original.data![start + 2] +
              original.data![start + 2 * original.width] +
              original.data![start + 2 * original.width + 2]) /
            4
          : original.data![4 * pixel + c]
        const error = reference - decoded.data![4 * pixel + (roughness ? 1 : c)]
        maxError = Math.max(maxError, Math.abs(error))
        squaredError += error * error
      }
    }
    if (key === 'normalMap') expect(maxError).toBeLessThanOrEqual(6)
    else
      expect(Math.sqrt(squaredError / (channels * uv.count))).toBeLessThan(
        roughness ? 4 : 3
      )
  }
})

it.each(species)('%s preserves every animation keyframe', (kind) => {
  const { animations } = sources.get(kind)!
  const loaded = templates.get(kind)!
  for (const clip of animations) {
    const baked = loaded.animations.find((c) => c.name === clip.name)!
    expect(baked.duration).toBeCloseTo(clip.duration, 6)
    expect(baked.tracks.length).toBe(clip.tracks.length)
    for (const track of clip.tracks) {
      const copy = baked.tracks.find((t) => t.name === track.name)!
      expect(copy.times).toEqual(track.times)
      expect(copy.values).toEqual(track.values)
    }
  }
})

it.each(['Walk', 'Run'])(
  'stag keeps the antlers steady through each %s stride',
  (motion) => {
    const { bones, sample } = instance('stag', motion)
    const head = bones[1].children[0]
    const up = new THREE.Vector3(0, 1, 0)
    const q = new THREE.Quaternion()
    for (let i = 0; i < 64; i++) {
      sample(i / 64)
      const axis = up.clone().applyQuaternion(head.getWorldQuaternion(q))
      expect(axis.angleTo(up)).toBeLessThan(0.021)
    }
  }
)

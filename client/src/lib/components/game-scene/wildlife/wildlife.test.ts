import { expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { clone } from 'three/examples/jsm/utils/SkeletonUtils.js'
import { getMonsterDef } from '../../../data/monsterDefs'
import {
  monsterClipNames,
  preloadMonsterTypes,
} from '../../../utils/monsterPreload'
import attackMs from '../../../../../../data/monster_attack_clips.json'
import { species, type Species } from './models'
import { wildlifeModel } from './wildlife'
import { bearLegs } from './bearMotion'
import { crocodileLegs } from './crocodileMotion'
import { wolfLegs } from './wolfMotion'
import { boarLegs, deerLegs } from './hoofedMotion'
import { DoeTurn } from './doeTurn'
import { angleDelta } from '../../../utils/horseMovement'
import { foreleg, hindleg } from './rabbitHop'

function instance(kind: Species, motion: string) {
  const template = wildlifeModel(getMonsterDef(kind))!
  const scene = clone(template.scene)
  const mesh = scene.children[0] as THREE.SkinnedMesh
  const mixer = new THREE.AnimationMixer(scene)
  const clip = template.animations.find((c) => c.name === motion)!
  mixer.clipAction(clip).play()
  return {
    mesh,
    bones: mesh.skeleton.bones,
    duration: clip.duration,
    sample(phase: number) {
      mixer.setTime(phase * clip.duration)
      scene.updateMatrixWorld(true)
    },
  }
}

it('preloads wildlife without requesting model files', () => {
  const load = vi.fn()
  preloadMonsterTypes([...species], load)
  expect(load).not.toHaveBeenCalled()
  expect(wildlifeModel(getMonsterDef('kobold'))).toBeUndefined()
})

it.each(species)(
  '%s uses the server clips and an independent, targetable rig',
  (kind) => {
    const def = getMonsterDef(kind)!
    const template = wildlifeModel(def)!
    const clips = template.animations
    expect(new Set(clips.map((c) => c.name))).toEqual(
      new Set(monsterClipNames(def))
    )
    expect(clips.every((c) => c.validate())).toBe(true)
    expect(clips.find((c) => c.name === def.animAttack)!.duration * 1000).toBe(
      attackMs[kind]
    )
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
  const { animations } = wildlifeModel(def)!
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

it.each(['Walk', 'Run'])(
  'wolf %s preserves leg lengths and gallops only when running',
  (motion) => {
    const { bones, sample } = instance('wolf', motion)
    let airborne = false
    for (let i = 0; i < 32; i++) {
      sample(i / 32)
      const heights = wolfLegs.map(({ index, lower }) => {
        const shin = bones[index + 1]
        const paw = bones[index + 2]
        expect(shin.position.distanceTo(paw.position)).toBeCloseTo(
          lower / 100,
          5
        )
        return paw.getWorldPosition(new THREE.Vector3()).y
      })
      if (Math.min(...heights) > 0.052) airborne = true
    }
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
  const run = wildlifeModel(def)!.animations.find(
    (c) => c.name === def.animRun
  )!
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

it.each([
  ['bear', bearLegs],
  ['doe', deerLegs],
  ['stag', deerLegs],
  ['boar', boarLegs],
  ['wolf', wolfLegs],
] as const)(
  '%s stays grounded without stretching its limbs during the fall',
  (kind, legs) => {
    const { bones, mesh, sample, duration } = instance(kind, 'Die')
    const frames = Math.max(32, Math.ceil(duration * 30))
    for (let i = 0; i <= frames; i++) {
      sample(Math.min(i / frames, 0.999))
      mesh.computeBoundingBox()
      expect(Math.abs(mesh.boundingBox!.min.y)).toBeLessThan(0.02)
      for (const { index, upper, lower } of legs) {
        const knee = bones[index + 1].position
        expect(knee.distanceTo(bones[index].position)).toBeCloseTo(
          upper / 100,
          5
        )
        expect(knee.distanceTo(bones[index + 2].position)).toBeCloseTo(
          lower / 100,
          5
        )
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

it.each(['walk', 'run'] as const)(
  'doe leads a %s turn with its neck without changing the stride',
  (state) => {
    const clip = state === 'walk' ? 'Walk' : 'Run'
    const straight = instance('doe', clip)
    const turning = instance('doe', clip)
    const turn = new DoeTurn(turning.mesh)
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
      for (const { index } of deerLegs) {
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

it('doe follows the short arc across ±π and finishes turning after stopping', () => {
  const results = [30, 60, 120].map((fps) => {
    const turn = new DoeTurn(instance('doe', 'Walk').mesh)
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
})

it('doe bounds once per stride and keeps its head steady', () => {
  const { bones, sample } = instance('doe', 'Run')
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
  const range = (values: number[]) => Math.max(...values) - Math.min(...values)
  expect(flights).toBe(1)
  expect(range(chest)).toBeGreaterThan(0.13)
  expect(range(skull)).toBeLessThan(range(chest) / 2)
})

it('doe plants each hoof without slipping through the whole stance', () => {
  const { bones, sample, duration } = instance('doe', 'Run')
  const speed = getMonsterDef('doe')!.runSpeed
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

it('shares the deer coat and maps each face to its own eye markings', () => {
  const coat = (kind: Species) => {
    const { mesh } = instance(kind, 'Idle')
    const map = (mesh.material as THREE.MeshStandardMaterial).map
    expect(map).toBeInstanceOf(THREE.DataTexture)
    expect(mesh.geometry.attributes.uv.count).toBe(
      mesh.geometry.attributes.position.count
    )
    return map
  }
  expect(coat('doe')).toBe(coat('stag'))
  expect(coat('boar')).not.toBe(coat('doe'))
})

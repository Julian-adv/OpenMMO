import { hoofedHitDuration } from '../../src/lib/components/game-scene/wildlife/motion'
import { crocodileBite, crocodileRun, crocodileStride } from './crocodileMotion'
import {
  bearDeath,
  bearIdle,
  bearMotion,
  bearStride,
  bearSwipe,
} from './bearMotion'
import * as THREE from 'three'
import type { MonsterDefinition } from '../../src/lib/data/monsterDefs'
import { sculptAnimal, type Species } from './models'
import { isDeer, isHoofed } from '../../src/lib/types/Monster'
import { deerFall, deerFallDuration, deerHit } from './deerReactions'
import {
  foxDeath,
  foxDeathDuration,
  foxLegs,
  foxRun,
  foxStride,
} from './foxMotion'
import { deerRun } from './deerRun'
import { rabbitDeath, rabbitDeathDuration } from './rabbitDeath'
import { rabbitHop, rabbitStride } from './rabbitHop'
import {
  boarStrike,
  boarFall,
  boarFallDuration,
  boarHit,
  boarIdle,
  boarStride,
} from './boarMotion'
import { stagStrike, boarStrides, deerStrides, deerWalk } from './hoofedMotion'
import {
  wolfDeath,
  wolfDeathDuration,
  wolfIdle,
  wolfStride,
  wolfStrides,
} from './wolfMotion'

const tau = 2 * Math.PI
const strideLengths: Record<Species, [number, number]> = {
  rabbit: [rabbitStride, rabbitStride],
  doe: deerStrides,
  stag: deerStrides,
  boar: boarStrides,
  fox: [0.48, foxStride],
  wolf: wolfStrides,
  bear: [1, bearStride],
  crocodile: [0.36, crocodileStride],
}

function stride(
  kind: Species,
  bones: THREE.Bone[],
  phase: number,
  running: boolean
) {
  const [body, head, tail] = bones
  if (kind === 'rabbit') return rabbitHop(bones, phase)
  if (kind === 'boar') return boarStride(bones, phase, running)
  if (isDeer(kind))
    return running
      ? deerRun(bones, phase, kind === 'stag')
      : deerWalk(bones, phase, kind === 'stag')
  if (kind === 'wolf') return wolfStride(bones, phase, running)
  if (kind === 'bear') return bearMotion(bones, phase, running)
  if (kind === 'fox' && running) return foxRun(bones, phase)
  if (kind === 'crocodile' && running) return crocodileRun(bones, phase)

  const low = kind === 'crocodile'
  const t = phase * tau
  const height = bones[3].position.y
  for (let i = 0; i < 4; i++) {
    const leg = bones[kind === 'fox' ? foxLegs[i].index : i + 3]
    const step = t + (i === 0 || i === 3 ? 0 : Math.PI)
    leg.rotation.x = 0.32 * Math.sin(step)
    leg.position.y +=
      height *
      (Math.cos(leg.rotation.x) - 1 + 0.17 * Math.max(0, -Math.cos(step)))
  }
  head.rotation.x = 0.05 * Math.cos(2 * t)
  tail.rotation.y = (low ? 0.22 : 0.14) * Math.sin(t)
  if (low) {
    body.rotation.y = -0.08 * Math.sin(t)
    head.rotation.y = tail.rotation.y
  }
}

export function buildModel(kind: Species, def: MonsterDefinition) {
  const { geometry, pivots, parents, coat } = sculptAnimal(kind)
  const material = new THREE.MeshStandardMaterial({
    vertexColors: true,
    roughness: 1,
    ...coat,
  })
  const mesh = new THREE.SkinnedMesh(geometry, material)
  const bones = pivots.map((_, i) => {
    const bone = new THREE.Bone()
    bone.name = `joint${i}`
    return bone
  })
  const [body, head, tail] = bones
  const unitScale = new THREE.Vector3(1, 1, 1)
  const reset = () => {
    bones.forEach((bone, i) => {
      bone.position.fromArray(pivots[i]).multiplyScalar(0.01)
      bone.quaternion.identity()
      bone.scale.copy(unitScale)
    })
  }
  reset()
  mesh.add(body)
  for (let i = 1; i < bones.length; i++) bones[parents[i]].add(bones[i])
  mesh.bind(new THREE.Skeleton(bones))

  function clip(name: string, duration: number, pose: (phase: number) => void) {
    const frames = Math.max(32, Math.ceil(duration * 30))
    const times = new Float32Array(frames + 1)
    const tracks = bones.map((bone) => ({
      bone,
      position: new Float32Array(times.length * 3),
      scale: undefined as Float32Array | undefined,
      quaternion: new Float32Array(times.length * 4),
    }))
    for (let i = 0; i <= frames; i++) {
      times[i] = (duration * i) / frames
      reset()
      pose(i / frames)
      for (const track of tracks) {
        const { bone } = track
        bone.position.toArray(track.position, i * 3)
        bone.quaternion.toArray(track.quaternion, i * 4)
        if (!bone.scale.equals(unitScale)) {
          track.scale ??= new Float32Array(times.length * 3).fill(1)
          bone.scale.toArray(track.scale, i * 3)
        }
      }
    }
    reset()
    const keys: THREE.KeyframeTrack[] = []
    for (const track of tracks) {
      for (const property of ['position', 'scale', 'quaternion'] as const) {
        const values = track[property]
        const rotation = property === 'quaternion'
        const size = rotation ? 4 : 3
        if (!values?.some((value, i) => value !== values[i % size])) continue
        const Track = rotation
          ? THREE.QuaternionKeyframeTrack
          : THREE.VectorKeyframeTrack
        keys.push(new Track(track.bone.name + '.' + property, times, values))
      }
    }
    return new THREE.AnimationClip(name, duration, keys).optimize()
  }

  const [walk, run] = strideLengths[kind]
  const low = kind === 'crocodile'
  const deer = isDeer(kind)
  const height = head.position.y

  function deathClip() {
    if (kind === 'rabbit')
      return clip('Die', rabbitDeathDuration, (p) => rabbitDeath(mesh, p))
    if (kind === 'boar')
      return clip('Die', boarFallDuration, (p) => boarFall(bones, p))
    if (deer)
      return clip('Die', deerFallDuration, (p) =>
        deerFall(bones, p, kind === 'stag')
      )
    if (kind === 'fox')
      return clip('Die', foxDeathDuration, (p) => foxDeath(bones, p))
    if (kind === 'bear') return clip('Die', 2, (p) => bearDeath(bones, p))
    if (kind === 'wolf')
      return clip('Die', wolfDeathDuration, (p) => wolfDeath(bones, p))
    return clip('Die', 0.72, (p) => {
      const fall = THREE.MathUtils.smoothstep(p, 0, 0.9)
      body.rotation.z = (fall * Math.PI) / 2
      body.position.y = Math.sin(body.rotation.z) * 0.43
      body.position.x = fall * height * 0.6
      head.rotation.x = 0.28 * fall
    })
  }

  const animations = [
    clip('Idle', 6, (p) => {
      if (kind === 'boar') return boarIdle(bones, p)
      if (kind === 'wolf') return wolfIdle(bones, p)
      if (kind === 'bear') return bearIdle(bones, p)
      const t = p * tau
      head.rotation.x =
        (low ? -0.05 : 0.36) * Math.max(0, Math.sin(t)) ** 3 +
        0.04 * Math.sin(t * 4)
      head.rotation.y = (low ? 0.12 : 0.45) * Math.sin(t * 2) * Math.sin(t)
      if (kind === 'stag') {
        head.rotation.x *= 0.72
        head.children[0].rotation.x = -0.42 * head.rotation.x
        head.children[0].rotation.y =
          0.065 * Math.sin(2 * t + 0.35) * Math.sin(t)
      }
      tail.rotation.y = (low ? 0.06 : 0.27) * Math.sin(t * 3)
    }),
    clip('Walk', walk / def.walkSpeed, (p) => stride(kind, bones, p, false)),
    clip('Run', run / def.runSpeed, (p) => stride(kind, bones, p, true)),
    clip('Attack', (def.attackImpactDelay * 2) / 1000, (p) => {
      if (kind === 'crocodile') return crocodileBite(bones, p)
      if (kind === 'bear') return bearSwipe(bones, p)
      if (kind === 'boar') return boarStrike(bones, p)
      if (kind === 'stag') return stagStrike(bones, p)
      const thrust = Math.sin(Math.PI * p) ** 5
      const windup = Math.sin(tau * p)
      body.position.z = 0.28 * thrust - 0.08 * windup
      body.position.y = height * 0.06 * thrust
      head.rotation.x = 0.28 * thrust - 0.19 * windup
      tail.rotation.y = 0.32 * windup
    }),
    clip('Hit', isHoofed(kind) ? hoofedHitDuration : 0.28, (p) => {
      if (kind === 'boar') return boarHit(bones, p)
      if (deer) return deerHit(bones, p)
      const recoil = Math.sin(Math.PI * p)
      body.position.z = -0.1 * recoil
      head.rotation.x = -0.25 * recoil
    }),
    deathClip(),
  ]
  return { mesh, animations }
}

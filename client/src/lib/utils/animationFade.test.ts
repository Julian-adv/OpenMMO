import * as THREE from 'three'
import { describe, expect, it } from 'vitest'
import { transitionMixerAction } from './animationFade'

function makeSetup() {
  const root = new THREE.Object3D()
  const mixer = new THREE.AnimationMixer(root)
  const clip = (name: string, x: number) =>
    new THREE.AnimationClip(name, 1, [
      new THREE.VectorKeyframeTrack('.position', [0, 1], [x, 0, 0, x, 0, 0]),
    ])
  return {
    root,
    mixer,
    active: new Set<THREE.AnimationAction>(),
    run: mixer.clipAction(clip('run', 0)),
    idle: mixer.clipAction(clip('idle', 10)),
    slash: mixer.clipAction(clip('slash', 20)),
  }
}

describe('transitionMixerAction', () => {
  it('fades out a partially blended idle clip from its current weight instead of snapping to 1', () => {
    const { root, mixer, active, run, idle, slash } = makeSetup()
    transitionMixerAction(active, run, 0.3, { preserveLoopTime: true })
    mixer.update(0.1)
    expect(root.position.x).toBeCloseTo(0, 5)

    transitionMixerAction(active, idle, 0.3, { preserveLoopTime: true })
    mixer.update(0.045)
    const idleWeightBeforeSlash = idle.getEffectiveWeight()
    expect(idleWeightBeforeSlash).toBeCloseTo(0.15, 3)

    transitionMixerAction(active, slash, 0.1)
    mixer.update(0.016)
    expect(idle.getEffectiveWeight()).toBeLessThan(idleWeightBeforeSlash)
    expect(
      run.getEffectiveWeight() +
        idle.getEffectiveWeight() +
        slash.getEffectiveWeight()
    ).toBeCloseTo(1, 5)

    mixer.update(0.1)
    expect(slash.getEffectiveWeight()).toBeCloseTo(1, 5)
    expect(idle.getEffectiveWeight()).toBe(0)
    expect(run.getEffectiveWeight()).toBe(0)
    expect(root.position.x).toBeCloseTo(20, 5)
  })

  it('preserves loop time and pose continuity when bouncing back to an active loop clip', () => {
    const { root, mixer, active, run, idle } = makeSetup()
    transitionMixerAction(active, idle, 0.3, { preserveLoopTime: true })
    mixer.update(0.4)
    transitionMixerAction(active, run, 0.3, { preserveLoopTime: true })
    mixer.update(0.06)
    const beforeX = root.position.x
    const beforeIdleTime = idle.time

    transitionMixerAction(active, idle, 0.2, { preserveLoopTime: true })
    mixer.update(0)
    expect(idle.time).toBeCloseTo(beforeIdleTime, 5)
    expect(root.position.x).toBeCloseTo(beforeX, 5)

    mixer.update(0.21)
    expect(root.position.x).toBeCloseTo(10, 5)
    expect(run.getEffectiveWeight()).toBe(0)
  })
})

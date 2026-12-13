import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { clone } from 'three/examples/jsm/utils/SkeletonUtils.js'
import { disposeObjectTree } from './disposeObjectTree'

export const PUPPY_PATH = '/models/pets/puppy.glb'
export const PUPPY_HEIGHT = 0.64

export class PuppyModel {
  readonly root: THREE.Object3D
  private readonly mixer: THREE.AnimationMixer
  private current?: THREE.AnimationAction
  private pickup = 0

  constructor(gltf: GLTF) {
    this.root = clone(gltf.scene)
    this.root.animations = gltf.animations
    this.mixer = new THREE.AnimationMixer(this.root)
    this.play('idle')
  }

  private play(name: string, rate = 1) {
    if (this.current?.getClip().name !== name) {
      const next = this.mixer.clipAction(name)
      if (!next) return
      this.current?.fadeOut(0.1)
      this.current = next.reset().setEffectiveWeight(1).fadeIn(0.1).play()
    }
    this.current.timeScale = rate
  }

  get pickingUp() {
    return this.pickup > 0
  }

  pickUp() {
    this.pickup = 0.48
    this.play('fetch')
  }

  update(dt: number, speed: number) {
    this.pickup = Math.max(0, this.pickup - dt)
    if (this.pickingUp) this.play('fetch', 1.15)
    else if (speed > 1.8)
      this.play('run', THREE.MathUtils.clamp(speed / 1.45, 1, 2.3))
    else if (speed > 0.01)
      this.play('walk', THREE.MathUtils.clamp(speed / 0.34, 0.7, 1.9))
    else this.play('idle')
    this.mixer.update(dt)
  }

  dispose() {
    this.mixer.stopAllAction()
    this.mixer.uncacheRoot(this.root)
    this.root.traverse((node) => {
      if (node instanceof THREE.SkinnedMesh) node.skeleton.dispose()
    })
    disposeObjectTree(this.root)
    this.root.removeFromParent()
  }
}

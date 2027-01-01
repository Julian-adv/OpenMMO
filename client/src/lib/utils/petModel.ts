import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { clone } from 'three/examples/jsm/utils/SkeletonUtils.js'
import type { PetKind } from '../network/networkTypes'
import { disposeObjectTree } from './disposeObjectTree'

const RUN_RATE = 0.68

export const PET_MODELS = {
  puppy: { path: '/models/pets/puppy.glb', height: 0.62, scale: 1 },
  kitten: { path: '/models/pets/kitten.glb', height: 0.55, scale: 1 },
  crow: { path: '/models/pets/crow.glb', height: 0.41, scale: 0.85 },
}

const surfaces = new WeakMap<THREE.Object3D, Promise<void>>()

export function preparePetSurface(scene: THREE.Object3D, kind: PetKind) {
  const pending = surfaces.get(scene)
  if (pending) return pending

  const coat = scene
    .getObjectsByProperty('isMesh', true)
    .filter((obj) => obj instanceof THREE.Mesh)
    .flatMap((mesh) => mesh.material)
    .find(
      (mat): mat is THREE.MeshStandardMaterial =>
        mat instanceof THREE.MeshStandardMaterial && mat.map !== null
    )
  if (!coat) return

  const loader = new THREE.TextureLoader()
  const base = `/textures/pets/${kind}`
  const ready = Promise.all([
    loader.loadAsync(`${base}-normal.webp`),
    loader.loadAsync(`${base}-ao-roughness.webp`),
  ])
    .then(([normal, response]) => {
      normal.flipY = response.flipY = false
      coat.normalMap = normal
      coat.aoMap = coat.roughnessMap = response
      coat.roughness = 1
      coat.needsUpdate = true
    })
    .catch((error) => {
      surfaces.delete(scene)
      console.warn(`Failed to load ${kind} surface maps`, error)
    })
  surfaces.set(scene, ready)
  return ready
}

export class PetModel {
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

  animate(name: string, dt: number, progress?: number) {
    this.play(name, progress === undefined ? 1 : 0)
    if (this.current && progress !== undefined) {
      this.current.time =
        this.current.getClip().duration * Math.min(progress, 0.9999)
    }
    this.mixer.update(dt)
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
      this.play('run', Math.max(1.1, Math.min(speed / 1.45, 2.3) * RUN_RATE))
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

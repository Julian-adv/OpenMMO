import * as THREE from 'three'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import { attribute, texture } from 'three/tsl'

export const PARTICLE_OPACITY_ATTR = 'aParticleOpacity'
export const ZERO_PARTICLE_MATRIX = new THREE.Matrix4().makeScale(0, 0, 0)

export function createParticleInstancedMesh(
  material: THREE.Material,
  width: number,
  height: number,
  count: number
): THREE.InstancedMesh {
  const geom = new THREE.PlaneGeometry(width, height)
  geom.setAttribute(
    PARTICLE_OPACITY_ATTR,
    new THREE.InstancedBufferAttribute(new Float32Array(count), 1)
  )
  const mesh = new THREE.InstancedMesh(geom, material, count)
  mesh.frustumCulled = false
  mesh.castShadow = false
  mesh.receiveShadow = false
  for (let i = 0; i < count; i++) mesh.setMatrixAt(i, ZERO_PARTICLE_MATRIX)
  return mesh
}

export function createWindParticleMaterial(
  alphaMap: THREE.Texture
): MeshBasicNodeMaterial {
  const tex = texture(alphaMap)
  return new MeshBasicNodeMaterial({
    side: THREE.DoubleSide,
    transparent: true,
    depthWrite: false,
    alphaTest: 0.01,
    colorNode: tex.rgb,
    opacityNode: tex.a.mul(attribute(PARTICLE_OPACITY_ATTR, 'float')),
  })
}

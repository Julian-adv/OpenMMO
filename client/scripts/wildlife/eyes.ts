import * as THREE from 'three'
import type { Ring } from './models'

export const eyeProfiles = {
  rabbit: {
    center: [6.6, 27.7, 22.5],
    normal: [1, 0.2, 0.54],
    width: 1.62,
    height: 1.37,
    slope: 0.08,
    pupil: 0.67,
    iris: 0x744329,
  },
  fox: {
    center: [5.26, 51.24, 40.87],
    normal: [1, 0.36, 0.91],
    width: 1.58,
    height: 0.84,
    slope: 0.2,
    pupil: 0.37,
    iris: 0xc37a25,
  },
  wolf: {
    center: [8.56, 80.3, 71.55],
    normal: [1, 0.36, 0.98],
    width: 2.52,
    height: 1.33,
    slope: 0.19,
    pupil: 0.62,
    iris: 0xc98735,
  },
  crocodile: {
    center: [13.4, 35.65, 92.6],
    normal: [1, 0.55, 0.84],
    width: 2.73,
    height: 1.63,
    slope: 0.06,
    pupil: 0.24,
    iris: 0xc6a349,
  },
}
export type EyeKind = keyof typeof eyeProfiles

function eyeRings(profile: (typeof eyeProfiles)[EyeKind]): Ring[] {
  const { width, height, iris, pupil } = profile
  const dark = 0x211812
  const black = 0x0e0c0b
  const shine = 0xe9deca
  return [
    [-0.055, 0, width * 1.12, height * 1.15, dark],
    [0.038, 0, width, height, dark],
    [0.062, 0, width * 0.84, height * 0.81, black],
    [0.085, 0, height * 0.95, height * 0.76, iris],
    [0.104, 0, height * (pupil + 0.07), height * 0.69, iris],
    [0.11, 0, height * pupil, height * 0.62, black],
    [0.12, height * 0.28, height * 0.155, height * 0.155, black],
    [0.121, height * 0.28, height * 0.095, height * 0.095, shine],
    [0.122, height * 0.28, 0, 0, shine],
  ]
}

// Project each lid onto the head before adding the shallow cornea.
export function eyeProjector(
  kind: EyeKind,
  positions: number[],
  indices: number[],
  colors: number[]
) {
  const profile = eyeProfiles[kind]
  const taper = kind === 'rabbit' ? 0.08 : 0.28
  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute(
    'position',
    new THREE.Float32BufferAttribute(positions, 3)
  )
  geometry.setIndex(indices)
  const face = new THREE.Mesh(geometry)
  const ray = new THREE.Raycaster()
  const center = new THREE.Vector3()
    .fromArray(profile.center)
    .multiplyScalar(0.01)
  const normal = new THREE.Vector3().fromArray(profile.normal).normalize()
  const across = new THREE.Vector3(normal.z, 0, -normal.x).normalize()
  const up = new THREE.Vector3().crossVectors(normal, across)
  ray.ray.direction.copy(normal).negate()
  function project(i: number, side: number) {
    const u = positions[i] * side
    const v = positions[i + 1]
    const depth = positions[i + 2] * 100
    const lid = 1 - THREE.MathUtils.smoothstep(depth, 0.062, 0.105)
    const opening = v * (1 - taper * lid * ((u * 100) / profile.width) ** 2)
    const height = opening + u * profile.slope * (0.6 + 0.4 * lid)
    ray.ray.origin
      .copy(center)
      .addScaledVector(across, u)
      .addScaledVector(up, height)
      .addScaledVector(normal, 0.12)
    const hit = ray.intersectObject(face, false)[0]
    if (!hit) throw new Error(`Eye misses ${kind} head`)
    const point = hit.point.addScaledVector(
      normal,
      (depth * profile.height) / 100
    )
    positions[i] = point.x * side
    positions[i + 1] = point.y
    positions[i + 2] = point.z
    const shade =
      1 -
      0.78 * THREE.MathUtils.smoothstep((v * 100) / profile.height, -0.42, 0.72)
    for (let c = 0; c < 3; c++) colors[i + c] *= shade
  }
  return { rings: eyeRings(profile), project }
}

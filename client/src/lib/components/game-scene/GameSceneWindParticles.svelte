<script lang="ts">
  import { onDestroy } from 'svelte'
  import { T } from '@threlte/core'
  import * as THREE from 'three'
  import {
    loadAlphaTexture,
    type WindState,
  } from '../../shaders/grass-material'
  import {
    createParticleInstancedMesh,
    createWindParticleMaterial,
    PARTICLE_OPACITY_ATTR,
    ZERO_PARTICLE_MATRIX,
  } from '../../shaders/wind-particle-material'
  import { windLeafSeason } from '../../utils/foliageSeason'
  import { pickRandom } from '../../utils/randomUtils'

  interface Props {
    playerPosition?: THREE.Vector3 | null
  }

  let { playerPosition = null }: Props = $props()

  const MAX_PER_TYPE = 60
  const WIND_SPAWN_THRESHOLD = 0.4
  const GRASS_COUNT_THRESHOLD = 20
  const SPAWN_RADIUS = 20
  const SPAWN_HEIGHT_MIN = 1.5
  const SPAWN_HEIGHT_MAX = 5.0

  const AUTUMN_LEAF_COLORS = [
    '#c8401a',
    '#e07a1f',
    '#d9a441',
    '#a8622c',
    '#7d4a26',
  ].map((hex) => new THREE.Color(hex))
  const WINTER_LEAF_COLORS = ['#a8622c', '#8f5626', '#7d4a26', '#663d21'].map(
    (hex) => new THREE.Color(hex)
  )

  const PARTICLE_TYPES = ['dandelion', 'grass', 'petal', 'leaf'] as const
  type ParticleType = (typeof PARTICLE_TYPES)[number]

  interface ParticleSpec {
    url: string
    width: number
    height: number
    vyMin: number
    vySpan: number
    ageMin: number
    ageSpan: number
    scaleMin: number
    scaleSpan: number
    spinMin: number
    spinSpan: number
    gravity: number
    minVy: number
    freqX: number
    ampX: number
    freqZ: number
    phaseZ: number
    ampZ: number
  }

  interface Particle {
    alive: boolean
    age: number
    maxAge: number
    x: number
    y: number
    z: number
    vx: number
    vy: number
    vz: number
    baseScale: number
    phase: number
    fadeStart: number
    rot: number
    rotSpeed: number
  }

  interface Channel {
    spec: ParticleSpec
    pool: Particle[]
    tex: THREE.Texture | null
    mesh: THREE.InstancedMesh | null
    opacityAttr: THREE.InstancedBufferAttribute | null
    alive: number
  }

  const SPECS: Record<ParticleType, ParticleSpec> = {
    dandelion: {
      url: '/textures/dandelion-seed.png',
      width: 1,
      height: 1,
      vyMin: 0.02,
      vySpan: 0.08,
      ageMin: 5,
      ageSpan: 4,
      scaleMin: 0.25,
      scaleSpan: 0.15,
      spinMin: 0,
      spinSpan: 0,
      gravity: 0,
      minVy: -0.15,
      freqX: 2.5,
      ampX: 0.2,
      freqZ: 2.0,
      phaseZ: 0.7,
      ampZ: 0.15,
    },
    grass: {
      url: '/textures/grass-leaf.png',
      width: 0.4,
      height: 1,
      vyMin: -0.05,
      vySpan: -0.1,
      ageMin: 3,
      ageSpan: 4,
      scaleMin: 0.15,
      scaleSpan: 0.1,
      spinMin: 1.5,
      spinSpan: 3.0,
      gravity: 0.3,
      minVy: -0.5,
      freqX: 4.0,
      ampX: 0.4,
      freqZ: 3.0,
      phaseZ: 1.3,
      ampZ: 0.25,
    },
    petal: {
      url: '/textures/petal.png',
      width: 0.5,
      height: 0.7,
      vyMin: -0.02,
      vySpan: -0.08,
      ageMin: 4,
      ageSpan: 4,
      scaleMin: 0.18,
      scaleSpan: 0.12,
      spinMin: 1.0,
      spinSpan: 2.5,
      gravity: 0.15,
      minVy: -0.35,
      freqX: 2.0,
      ampX: 0.35,
      freqZ: 1.8,
      phaseZ: 0.9,
      ampZ: 0.3,
    },
    leaf: {
      url: '/textures/fallen-leaf.png',
      width: 1,
      height: 1,
      vyMin: -0.05,
      vySpan: -0.15,
      ageMin: 4,
      ageSpan: 4,
      scaleMin: 0.24,
      scaleSpan: 0.14,
      spinMin: 1.0,
      spinSpan: 3.0,
      gravity: 0.25,
      minVy: -0.5,
      freqX: 2.4,
      ampX: 0.5,
      freqZ: 2.0,
      phaseZ: 0.9,
      ampZ: 0.4,
    },
  }

  function createPool(): Particle[] {
    return Array.from({ length: MAX_PER_TYPE }, () => ({
      alive: false,
      age: 0,
      maxAge: 0,
      x: 0,
      y: 0,
      z: 0,
      vx: 0,
      vy: 0,
      vz: 0,
      baseScale: 0,
      phase: 0,
      fadeStart: 0.7,
      rot: 0,
      rotSpeed: 0,
    }))
  }

  const channels = Object.fromEntries(
    PARTICLE_TYPES.map((type) => [
      type,
      {
        spec: SPECS[type],
        pool: createPool(),
        tex: null,
        mesh: null,
        opacityAttr: null,
        alive: 0,
      } satisfies Channel,
    ])
  ) as Record<ParticleType, Channel>

  const particleGroup = new THREE.Group()
  let loading = false
  let ready = false
  let destroyed = false

  onDestroy(() => {
    destroyed = true
    for (const type of PARTICLE_TYPES) {
      const ch = channels[type]
      if (ch.mesh) {
        ch.mesh.removeFromParent()
        ch.mesh.dispose()
        ch.mesh.geometry.dispose()
        ;(ch.mesh.material as THREE.Material).dispose()
      }
      ch.tex?.dispose()
    }
  })

  function ensureReady(): boolean {
    if (ready) return true
    if (!loading) {
      loading = true
      Promise.all(
        PARTICLE_TYPES.map((type) => loadAlphaTexture(SPECS[type].url))
      ).then((textures) => {
        if (destroyed) {
          for (const tex of textures) tex.dispose()
          return
        }
        for (let i = 0; i < PARTICLE_TYPES.length; i++) {
          const type = PARTICLE_TYPES[i]
          const ch = channels[type]
          const tex = textures[i]
          const mesh = createParticleInstancedMesh(
            createWindParticleMaterial(tex),
            ch.spec.width,
            ch.spec.height,
            MAX_PER_TYPE
          )
          if (type === 'leaf') mesh.setColorAt(0, AUTUMN_LEAF_COLORS[0])
          ch.tex = tex
          ch.mesh = mesh
          ch.opacityAttr = mesh.geometry.getAttribute(
            PARTICLE_OPACITY_ATTR
          ) as THREE.InstancedBufferAttribute
        }
        ready = true
      })
    }
    return false
  }

  export function getGroup(): THREE.Group {
    return particleGroup
  }

  const tmpMatrix = new THREE.Matrix4()
  const tmpQuat = new THREE.Quaternion()
  const tmpSpinQuat = new THREE.Quaternion()
  const tmpFinalQuat = new THREE.Quaternion()
  const Z_AXIS = new THREE.Vector3(0, 0, 1)
  const tmpPos = new THREE.Vector3()
  const tmpScale = new THREE.Vector3()
  let spawnAccumulator = 0

  function spawnParticle(
    type: ParticleType,
    windState: WindState,
    px: number,
    py: number,
    pz: number,
    leafDry = 0
  ) {
    const ch = channels[type]
    const slot = ch.pool.findIndex((p) => !p.alive)
    if (slot === -1) return

    const { spec } = ch
    const p = ch.pool[slot]
    const angle = Math.random() * Math.PI * 2
    const dist = Math.random() * SPAWN_RADIUS
    const minH = type === 'leaf' ? 1.5 - leafDry * 0.9 : SPAWN_HEIGHT_MIN
    const maxH = type === 'leaf' ? 5.0 - leafDry * 2.6 : SPAWN_HEIGHT_MAX

    p.x = px + Math.cos(angle) * dist
    p.z = pz + Math.sin(angle) * dist
    p.y = py + minH + Math.random() * (maxH - minH)

    const spread = 0.8 + Math.random() * 0.8
    const deviationAngle = (Math.random() - 0.5) * Math.PI * 0.6
    const cosD = Math.cos(deviationAngle)
    const sinD = Math.sin(deviationAngle)
    const windSpeed = windState.windStrength * 2.0 * spread
    p.vx = (windState.windDirX * cosD - windState.windDirZ * sinD) * windSpeed
    p.vz = (windState.windDirX * sinD + windState.windDirZ * cosD) * windSpeed

    p.vy = spec.vyMin + Math.random() * spec.vySpan
    p.maxAge = spec.ageMin + Math.random() * spec.ageSpan
    p.baseScale = spec.scaleMin + Math.random() * spec.scaleSpan
    if (spec.spinSpan > 0) {
      p.rot = Math.random() * Math.PI * 2
      p.rotSpeed =
        (spec.spinMin + Math.random() * spec.spinSpan) *
        (Math.random() < 0.5 ? 1 : -1)
    } else {
      p.rot = 0
      p.rotSpeed = 0
    }

    if (type === 'leaf') {
      const palette =
        Math.random() < leafDry ? WINTER_LEAF_COLORS : AUTUMN_LEAF_COLORS
      ch.mesh!.setColorAt(slot, pickRandom(palette)!)
      ch.mesh!.instanceColor!.needsUpdate = true
    }

    p.age = 0
    p.phase = Math.random() * Math.PI * 2
    p.fadeStart = 0.5 + Math.random() * 0.35
    p.alive = true
    ch.alive++
  }

  function updateChannel(
    ch: Channel,
    dt: number,
    time: number,
    windAccelX: number,
    windAccelZ: number,
    drag: number
  ) {
    const mesh = ch.mesh!
    if (ch.alive === 0) {
      if (mesh.parent) particleGroup.remove(mesh)
      return
    }

    const { spec, pool } = ch
    const opacityAttr = ch.opacityAttr!
    const opacityArr = opacityAttr.array as Float32Array
    const swayTimeX = time * spec.freqX
    const swayTimeZ = time * spec.freqZ
    const swayDx = spec.ampX * dt
    const swayDz = spec.ampZ * dt
    const bobTime = time * 1.5
    const bobDy = 0.1 * dt
    const gravDy = spec.gravity * dt
    let alive = 0

    for (let i = 0; i < pool.length; i++) {
      const p = pool[i]
      if (!p.alive) continue

      p.age += dt
      if (p.age >= p.maxAge) {
        p.alive = false
        mesh.setMatrixAt(i, ZERO_PARTICLE_MATRIX)
        opacityArr[i] = 0
        continue
      }

      p.vx = (p.vx + windAccelX) * drag
      p.vz = (p.vz + windAccelZ) * drag

      if (spec.gravity === 0) {
        p.vy = Math.max(
          spec.minVy,
          Math.min(0.2, p.vy + Math.sin(bobTime + p.phase) * bobDy)
        )
      } else {
        p.vy = Math.max(spec.minVy, p.vy - gravDy)
      }

      p.x += Math.sin(swayTimeX + p.phase) * swayDx + p.vx * dt
      p.y += p.vy * dt
      p.z += Math.cos(swayTimeZ + p.phase * spec.phaseZ) * swayDz + p.vz * dt

      if (p.y < -10) {
        p.alive = false
        mesh.setMatrixAt(i, ZERO_PARTICLE_MATRIX)
        opacityArr[i] = 0
        continue
      }

      alive++

      const t = p.age / p.maxAge
      let opacity = 1.0
      if (t < 0.1) opacity = t / 0.1
      else if (t > p.fadeStart)
        opacity = 1.0 - (t - p.fadeStart) / (1.0 - p.fadeStart)
      opacityArr[i] = opacity

      p.rot += p.rotSpeed * dt
      const scale = p.baseScale * (1.0 - t * 0.3)
      tmpPos.set(p.x, p.y, p.z)
      tmpScale.set(scale, scale, scale)
      if (p.rotSpeed !== 0) {
        tmpSpinQuat.setFromAxisAngle(Z_AXIS, p.rot)
        tmpFinalQuat.copy(tmpQuat).multiply(tmpSpinQuat)
        tmpMatrix.compose(tmpPos, tmpFinalQuat, tmpScale)
      } else {
        tmpMatrix.compose(tmpPos, tmpQuat, tmpScale)
      }
      mesh.setMatrixAt(i, tmpMatrix)
    }

    ch.alive = alive
    mesh.instanceMatrix.needsUpdate = true
    opacityAttr.needsUpdate = true
    if (alive > 0) {
      if (!mesh.parent) particleGroup.add(mesh)
    } else if (mesh.parent) {
      particleGroup.remove(mesh)
    }
  }

  export function update(
    deltaTime: number,
    camera: THREE.Camera | undefined,
    windState: WindState | null,
    nearbyGrassCount: number,
    foliageDay: number
  ) {
    if (!windState || !camera) return

    const canSpawn =
      playerPosition !== null &&
      windState.windStrength > WIND_SPAWN_THRESHOLD &&
      nearbyGrassCount >= GRASS_COUNT_THRESHOLD
    const totalAlive =
      channels.dandelion.alive +
      channels.grass.alive +
      channels.petal.alive +
      channels.leaf.alive

    if (!canSpawn && totalAlive === 0) {
      spawnAccumulator = 0
      return
    }

    if (!ensureReady()) return

    const dt = Math.min(deltaTime / 1000, 0.1)
    tmpQuat.copy(camera.quaternion)

    if (canSpawn && playerPosition) {
      spawnAccumulator += dt
      const s = windState.windStrength
      const leafSeason = windLeafSeason(foliageDay)
      const spawnRate =
        ((s - WIND_SPAWN_THRESHOLD) * 8.0 + Math.max(0, s - 0.8) * 24.0) *
        leafSeason.rate
      if (spawnRate > 0) {
        const spawnInterval = 1.0 / Math.max(spawnRate, 0.035)
        const { x: px, y: py, z: pz } = playerPosition
        while (spawnAccumulator >= spawnInterval) {
          spawnAccumulator -= spawnInterval
          if (Math.random() < leafSeason.share) {
            spawnParticle('leaf', windState, px, py, pz, leafSeason.dry)
          } else {
            const roll = Math.random()
            const type: ParticleType =
              roll < 0.3 ? 'dandelion' : roll < 0.65 ? 'grass' : 'petal'
            spawnParticle(type, windState, px, py, pz)
          }
        }
      }
    } else {
      spawnAccumulator = 0
    }

    const windForce = windState.windStrength * 1.5 * dt
    const windAccelX = windState.windDirX * windForce
    const windAccelZ = windState.windDirZ * windForce
    const drag = 1 - 0.5 * dt

    for (const type of PARTICLE_TYPES) {
      updateChannel(
        channels[type],
        dt,
        windState.time,
        windAccelX,
        windAccelZ,
        drag
      )
    }
  }
</script>

<T is={particleGroup} />

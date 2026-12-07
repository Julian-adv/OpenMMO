<script lang="ts" module>
  import * as THREE from 'three'

  const PULSE_GEOMETRY = new THREE.RingGeometry(0.45, 0.58, 36)
  PULSE_GEOMETRY.rotateX(-Math.PI / 2)
  const BEAM_GEOMETRY = new THREE.CylinderGeometry(0.04, 0.09, 2.2, 12, 1, true)
  BEAM_GEOMETRY.translate(0, 1.1, 0)
</script>

<script lang="ts">
  import { T, useTask } from '@threlte/core'
  import TargetRing from './TargetRing.svelte'
  import type { TerrainHeightManager } from '../managers/terrainHeightManager'
  import type { WatchMarker } from '../stores/watchStore'

  interface Props {
    heightManager: TerrainHeightManager | null
    marker: WatchMarker
  }

  let { heightManager, marker }: Props = $props()

  let pulseMesh = $state.raw<THREE.Mesh | undefined>()
  let pulseMaterial = $state.raw<THREE.MeshBasicMaterial | undefined>()
  let beamMaterial = $state.raw<THREE.MeshBasicMaterial | undefined>()
  let elapsed = 0

  $effect(() => {
    void marker.x
    void marker.y
    void marker.z
    void marker.floorLevel
    elapsed = 0
  })

  useTask((delta) => {
    elapsed += delta
    const t = (elapsed % 1.4) / 1.4
    const scale = 0.7 + t * 1.4
    pulseMesh?.scale.set(scale, 1, scale)
    if (pulseMaterial) pulseMaterial.opacity = (1 - t) * 0.75
    if (beamMaterial) beamMaterial.opacity = 0.25 + 0.15 * Math.sin(elapsed * 4)
  })
</script>

<TargetRing
  {heightManager}
  x={marker.x}
  z={marker.z}
  radius={0.52}
  floorLevel={marker.floorLevel}
  fallbackY={marker.y}
  color="#38bdf8"
/>

<T.Mesh
  bind:ref={pulseMesh}
  geometry={PULSE_GEOMETRY}
  position={[marker.x, marker.y + 0.08, marker.z]}
  frustumCulled={false}
  renderOrder={2}
>
  <T.MeshBasicMaterial
    bind:ref={pulseMaterial}
    color="#7dd3fc"
    transparent
    opacity={0.75}
    depthWrite={false}
    side={THREE.DoubleSide}
    toneMapped={false}
  />
</T.Mesh>

<T.Mesh
  geometry={BEAM_GEOMETRY}
  position={[marker.x, marker.y + 0.06, marker.z]}
  frustumCulled={false}
  renderOrder={2}
>
  <T.MeshBasicMaterial
    bind:ref={beamMaterial}
    color="#38bdf8"
    transparent
    opacity={0.4}
    depthWrite={false}
    side={THREE.DoubleSide}
    toneMapped={false}
  />
</T.Mesh>

<script lang="ts">
  import { T, useTask } from '@threlte/core'
  import { onDestroy } from 'svelte'
  import { PET_KINDS } from '../network/networkTypes'
  import { PetCompanion } from '../utils/petCompanion'
  import type { Vector3 } from 'three'
  let { position }: { position: Vector3 } = $props()
  const animals = PET_KINDS.map((kind) => new PetCompanion(kind))
  useTask((dt) =>
    animals.forEach((animal, i) =>
      animal.wander(dt, (i * 2 * Math.PI) / animals.length)
    )
  )
  onDestroy(() => animals.forEach((animal) => animal.dispose()))
</script>

<T.Group position={[position.x, position.y, position.z]}>
  <T.Group position={[0, 0, -1.55]}>
    <T.Mesh position={[0, 0.45, 0]} castShadow>
      <T.CylinderGeometry args={[0.045, 0.065, 0.9, 8]} />
      <T.MeshStandardMaterial color="#63422c" />
    </T.Mesh>
    <T.Mesh position={[0, 0.88, 0]} rotation={[0, 0.4, Math.PI / 2]} castShadow>
      <T.CylinderGeometry args={[0.04, 0.04, 0.64, 10]} />
      <T.MeshStandardMaterial color="#855b38" />
    </T.Mesh>
  </T.Group>
  {#each animals as animal (animal)}
    <T is={animal.root} />
  {/each}
</T.Group>

<script lang="ts">
  import { T, useTask } from '@threlte/core'
  import { onDestroy } from 'svelte'
  import { PetCompanion } from '../utils/petCompanion'
  import type { Vector3 } from 'three'
  let { position }: { position: Vector3 } = $props()
  const animals = (['puppy', 'kitten', 'bunny'] as const).map(
    (kind) => new PetCompanion(kind)
  )
  useTask((dt) =>
    animals.forEach((animal, i) => animal.wander(dt, (i * 2 * Math.PI) / 3))
  )
  onDestroy(() => animals.forEach((animal) => animal.dispose()))
</script>

<T.Group position={[position.x, position.y, position.z]}>
  {#each animals as animal (animal)}
    <T is={animal.root} />
  {/each}
</T.Group>

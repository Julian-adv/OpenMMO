<script module lang="ts">
  export const shelterYard = { x: -1485.5, y: 1, z: 4812.5 }
</script>

<script lang="ts">
  import { T, useTask } from '@threlte/core'
  import { onDestroy } from 'svelte'
  import ShelterHearts from './ShelterHearts.svelte'
  import { shelterHearts } from '../stores/interactionWindows'
  import { currentPlayerPosition } from '../stores/gameStore'
  import { sceneFloorLevel } from '../stores/dungeonStore'
  import { groundItemManager } from '../managers/groundItemManager'
  import { PET_KINDS } from '../network/networkTypes'
  import { PetCompanion, SHELTER_PERCH_Z } from '../utils/petCompanion'
  const animals = PET_KINDS.map((kind) => new PetCompanion(kind))
  useTask((dt) => {
    animals.forEach((animal, i) => {
      const kind = PET_KINDS[i]
      const id = groundItemManager.shelterMeals.get(kind)
      if (id !== undefined) {
        const food = groundItemManager.activeTreat(id)
        if (food) {
          animal.approachTreat(
            dt,
            id,
            food.position.x - shelterYard.x,
            food.position.z - shelterYard.z
          )
          return
        }
        groundItemManager.shelterMeals.delete(kind)
      }
      animal.wander(dt, i * Math.PI)
      if ($sceneFloorLevel === 0)
        animal.updateCall(dt, currentPlayerPosition, shelterYard)
    })
  })
  onDestroy(() => animals.forEach((animal) => animal.dispose()))
</script>

<T.Group position={[shelterYard.x, shelterYard.y, shelterYard.z]}>
  <T.Group position={[0, 0, SHELTER_PERCH_Z]}>
    <T.Mesh position={[0, 0.45, 0]} castShadow>
      <T.CylinderGeometry args={[0.045, 0.065, 0.9, 8]} />
      <T.MeshStandardMaterial color="#63422c" />
    </T.Mesh>
    <T.Mesh position={[0, 0.88, 0]} rotation={[0, 0.4, Math.PI / 2]} castShadow>
      <T.CylinderGeometry args={[0.04, 0.04, 0.64, 10]} />
      <T.MeshStandardMaterial color="#855b38" />
    </T.Mesh>
  </T.Group>
  {#each animals as animal, i (animal)}
    {@const effect = shelterHearts.get(PET_KINDS[i])}
    <T is={animal.root} />
    {#if effect && animal.loaded}
      {#key effect}
        <ShelterHearts {animal} ready={effect.ready} />
      {/key}
    {/if}
  {/each}
</T.Group>

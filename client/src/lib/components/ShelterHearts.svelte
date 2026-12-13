<script lang="ts">
  import { T, useTask, useThrelte } from '@threlte/core'
  import type { Group } from 'three'
  import type { PetCompanion } from '../utils/petCompanion'
  import TextLabel from './TextLabel.svelte'

  let { animal, ready }: { animal: PetCompanion; ready: boolean } = $props()
  const { camera } = useThrelte()
  const spread = $derived(ready ? [0, -0.56, 0.63, -1, 0.95, -0.32, 0.22] : [0])
  let root = $state<Group>()
  let elapsed = 0
  useTask((dt) => {
    if (!root || !$camera) return
    elapsed += dt
    root.position.copy(animal.root.position)
    root.position.y += animal.height + 0.3
    root.quaternion.copy($camera.quaternion)
    root.children.forEach((heart, i) => {
      const t = elapsed - i * 0.1
      heart.visible = t >= 0 && t < 1
      if (!heart.visible) return
      const x = spread[i]
      heart.position.set(x * (0.25 + t), t * (ready ? 1.55 : 1), 0)
      const pop =
        Math.min(1, t * 9, (1 - t) * 4) *
        (1 + 0.24 * Math.sin(Math.min(1, t * 4) * Math.PI))
      heart.scale.setScalar(pop * (1 - Math.abs(x) * 0.35))
    })
  })
</script>

<T.Group bind:ref={root}>
  {#each spread as x, i (x)}
    <T.Group visible={false}>
      <TextLabel
        text="♥"
        fontSize={0.55}
        color={i % 2 ? '#ff779d' : '#ff365f'}
        outlineColor="#fff0cb"
        outlineWidth={7}
        depthTest={false}
        renderOrder={100}
      />
    </T.Group>
  {/each}
</T.Group>

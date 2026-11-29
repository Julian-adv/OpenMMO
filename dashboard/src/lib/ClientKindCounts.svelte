<script lang="ts">
  import { clientKindParts, formatCount, type ConnectionCounts } from './metrics'

  let { kinds }: { kinds: ConnectionCounts } = $props()
</script>

<ul class="client-kind-counts" aria-label="클라이언트 종류별 계정">
  {#each clientKindParts(kinds) as part (part.key)}
    <li><i style:background={part.color} aria-hidden="true"></i>{part.label} <strong>{formatCount(part.accounts)}</strong></li>
  {/each}
</ul>

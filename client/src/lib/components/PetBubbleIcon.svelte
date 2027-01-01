<script lang="ts">
  import type { PetKind } from '../network/networkTypes'

  let { kind }: { kind: PetKind | 'weight' } = $props()
</script>

<svg
  viewBox="0 0 24 24"
  width="1.2em"
  height="1.2em"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#if kind === 'weight'}
    <path d="M10 8a3.3 3.3 0 1 1 4 0" />
    <path
      d="M7 8h10q1.5 0 2 1.5l2.5 9.5q.6 2.5-2 2.5h-15q-2.6 0-2-2.5L5 9.5Q5.5 8 7 8Z"
    />
    <path d="M12 11.5V15" />
    <circle cx="12" cy="18.2" r="1.1" fill="currentColor" stroke="none" />
  {:else if kind === 'kitten'}
    <path d="M7 12Q15 1 22 12Q15 23 7 12L2 16V8Z" />
    <path d="M15 7q-3 5 0 10" />
    <circle cx="17.5" cy="11.5" r="1.1" fill="currentColor" stroke="none" />
  {:else if kind === 'puppy'}
    <path
      d="M6.5 13.5l7-7A3 3 0 1 1 19 5a3 3 0 1 1-1.5 5.5l-7 7A3 3 0 1 1 5 19a3 3 0 1 1 1.5-5.5Z"
    />
  {:else}
    <path d="M8 13C8 7 12 3 16 3a5 5 0 0 1 5 5c0 4-4 8-10 8Z" />
    <path d="M8 13l-2.5 2.5A2 2 0 1 0 5 19a2 2 0 1 0 3.5-.5L11 16" />
    <path d="M13 9q1-2 3-2" />
  {/if}
</svg>

<style>
  svg {
    display: block;
  }
</style>

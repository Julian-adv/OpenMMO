<script lang="ts">
  import { hintTooltip } from '../actions/hintTooltip'

  let {
    left,
    top,
    mapRotation,
    title,
    onclick,
  }: {
    left: number
    top: number
    mapRotation: number
    title: string
    onclick?: () => void
  } = $props()

  const SIZE = 24
</script>

<svelte:element
  this={onclick ? 'button' : 'span'}
  class="north-marker"
  style="transform: translate({left - SIZE / 2}px, {top - SIZE / 2}px);"
  use:hintTooltip={title}
  aria-label={title}
  role={onclick ? undefined : 'img'}
  {onclick}
>
  <svg
    viewBox="0 0 24 24"
    style="transform: rotate({mapRotation}rad);"
    aria-hidden="true"
  >
    <path class="north" d="M 12 2 L 15.5 12 L 8.5 12 Z"></path>
    <path class="south" d="M 15.5 12 L 12 22 L 8.5 12 Z"></path>
  </svg>
</svelte:element>

<style>
  .north-marker {
    position: absolute;
    left: 0;
    top: 0;
    z-index: 4;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    background: none;
    pointer-events: none;
    will-change: transform;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.8));
  }
  button.north-marker {
    pointer-events: auto;
    cursor: pointer;
  }
  svg {
    display: block;
    width: 100%;
    height: 100%;
  }
  path {
    stroke: rgba(0, 0, 0, 0.7);
    stroke-width: 0.8;
    stroke-linejoin: round;
  }
  .north {
    fill: #e04444;
  }
  .south {
    fill: #d8d8d8;
  }
  button:hover .north {
    fill: #ff6b6b;
  }
</style>

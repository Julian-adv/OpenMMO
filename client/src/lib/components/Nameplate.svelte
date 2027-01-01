<script lang="ts">
  import { useTask, useThrelte } from '@threlte/core'
  import type { Snippet } from 'svelte'
  import type { Group } from 'three'
  import { WorldText } from '../utils/worldText'

  interface Props {
    anchor: Group
    text: string
    color: string
    suffix?: string | null
    suffixColor?: string
    bubble?: Snippet
    notice?: Snippet
    onBubbleShow?: () => void
    title?: string
    titleColor?: string
    local?: boolean
    kind?: 'player' | 'pet' | 'monster' | 'boss'
  }

  let {
    anchor,
    text,
    color,
    suffix,
    suffixColor,
    bubble,
    notice,
    onBubbleShow,
    title,
    titleColor,
    local = false,
    kind = 'player',
  }: Props = $props()

  const { dom, autoRenderTask, camera, size } = useThrelte()
  let label: WorldText

  function showBubble() {
    if (!notice) onBubbleShow?.()
  }

  function trackCover(element: HTMLSpanElement) {
    let covered = false
    $effect(() => {
      const revealed = covered && !notice
      covered = !!notice
      if (
        revealed &&
        !label.element.hidden &&
        Number(getComputedStyle(element).opacity) > 0
      )
        onBubbleShow?.()
    })
  }

  function mountLabel(element: HTMLDivElement) {
    label = new WorldText(element)
    dom.append(element)
    return () => element.remove()
  }

  useTask(
    () => label.place(anchor, camera.current, size.current, local ? -0.04 : 0),
    { after: autoRenderTask, autoInvalidate: false }
  )
</script>

<div {@attach mountLabel} class="nameplate {kind}" class:local style:color>
  {#if bubble}
    <span
      {@attach trackCover}
      class="bubble"
      class:covered={!!notice}
      aria-hidden="true"
      onanimationstart={showBubble}
      onanimationiteration={showBubble}
    >
      {@render bubble()}
    </span>
  {/if}
  {#if notice}
    <span
      class="bubble notice"
      aria-hidden="true"
      onanimationstart={onBubbleShow}
    >
      {@render notice()}
    </span>
  {/if}
  {#if title}
    <div class="title" style:color={titleColor}>{title}</div>
  {/if}
  {text}{#if suffix}
    <span style:color={suffixColor}>&nbsp;{suffix}</span>{/if}
</div>

<style>
  .nameplate {
    position: absolute;
    top: 0;
    left: 0;
    transform: translate(-50%, -50%);
    pointer-events: none;
    white-space: nowrap;
    font: max(15px, calc(0.3 * var(--unit))) / 1.12 sans-serif;
    -webkit-text-stroke: max(1.4px, calc(0.027 * var(--unit))) black;
    paint-order: stroke fill;
  }

  .local {
    z-index: 1;
  }

  .player {
    transform: translate(
      -50%,
      min(-50%, calc(-100% + 0.26 * var(--unit) - 2px))
    );
  }

  .title {
    position: absolute;
    bottom: 100%;
    left: 50%;
    transform: translateX(-50%);
    font-size: max(12px, calc(0.19 * var(--unit)));
  }

  .pet {
    font-size: max(10px, calc(0.17 * var(--unit)));
    -webkit-text-stroke-color: #16110b;
  }

  .bubble {
    position: absolute;
    left: 50%;
    bottom: calc(100% + 9px);
    translate: -50% 0;
    padding: 0.22em 0.45em;
    border-radius: 0.7em;
    background: #fff6e1;
    color: #372516;
    font-size: clamp(17px, calc(0.32 * var(--unit)), 26px);
    -webkit-text-stroke: 0;
    filter: drop-shadow(0 1px 2px #0009);
    animation: remind 40s infinite;
  }

  .bubble::after {
    content: '';
    position: absolute;
    top: calc(100% - 1px);
    left: 50%;
    translate: -50% 0;
    border: 6px solid transparent;
    border-top-color: #fff6e1;
    border-bottom: 0;
  }

  .covered {
    visibility: hidden;
  }

  .notice {
    animation-iteration-count: 1;
  }

  @keyframes remind {
    0%,
    10%,
    100% {
      opacity: 0;
    }
    0.5%,
    9% {
      opacity: 1;
    }
  }

  .monster,
  .boss {
    transform: translate(-50%, -100%);
  }

  .monster {
    font-size: max(11px, calc(0.22 * var(--unit)));
  }

  .boss {
    -webkit-text-stroke-color: #422d00;
  }
</style>

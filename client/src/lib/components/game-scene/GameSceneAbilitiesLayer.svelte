<script lang="ts">
  import { T, useTask, useThrelte } from '@threlte/core'
  import { onMount } from 'svelte'
  import * as THREE from 'three'
  import type { WebGPURenderer } from 'three/webgpu'
  import { RadianceEffect, LIGHT_WAKE } from '../../effects/radiance'
  import {
    SwordGuardEffect,
    GUARD_EFFECT_DURATION,
  } from '../../effects/sword-guard'
  import {
    takeAbilityEffects,
    takePrayerPoses,
    type AbilityEffectEvent,
  } from '../../stores/abilityStore'
  import { sceneFloorLevel } from '../../stores/dungeonStore'
  import { teleportLoading } from '../../stores/debugStore'
  import {
    shortestWrappedDeltaX,
    unwrapWorldXNear,
  } from '../../terrain/world-wrap'
  import type { LocalPlayer } from '../../stores/gameStore'
  import {
    playAbilitySound,
    preloadAbilitySounds,
  } from '../../managers/sfxManager'

  let {
    currentPlayer,
    getAnchor,
    getRotation,
    roar,
    pray,
  }: {
    currentPlayer: LocalPlayer | null
    getAnchor: (id: number, shield: boolean, target: THREE.Vector3) => boolean
    getRotation: (id: number) => number
    roar: (id: number, audible: boolean) => void
    pray: (id: number) => void
  } = $props()

  const ABILITY_EARSHOT_M = 20
  const { camera, renderer, scene } = useThrelte()
  const group = new THREE.Group()
  const anchor = new THREE.Vector3()
  const shield = new THREE.Vector3()
  const slots: {
    effect: SwordGuardEffect | RadianceEffect
    ability: AbilityEffectEvent['ability']
    event: AbilityEffectEvent | null
  }[] = []
  let prepared = false

  function createSlot(ability: AbilityEffectEvent['ability']) {
    const effect =
      ability === 'radiance'
        ? new RadianceEffect(false)
        : new SwordGuardEffect(
            Array.from({ length: 5 }, () => new THREE.Vector3())
          )
    group.add(effect.group)
    const slot = { effect, ability, event: null as AbilityEffectEvent | null }
    slots.push(slot)
    return slot
  }

  function inEarshot(player: LocalPlayer, at: { x: number; z: number }) {
    return (
      Math.hypot(
        shortestWrappedDeltaX(player.position.x, at.x),
        at.z - player.position.z
      ) <= ABILITY_EARSHOT_M
    )
  }

  function clear() {
    takeAbilityEffects()
    takePrayerPoses()
    for (const slot of slots) {
      slot.event = null
      slot.effect.group.visible = false
    }
  }

  $effect(() => {
    void $sceneFloorLevel
    void $teleportLoading
    clear()
  })

  onMount(() => {
    let cancelled = false
    preloadAbilitySounds()
    for (let i = 0; i < 2; i++) {
      createSlot('guardian_ward')
      createSlot('radiance')
    }
    void (async () => {
      try {
        await (renderer as unknown as WebGPURenderer).compileAsync(
          group,
          $camera,
          scene
        )
      } catch (error) {
        console.error('Ability shader warmup failed', error)
      } finally {
        if (!cancelled) {
          clear()
          prepared = true
        }
      }
    })()
    return () => {
      cancelled = true
      clear()
      for (const slot of slots) slot.effect.dispose()
    }
  })

  useTask(() => {
    if (!prepared) return
    if (!currentPlayer || $teleportLoading) {
      clear()
      return
    }
    const now = Date.now()
    const floor = $sceneFloorLevel
    for (const { playerId, startedAt } of takePrayerPoses()) {
      if (now - startedAt > 1000) continue
      pray(playerId)
      if (
        getAnchor(playerId, false, anchor) &&
        inEarshot(currentPlayer, anchor)
      )
        playAbilitySound('healing_prayer')
    }
    for (const event of takeAbilityEffects()) {
      if (event.floor_level !== floor || now - event.startedAt > 1000) continue
      const audible = inEarshot(currentPlayer, event.position)
      if (event.ability === 'primal_roar') {
        roar(event.player_id, audible)
        continue
      }
      const slot =
        slots.find((slot) => !slot.event && slot.ability === event.ability) ??
        (slots.length < 12 ? createSlot(event.ability) : null)
      if (!slot) continue
      slot.event = event
      const origin = slot.effect.group.position
      origin.set(
        unwrapWorldXNear(currentPlayer.position.x, event.position.x),
        event.position.y,
        event.position.z
      )
      if (event.ability === 'guardian_ward' && audible)
        playAbilitySound(event.ability)
      slot.effect.group.visible = true
      if (slot.effect instanceof RadianceEffect) continue
      for (let i = 0; i < 5; i++) {
        const id = event.targets[i]
        const found = id !== undefined && getAnchor(id, false, anchor)
        slot.effect.setTarget(i, found ? anchor.sub(origin) : null, true)
      }
    }
    for (const slot of slots) {
      const event = slot.event
      if (!event) continue
      const elapsed = (now - event.startedAt) / 1000
      if (
        elapsed >=
          (slot.ability === 'radiance' ? LIGHT_WAKE : GUARD_EFFECT_DURATION) ||
        event.floor_level !== floor
      ) {
        slot.event = null
        slot.effect.group.visible = false
        continue
      }
      const origin = slot.effect.group.position
      if (slot.effect instanceof RadianceEffect) {
        if (!getAnchor(event.player_id, false, anchor)) {
          slot.effect.group.visible = false
          continue
        }
        origin.copy(anchor)
        slot.effect.group.rotation.y = getRotation(event.player_id)
        slot.effect.update(elapsed, 1, true, null)
        continue
      }
      for (let i = 0; i < 5; i++) {
        const id = event.targets[i]
        slot.effect.setTarget(
          i,
          id !== undefined && getAnchor(id, false, anchor)
            ? anchor.sub(origin)
            : null
        )
      }
      const hasShield = getAnchor(event.player_id, true, shield)
      slot.effect.update(
        elapsed,
        20,
        $camera,
        hasShield ? shield.sub(origin) : null
      )
    }
  })
</script>

<T is={group} />

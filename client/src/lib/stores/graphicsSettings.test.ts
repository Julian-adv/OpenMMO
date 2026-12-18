import { get } from 'svelte/store'
import { afterEach, describe, it, expect } from 'vitest'
import {
  getAppliedTextureSizeCap,
  getEffectivePreset,
  graphicsQuality,
  qualityForScore,
  reloadNeeded,
  softwareCapsQuality,
  textureSizeCap,
} from './graphicsSettings'

describe('qualityForScore', () => {
  it('maps descending scores to descending presets', () => {
    expect(qualityForScore(600)).toBe('high')
    expect(qualityForScore(599)).toBe('medium')
    expect(qualityForScore(70)).toBe('medium')
    expect(qualityForScore(69)).toBe('low')
    expect(qualityForScore(0)).toBe('low')
  })

  it('classifies the measured hardware anchors', () => {
    // RTX 4090 ~1730 (±8%), M3 10-core ~92 (±1.5%). Both should stay put
    // across their whole observed spread.
    expect(qualityForScore(1590)).toBe('high')
    expect(qualityForScore(2033)).toBe('high')
    expect(qualityForScore(91.8)).toBe('medium')
    expect(qualityForScore(93.2)).toBe('medium')
  })

  it('never returns a level above medium for an implausible score', () => {
    expect(qualityForScore(-1)).toBe('low')
    expect(qualityForScore(Number.NaN)).toBe('low')
  })
})

describe('getEffectivePreset', () => {
  it('caps desktop scene resolution independently of native text', () => {
    expect(getEffectivePreset('medium').pixelRatioCap).toBe(1.5)
    expect(getEffectivePreset('high').pixelRatioCap).toBe(2)
  })

  it('skips water effects on low quality while keeping them on medium and high', () => {
    expect(getEffectivePreset('low').enableWaterEffects).toBe(false)
    expect(getEffectivePreset('medium').enableWaterEffects).toBe(true)
    expect(getEffectivePreset('high').enableWaterEffects).toBe(true)
  })

  it('skips heavy layers on minimal quality while keeping a readable water surface', () => {
    const minimal = getEffectivePreset('minimal')
    expect(minimal.pixelRatioCap).toBe(1.0)
    expect(minimal.antialias).toBe(false)
    expect(minimal.enableGrassLayer).toBe(false)
    expect(minimal.enableDirectionalShadows).toBe(false)
    expect(minimal.enableTorchShadows).toBe(false)
    expect(minimal.enableTorchEffects).toBe(false)
    expect(minimal.enableWindParticles).toBe(false)
    expect(minimal.rainParticleLimit).toBe(0)
    expect(minimal.enableFootprints).toBe(false)
    expect(minimal.enableGroundReflection).toBe(false)
    expect(minimal.enableMirrorReflections).toBe(false)
    expect(minimal.warmupScenePipelines).toBe(false)
    expect(minimal.enableWaterLayer).toBe(true)
    expect(minimal.enableWaterEffects).toBe(false)
    expect(softwareCapsQuality('minimal')).toBe(false)
  })
})

describe('textureSizeCap', () => {
  afterEach(() => {
    textureSizeCap.set(getAppliedTextureSizeCap())
  })

  it('marks reloadNeeded when changed away from the session cap', () => {
    const initial = getAppliedTextureSizeCap()
    textureSizeCap.set(initial === 256 ? 512 : 256)
    expect(get(reloadNeeded)).toBe(true)
    textureSizeCap.set(initial)
  })
})

describe('minimal preset switch', () => {
  it('asks for a restart when crossing into or out of minimal', () => {
    const initial = get(graphicsQuality)
    const other = initial === 'minimal' ? 'low' : 'minimal'
    graphicsQuality.set(other)
    expect(get(reloadNeeded)).toBe(true)
    graphicsQuality.set(initial)
    expect(get(reloadNeeded)).toBe(false)
  })
})

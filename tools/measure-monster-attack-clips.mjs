#!/usr/bin/env node
// Generate attack durations for the shared monster AI from data/monsters.json.
import {
  readFileSync,
  writeFileSync,
  existsSync,
  openSync,
  readSync,
  closeSync,
} from 'fs'
import { resolve, dirname } from 'path'
import { fileURLToPath } from 'url'
import { extractDurations } from './lib/glb-animations.mjs'
import { upToDate } from './lib/stale.mjs'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const MONSTERS_PATH = resolve(ROOT, 'data/monsters.json')
const MODELS_DIR = resolve(ROOT, 'client/public/models')
const OUT_PATH = resolve(ROOT, 'data/monster_attack_clips.json')

// monsters.json is generated from data-src/monsters.csv; build:wasm runs
// generate:csv first, so a missing file means that step was skipped.
if (!existsSync(MONSTERS_PATH)) {
  console.error('data/monsters.json missing — run `npm run generate:csv` first')
  process.exit(1)
}

const SHARED_PACKS = ['animations/locomotion.glb', 'animations/combat_melee.glb']

const modelPath = (m) => resolve(MODELS_DIR, m.model)
const monsters = Object.values(
  JSON.parse(readFileSync(MONSTERS_PATH, 'utf8'))
).filter((m) => m.id && m.model)
const isWildlife = (m) => m.model.startsWith('wildlife/')
const modelPaths = monsters.filter((m) => !isWildlife(m)).map(modelPath)
const sharedPackPaths = monsters.some((m) => m.sharedAnims)
  ? SHARED_PACKS.map((p) => resolve(MODELS_DIR, p))
  : []

const models = [...new Set([...modelPaths, ...sharedPackPaths])]
if (upToDate(OUT_PATH, [MONSTERS_PATH, ...models])) {
  console.log(
    'monster attack clips up to date — skipping (use --force to regenerate)'
  )
  process.exit(0)
}

const isGlb = (p) => {
  const buf = Buffer.alloc(4)
  const fd = openSync(p, 'r')
  readSync(fd, buf, 0, 4, 0)
  closeSync(fd)
  return buf.readUInt32LE(0) === 0x46546c67
}

// Keep the committed timings when assets are unavailable.
if (!models.every((p) => existsSync(p) && isGlb(p))) {
  if (existsSync(OUT_PATH)) {
    console.warn(
      'monster models missing or git-lfs pointers — keeping committed attack clips'
    )
    process.exit(0)
  }
  console.error(
    'monster models missing or git-lfs pointers, and no committed data/monster_attack_clips.json to fall back on'
  )
  process.exit(1)
}

// Bosses reuse their base type's model, so measure each GLB once.
const durationsByModel = new Map()
const clips = {}

const sharedDurations = Object.assign(
  {},
  ...sharedPackPaths.map((p) => extractDurations(p))
)

for (const m of monsters) {
  if (isWildlife(m)) {
    // Wildlife attacks hit halfway through the clip.
    clips[m.id] = m.attackImpactDelay * 2
    continue
  }
  if (!durationsByModel.has(m.model)) {
    durationsByModel.set(m.model, extractDurations(modelPath(m)))
  }
  // Hold the attack for the longest possible clip.
  const clipNames = [m.animAttack ?? 'Attack', m.animAttackLeft ?? '']
    .join('|')
    .split('|')
    .filter(Boolean)
  const durations = clipNames.map(
    (clipName) =>
      durationsByModel.get(m.model)[clipName] ??
      (m.sharedAnims ? sharedDurations[clipName] : undefined)
  )
  const missing = clipNames.filter((_, i) => durations[i] == null)
  if (missing.length > 0) {
    console.warn(`⚠ ${m.id}: ${m.model} has no clip "${missing.join('", "')}"`)
    continue
  }
  clips[m.id] = Math.round(Math.max(...durations) * 1000)
}

const sorted = Object.fromEntries(
  Object.entries(clips).sort(([a], [b]) => a.localeCompare(b))
)
const text = JSON.stringify(sorted, null, 2) + '\n'

// Only write on a real change: the shared crate `include_str!`s this, so an
// identical rewrite would still cost a full recompile of everything above it.
if (!existsSync(OUT_PATH) || readFileSync(OUT_PATH, 'utf8') !== text) {
  writeFileSync(OUT_PATH, text)
  console.log(`Wrote ${Object.keys(sorted).length} attack clip lengths to ${OUT_PATH}`)
} else {
  console.log('monster attack clips unchanged')
}

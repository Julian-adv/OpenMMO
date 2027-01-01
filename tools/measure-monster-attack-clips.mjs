#!/usr/bin/env node
// Measure monster clip durations and movement.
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
const ATTACK_PATH = resolve(ROOT, 'data/monster_attack_clips.json')
const WALK_PATH = resolve(ROOT, 'data/monster_walk_clips.json')
const GAIT_PATH = resolve(ROOT, 'data/monster_gaits.json')
const outputs = [ATTACK_PATH, WALK_PATH, GAIT_PATH]

// monsters.json is generated from data-src/monsters.csv; build:wasm runs
// generate:csv first, so a missing file means that step was skipped.
if (!existsSync(MONSTERS_PATH)) {
  console.error('data/monsters.json missing — run `npm run generate:csv` first')
  process.exit(1)
}

const SHARED_PACKS = [
  'animations/locomotion.glb',
  'animations/combat_melee.glb',
]

const modelPath = (m) => resolve(MODELS_DIR, m.model)
const monsters = Object.values(
  JSON.parse(readFileSync(MONSTERS_PATH, 'utf8'))
).filter((m) => m.id && m.model)
const modelPaths = monsters.map(modelPath)
const sharedPackPaths = monsters.some((m) => m.sharedAnims)
  ? SHARED_PACKS.map((p) => resolve(MODELS_DIR, p))
  : []

const models = [...new Set([...modelPaths, ...sharedPackPaths])]
const gaitTool = resolve(ROOT, 'tools/lib/monster-gait.mjs')
const inputs = [
  MONSTERS_PATH,
  fileURLToPath(import.meta.url),
  gaitTool,
  ...models,
]
if (outputs.every((path) => upToDate(path, inputs))) {
  console.log('monster clips up to date (use --force to regenerate)')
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
  if (outputs.every(existsSync)) {
    console.warn('monster models unavailable — keeping committed clip timings')
    process.exit(0)
  }
  console.error('monster models and committed clip timings unavailable')
  process.exit(1)
}

// Bosses reuse their base type's model, so measure each GLB once.
const durationsByModel = new Map()
const clips = {}
const walks = {}
const gaits = {}
const cachedGaits =
  existsSync(GAIT_PATH) && !process.argv.includes('--force')
    ? JSON.parse(readFileSync(GAIT_PATH, 'utf8'))
    : {}

const sharedDurations = Object.assign(
  {},
  ...sharedPackPaths.map((p) => extractDurations(p))
)

for (const m of monsters) {
  if (!durationsByModel.has(m.model)) {
    durationsByModel.set(m.model, extractDurations(modelPath(m)))
  }
  if (
    m.animWalk === 'Walk_Loop_Rig' &&
    m.animRun === 'Jog_Fwd_Loop_Rig' &&
    !gaits[m.model]
  ) {
    const path = modelPath(m)
    if (cachedGaits[m.model] && upToDate(GAIT_PATH, [path, gaitTool])) {
      gaits[m.model] = cachedGaits[m.model]
    } else {
      const { measureMonsterGait } = await import('./lib/monster-gait.mjs')
      gaits[m.model] = await measureMonsterGait(path, m)
    }
  }
  const duration = (name) =>
    durationsByModel.get(m.model)[name] ??
    (m.sharedAnims ? sharedDurations[name] : undefined)
  const walk = duration(m.animWalk)
  if (walk > 0) walks[m.id] = Math.round(walk * 1000)
  else if (m.walkSpeed > 0)
    console.warn(`⚠ ${m.id}: missing walk clip "${m.animWalk}"`)

  // Hold the attack for the longest possible clip.
  const clipNames = [m.animAttack ?? 'Attack', m.animAttackLeft ?? '']
    .join('|')
    .split('|')
    .filter(Boolean)
  const durations = clipNames.map(duration)
  const missing = clipNames.filter((_, i) => durations[i] == null)
  if (missing.length > 0) {
    console.warn(`⚠ ${m.id}: ${m.model} has no clip "${missing.join('", "')}"`)
    continue
  }
  clips[m.id] = Math.round(Math.max(...durations) * 1000)
}

function writeTimings(path, timings) {
  const sorted = Object.fromEntries(
    Object.entries(timings).sort(([a], [b]) => a.localeCompare(b))
  )
  const text = JSON.stringify(sorted, null, 2) + '\n'
  if (existsSync(path) && readFileSync(path, 'utf8') === text) return
  writeFileSync(path, text)
  console.log(`Wrote ${Object.keys(sorted).length} entries to ${path}`)
}

writeTimings(ATTACK_PATH, clips)
writeTimings(WALK_PATH, walks)
writeTimings(GAIT_PATH, gaits)
